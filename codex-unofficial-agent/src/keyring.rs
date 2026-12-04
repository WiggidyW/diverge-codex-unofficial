//! The agent's keyring: as it declares it, and as it asks it.
//!
//! The keyring is the agent's dependency tool, a container beside it
//! and shared with every agent of the same image, which holds what
//! Codex signs in with. The agent declares it at its
//! registration ([`declare`]), asks it at the start of every run for
//! the credentials to try ([`credentials`]), and tells it what became
//! of each ([`report`]). Both are requests on the keyring's API,
//! through the daemon.

use diverge_sdk::container_proxy::inside::Client;
use diverge_sdk::daemon::endpoints::dependency_tools::api;
use diverge_sdk::daemon::endpoints::dependency_tools::api::server::response::Frame;
use diverge_sdk::daemon::reference;
use diverge_sdk::shared::canonical;
use diverge_sdk::shared::containers::api::request::Head;
use diverge_sdk::shared::containers::dependencies::Template;
use diverge_sdk::shared::containers::request::{Image, Reference};
use diverge_sdk::shared::permission::{Grant, dependency_tools};
use diverge_sdk::wire::client::handle::Handle;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tokio::sync::{Mutex, OnceCell};

use crate::credentials::usage::Usage;
use crate::credentials::{Credential, Kind};

/// Diverge's own registry, as an image reference names it.
const REGISTRY: &str = "registry.diverge.network";

/// Where the keyring's releases are published there.
const REPOSITORY: &str = "ronald/codex-unofficial-keyring";

/// The keyring this agent is for: the digest of the release of
/// `codex-unofficial-keyring` it was built against, every platform of
/// it. It is the agent's own to state, and no argument: an agent's
/// image and its keyring's are released as a pair, the keyring first,
/// and this is set to what that release published before the agent
/// is released.
///
/// NOT YET SET: no keyring has been released. An agent built with
/// this value declares an image no registry holds.
const KEYRING_DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// The dependency the agent declares: the keyring's image, with
/// nothing beyond what the image needs, no mount, and as its one
/// argument the digest of the agent's own image, `own`, which the
/// agent is told at its registration.
///
/// The keyring is of scope `template`, so every agent that declares
/// it with the same argument shares one: every agent of this image,
/// whatever its template. That is what makes the credentials in it
/// shared. An agent of another image declares another.
///
/// The keyring's image is [`KEYRING_DIGEST`], named with where its
/// release is published, [`REGISTRY`] and [`REPOSITORY`]: so any
/// provider that pulls from Diverge's registry fetches it by its
/// digest.
fn dependency(own: &Image) -> Template {
    Template {
        image: Image { digest: KEYRING_DIGEST.to_owned(), references: vec![Reference { registry: REGISTRY.to_owned(), name: REPOSITORY.to_owned() }] },
        extra_memory: 0,
        extra_disk: 0,
        arguments: json!({ "codex_agent_digest": own.digest }),
        provider: None,
        fuse_file_mounts: Vec::new(),
        fuse_directory_mounts: Vec::new(),
        agent_fuse_file_mounts: Vec::new(),
        agent_fuse_directory_mounts: Vec::new(),
        expose: Vec::new(),
    }
}

/// The keyring, as the daemon's requests name it, kept at the one
/// registration.
static KEYRING: OnceCell<reference::Dependency> = OnceCell::const_new();

/// Declare the keyring: the dependency of [`dependency`], and with it
/// the name the agent asks the daemon for it by, kept for the
/// requests to come. The name is the dependency template's id, as the
/// daemon makes it: the lowercase hexadecimal SHA-256 of the
/// canonical bytes of the template as it is hashed, its image's
/// references absent. The keyring's image is of scope `template`, so
/// the tool is its template's.
pub fn declare(own: &Image) -> Result<Template, serde_json::Error> {
    let template = dependency(own);
    let id: String = Sha256::digest(canonical::bytes(&template.hashed())?).iter().map(|byte| format!("{byte:02x}")).collect();
    let _ = KEYRING.set(reference::Dependency { template: id, owner: reference::Owner::Template });
    Ok(template)
}

/// What the agent asks of the daemon: `api` over the dependency tools
/// attached to it, which is how it reaches its keyring's API.
pub fn permissions() -> Vec<Grant> {
    vec![Grant::DependencyTools(dependency_tools::Permission::Over { actions: vec![dependency_tools::Over::Api], within: dependency_tools::Within::Attached })]
}

/// The path of the keyring's credentials.
const CREDENTIALS: &str = "/api/credentials";

/// The path of the keyring's reports.
const REPORTS: &str = "/api/reports";

/// The most of an answer's body that is read.
const MOST: usize = 4 * 1024 * 1024;

/// The proxy beside the program, which the daemon is dialled through.
async fn client() -> &'static Client {
    static CLIENT: OnceCell<Client> = OnceCell::const_new();
    CLIENT.get_or_init(|| async { Client::new() }).await
}

/// The connection to the daemon: dialled on first use, kept, and
/// dialled again when a request finds it gone.
static HANDLE: Mutex<Option<Handle>> = Mutex::const_new(None);

/// The connection held, or a new one dialled.
async fn handle() -> Result<Handle, String> {
    let mut held = HANDLE.lock().await;
    if let Some(handle) = held.as_ref() {
        return Ok(handle.clone());
    }
    let handle = client().await.daemon().await.map_err(|error| error.to_string())?;
    *held = Some(handle.clone());
    Ok(handle)
}

/// Forget the held connection, so the next request dials again.
async fn forget() {
    *HANDLE.lock().await = None;
}

/// Why a request on the keyring's API got no answer.
enum Failed {
    /// The request never left: no connection could be had, or none was
    /// sent on the one there was. Why.
    Unsent(String),
    /// The request left, and its answer did not come whole. Why.
    Sent(String),
}

impl Failed {
    /// Why, whichever it was.
    fn why(self) -> String {
        match self {
            Failed::Unsent(why) | Failed::Sent(why) => why,
        }
    }
}

/// One request on the keyring's API: a `POST` at `path` with the JSON
/// `body`, through the daemon, which tells the keyring who asks. What
/// is returned is the answer's status and its body; or, where the
/// keyring was not reached, why. The rules:
///
/// 1. **The connection is kept**, and dialled again by the next request
///    once anything on it has failed: a failure to send, a lost
///    answer, or an answer cut short. A connection that fails is not
///    trusted again.
/// 2. **The daemon's own refusals** (no keyring, not allowed, no API)
///    and the keyring's answer, whatever its status, leave the
///    connection as it is.
async fn post(path: &str, body: &serde_json::Value) -> Result<(u16, Vec<u8>), Failed> {
    let Some(dependency) = KEYRING.get() else {
        return Err(Failed::Unsent("the agent is not registered, so it has no keyring yet".to_owned()));
    };
    let body = body.to_string().into_bytes();
    let handle = handle().await.map_err(Failed::Unsent)?;
    let request = api::client::request::Frame {
        dependency: dependency.clone(),
        head: Head {
            method: "POST".to_owned(),
            path: path.to_owned(),
            headers: vec![("content-type".to_owned(), "application/json".to_owned()), ("content-length".to_owned(), body.len().to_string())],
        },
        relay: None,
    };
    let (mut answers, way) = match api::client::execute::execute(&handle, &request).await {
        Ok(opened) => opened,
        Err(error) => {
            // Rule 1.
            forget().await;
            return Err(Failed::Unsent(error.to_string()));
        }
    };
    if way.body(&body).await.is_err() || way.end().await.is_err() {
        // Rule 1.
        forget().await;
        return Err(Failed::Sent("the connection to the daemon was lost".to_owned()));
    }
    let status = match answers.next().await {
        Some(Ok(Frame::Head(head))) => head.status,
        // Rule 2.
        Some(Ok(Frame::NotFound)) => return Err(Failed::Sent("the daemon finds no keyring of this agent's".to_owned())),
        Some(Ok(Frame::Forbidden)) => return Err(Failed::Sent("the agent may not reach its keyring".to_owned())),
        Some(Ok(Frame::NoApi)) => return Err(Failed::Sent("the keyring's image declares no API".to_owned())),
        Some(Ok(Frame::Error(error))) => return Err(Failed::Sent(error.0.to_string())),
        // Rule 1.
        Some(Ok(Frame::Body(_))) => {
            forget().await;
            return Err(Failed::Sent("the keyring answered a body before a head".to_owned()));
        }
        Some(Err(error)) => {
            forget().await;
            return Err(Failed::Sent(error.to_string()));
        }
        None => {
            forget().await;
            return Err(Failed::Sent("the keyring did not answer".to_owned()));
        }
    };
    let mut answer: Vec<u8> = Vec::new();
    loop {
        match answers.next().await {
            Some(Ok(Frame::Body(bytes))) => {
                answer.extend_from_slice(&bytes);
                if answer.len() > MOST {
                    forget().await;
                    return Err(Failed::Sent("the keyring's answer is too long".to_owned()));
                }
            }
            None => return Ok((status, answer)),
            // Rule 1.
            Some(Ok(_)) => {
                forget().await;
                return Err(Failed::Sent("the keyring's answer was cut short".to_owned()));
            }
            Some(Err(error)) => {
                forget().await;
                return Err(Failed::Sent(error.to_string()));
            }
        }
    }
}

/// What the keyring answers a run's question with.
#[derive(Deserialize)]
struct Answered {
    credentials: Vec<Credential>,
}

/// The credentials a run on `model` is to try, in the order to try
/// them: the keyring's to say, from the usage it keeps. Asked at the
/// start of every run. An empty list is the keyring holding nothing
/// that will do.
///
/// A question that never left, as on a kept connection the daemon has
/// since closed, is asked once more on a new one: nothing was sent the
/// first time. One that left is not asked again.
pub async fn credentials(model: &str) -> Result<Vec<Credential>, String> {
    let body = json!({ "model": model });
    let (status, answer) = match post(CREDENTIALS, &body).await {
        Ok(answered) => answered,
        Err(Failed::Unsent(_)) => post(CREDENTIALS, &body).await.map_err(Failed::why)?,
        Err(failed) => return Err(failed.why()),
    };
    if status != 200 {
        return Err(format!("the keyring refused, {status}: {}", String::from_utf8_lossy(&answer)));
    }
    serde_json::from_slice::<Answered>(&answer).map(|answered| answered.credentials).map_err(|error| format!("the keyring's answer does not read: {error}"))
}

/// What became of one credential a run tried, as the keyring takes
/// it.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Which kind of credential it is on.
    pub kind: Kind,
    /// The credential's id.
    pub id: i64,
    /// The agent's model.
    pub model: String,
    /// How it ended.
    pub status: Status,
    /// With a failure, whether the model had spoken in the run
    /// before it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
    /// The usage the run saw of the credential, where it saw any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

/// How a run on a credential ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The credential worked.
    Success,
    /// The credential was refused.
    AuthorizationFailure,
    /// The credential was out of usage.
    UsageLimited,
}

/// Tell the keyring what became of one credential. The rules:
///
/// 1. **It is tried once.** A report that does not get through is
///    not sent again.
/// 2. **Whether it got through changes nothing.** What is lost is a
///    usage figure or a line of a credential's history, which the
///    next run's report makes good. So nothing is returned.
/// 3. **It is never waited for where it is made.** The run starts it
///    as a task and goes on, and waits for every one only at its very
///    end.
pub async fn report(report: Report) {
    if let Ok(body) = serde_json::to_value(&report) {
        let _ = post(REPORTS, &body).await;
    }
}
