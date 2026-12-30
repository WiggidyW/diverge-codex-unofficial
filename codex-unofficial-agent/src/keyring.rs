//! The agent's keyring, as the agent asks it.
//!
//! The keyring is a tool, which holds what Codex signs in with. The
//! agent is told which by its [`keyring`](crate::agent::Agent::keyring)
//! argument, and does not have it as a tool: it asks it at the start of
//! every run for the credentials to try ([`credentials`]), and tells it
//! what became of each ([`report`]). Both are requests on the keyring's
//! API, through the civilization, which the agent's authorizer is to
//! allow. An agent that has the keyring as a tool besides may change
//! what is in it.

use diverge_sdk::civilization::endpoints::tools::api;
use diverge_sdk::civilization::endpoints::tools::api::server::response::Frame;
use diverge_sdk::civilization::reference;
use diverge_sdk::container_proxy::inside::Client;
use diverge_sdk::shared::containers::api::request::Head;
use diverge_sdk::wire::client::handle::Handle;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Mutex, OnceCell};

use crate::credentials::usage::Usage;
use crate::credentials::{Credential, Kind};

/// The path of the keyring's credentials.
const CREDENTIALS: &str = "/api/credentials";

/// The path of the keyring's reports.
const REPORTS: &str = "/api/reports";

/// The most of an answer's body that is read.
const MOST: usize = 4 * 1024 * 1024;

/// The proxy beside the program, which the civilization is dialled through.
async fn client() -> &'static Client {
    static CLIENT: OnceCell<Client> = OnceCell::const_new();
    CLIENT.get_or_init(|| async { Client::new() }).await
}

/// The connection to the civilization: dialled on first use, kept, and
/// dialled again when a request finds it gone.
static HANDLE: Mutex<Option<Handle>> = Mutex::const_new(None);

/// The connection held, or a new one dialled.
async fn handle() -> Result<Handle, String> {
    let mut held = HANDLE.lock().await;
    if let Some(handle) = held.as_ref() {
        return Ok(handle.clone());
    }
    let handle = client().await.civilization().await.map_err(|error| error.to_string())?;
    *held = Some(handle.clone());
    Ok(handle)
}

/// Forget the held connection, so the next request dials again.
async fn forget() {
    *HANDLE.lock().await = None;
}

/// Why a request on the keyring's API got no answer.
enum Failed {
    /// Nothing was asked of the keyring: no connection could be had,
    /// nothing was sent on the one there was, or the agent's authorizer
    /// gave no answer. Why.
    Unasked(String),
    /// The request was refused, or its answer did not come whole. Why.
    Ended(String),
}

impl Failed {
    /// Why, whichever it was.
    fn why(self) -> String {
        match self {
            Failed::Unasked(why) | Failed::Ended(why) => why,
        }
    }
}

/// What the civilization answered in place of the keyring's head, as
/// why the request failed; or `None` for a piece of a body, which is no
/// answer without one. A refusal is the authorizer's to word, and is
/// final.
fn refused(frame: Frame) -> Option<Failed> {
    Some(match frame {
        Frame::NotFound => Failed::Ended("the civilization has no keyring made from the template the agent's `keyring` argument names: attach that keyring to an agent, which makes it".to_owned()),
        Frame::Unauthorized => Failed::Ended("the agent is not authorized to use its keyring".to_owned()),
        Frame::UnauthorizedWithMessage(message) => Failed::Ended(format!("the agent is not authorized to use its keyring: {message}")),
        Frame::UnauthorizedWithError(error) => Failed::Unasked(format!("whether the agent is authorized to use its keyring could not be decided: {}", error.0)),
        Frame::NoApi => Failed::Ended("the tool the agent's `keyring` argument names has no API, so it is no keyring".to_owned()),
        Frame::Error(error) => Failed::Ended(error.0.to_string()),
        Frame::Head(_) | Frame::Body(_) => return None,
    })
}

/// One request on the API of `keyring`, a tool template's id: a `POST`
/// at `path` with the JSON `body`, through the civilization, which tells
/// the keyring who asks, and `justification`, why. What is returned is
/// the answer's status and its body; or, where the keyring was not
/// reached, why. The rules:
///
/// 1. **The connection is kept**, and dialled again by the next request
///    once anything on it has failed: a failure to send, a lost
///    answer, or an answer cut short. A connection that fails is not
///    trusted again.
/// 2. **The civilization's own refusals** ([`refused`])
///    and the keyring's answer, whatever its status, leave the
///    connection as it is.
async fn post(keyring: &str, path: &str, body: &[u8], justification: &str) -> Result<(u16, Vec<u8>), Failed> {
    let handle = handle().await.map_err(Failed::Unasked)?;
    let request = api::client::request::Frame {
        justification: Some(justification.to_owned()),
        tool: reference::Tool { template: keyring.to_owned(), owner: reference::Owner::Template },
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
            return Err(Failed::Unasked(error.to_string()));
        }
    };
    // A body that does not go out whole is no failure of its own: a
    // request refused is over at once, and its answer says so.
    if way.body(body).await.is_ok() {
        let _ = way.end().await;
    }
    let status = match answers.next().await {
        Some(Ok(Frame::Head(head))) => head.status,
        // Rule 2.
        Some(Ok(frame)) => {
            if let Some(failed) = refused(frame) {
                return Err(failed);
            }
            // Rule 1.
            forget().await;
            return Err(Failed::Ended("the keyring answered a body before a head".to_owned()));
        }
        Some(Err(error)) => {
            forget().await;
            return Err(Failed::Ended(error.to_string()));
        }
        None => {
            forget().await;
            return Err(Failed::Ended("the keyring did not answer".to_owned()));
        }
    };
    let mut answer: Vec<u8> = Vec::new();
    loop {
        match answers.next().await {
            Some(Ok(Frame::Body(bytes))) => {
                answer.extend_from_slice(&bytes);
                if answer.len() > MOST {
                    forget().await;
                    return Err(Failed::Ended("the keyring's answer is too long".to_owned()));
                }
            }
            None => return Ok((status, answer)),
            // Rule 1.
            Some(Ok(_)) => {
                forget().await;
                return Err(Failed::Ended("the keyring's answer was cut short".to_owned()));
            }
            Some(Err(error)) => {
                forget().await;
                return Err(Failed::Ended(error.to_string()));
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
/// A question the keyring was never asked is put once more, on a new
/// connection where the one kept was lost: the civilization may have
/// closed it since, or the authorizer failed to answer. One that was
/// refused, or that reached the keyring, is not put again.
pub async fn credentials(keyring: &str, model: &str) -> Result<Vec<Credential>, String> {
    let body = json!({ "model": model }).to_string().into_bytes();
    let justification = format!("To get the credentials to sign in to Codex with, for a run on `{model}`.");
    let (status, answer) = match post(keyring, CREDENTIALS, &body, &justification).await {
        Ok(answered) => answered,
        Err(Failed::Unasked(_)) => post(keyring, CREDENTIALS, &body, &justification).await.map_err(Failed::why)?,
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
pub async fn report(keyring: String, report: Report) {
    if let Ok(body) = serde_json::to_vec(&report) {
        let _ = post(&keyring, REPORTS, &body, &reporting(&report)).await;
    }
}

/// Why a report is made, as its justification.
fn reporting(report: &Report) -> String {
    match report.kind {
        Kind::CodexAccessToken => format!("To report to the keyring how the run on access token {} ended.", report.id),
        Kind::CodexApiKey => "To report to the keyring how the run on the API key ended.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diverge_sdk::shared::error::Error;

    #[test]
    fn a_refusal_carries_the_authorizers_message_and_is_final() {
        let Some(Failed::Ended(why)) = refused(Frame::UnauthorizedWithMessage("ask Ronald".to_owned())) else { panic!("not final") };
        assert_eq!(why, "the agent is not authorized to use its keyring: ask Ronald");
        let Some(Failed::Ended(why)) = refused(Frame::Unauthorized) else { panic!("not final") };
        assert_eq!(why, "the agent is not authorized to use its keyring");
        assert!(matches!(refused(Frame::NotFound), Some(Failed::Ended(_))));
        assert!(matches!(refused(Frame::NoApi), Some(Failed::Ended(_))));
        assert!(matches!(refused(Frame::Error(Error("down".into()))), Some(Failed::Ended(_))));
    }

    #[test]
    fn an_authorizer_that_gave_no_answer_is_asked_again() {
        let Some(Failed::Unasked(why)) = refused(Frame::UnauthorizedWithError(Error("it did not start".into()))) else { panic!("final") };
        assert!(why.contains("could not be decided") && why.contains("it did not start"), "{why}");
    }

    #[test]
    fn a_report_says_which_credential_it_is_on() {
        let report = |kind| Report { kind, id: 3, model: "gpt-6.2-sol".to_owned(), status: Status::Success, partial: None, usage: None };
        assert_eq!(reporting(&report(Kind::CodexAccessToken)), "To report to the keyring how the run on access token 3 ended.");
        assert_eq!(reporting(&report(Kind::CodexApiKey)), "To report to the keyring how the run on the API key ended.");
    }
}
