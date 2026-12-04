//! Starting one app-server, signed in with one credential, on the
//! conversation's thread.

use serde_json::Value;
use tokio::process::Command;

use crate::agent::Agent;
use crate::appserver::protocol::{
    Capabilities, ClientInfo, INITIALIZE, INITIALIZED, InitializeParams, LOGIN, LoginParams, MODEL_LIST, ModelListParams,
    ModelListResponse, OPTED_OUT, THREAD_RESUME, THREAD_START, ThreadResponse, ThreadResumeParams, ThreadStartParams,
};
use crate::appserver::server::{self, Connection, Events, Process};
use crate::config::CODEX_HOME;
use crate::credentials::Credential;

use super::hearing;

/// The name the harness gives itself: the originator Codex reports on
/// every request it makes.
const CLIENT: &str = "diverge_codex_unofficial";

/// Always `never`: no one is there to approve.
const APPROVAL: &str = "never";

/// Always full access: the container is the sandbox.
const SANDBOX: &str = "danger-full-access";

/// Which thread an app-server takes up.
pub enum Thread {
    /// A new one.
    Start,
    /// The one there is.
    Resume(String),
}

/// One app-server, up and signed in, its thread taken up.
pub struct Launched {
    /// The connection.
    pub connection: Connection,
    /// What it says.
    pub events: Events,
    /// The process.
    pub process: Process,
    /// The thread.
    pub thread_id: String,
}

/// Start an app-server signed in with `credential`, and take up
/// `thread` on it. What is returned on failure is why, and the
/// app-server is stopped. The rules:
///
/// 1. **Exactly one credential**: an access token in the environment,
///    or the API key by `account/login/start`, which with the
///    `ephemeral` store holds it in memory alone.
/// 2. **The model's catalog is read once it is signed in**, which says
///    whether the model hears audio: see [`hearing`].
/// 3. **The thread there is is resumed, or a new one started.** One
///    that cannot be resumed is a failure, and never a new thread in
///    its place.
/// 4. **Codex keeps its SQLite state in its home**, where it is not
///    told otherwise: one for the container's life, shared by the
///    app-servers that run one after another, and rebuilt from the
///    conversation's files by the first after the container starts.
/// 5. **A `config.toml` Codex does not read stops it from starting**
///    (`--strict-config`), where Codex would otherwise run on its own
///    defaults and say so only in a warning
///    (`app-server/src/lib.rs:584-604`): approval, sub-agents, apps
///    and the rest would not be what the agent states.
pub async fn launch(agent: &Agent, credential: &Credential, thread: &Thread) -> Result<Launched, String> {
    let mut command = Command::new(server::PROGRAM);
    // Rule 4: no SQLite directory named. Rule 5.
    command.arg("app-server").arg("--strict-config").current_dir("/").env("CODEX_HOME", CODEX_HOME);
    // Rule 1.
    credential.give(&mut command);
    let (connection, events, process) = server::spawn(command).map_err(|error| format!("codex could not be started: {error}"))?;
    match open(agent, credential, thread, &connection).await {
        Ok(thread_id) => Ok(Launched { connection, events, process, thread_id }),
        Err(error) => {
            let tail = process.stop(&connection).await;
            Err(if tail.is_empty() { error } else { format!("{error}; codex said: {tail}") })
        }
    }
}

/// Everything said to a new app-server before it takes a message.
async fn open(agent: &Agent, credential: &Credential, thread: &Thread, connection: &Connection) -> Result<String, String> {
    let _: Value = connection
        .request(
            INITIALIZE,
            InitializeParams {
                client_info: ClientInfo { name: CLIENT, title: None, version: env!("CARGO_PKG_VERSION") },
                capabilities: Capabilities { experimental_api: false, opt_out_notification_methods: OPTED_OUT.to_vec() },
            },
        )
        .await
        .map_err(|error| format!("codex did not start: {error}"))?;
    connection.notify(INITIALIZED).await.map_err(|error| format!("codex did not start: {error}"))?;
    // Rule 1.
    if let Some(api_key) = credential.api_key() {
        let _: Value = connection.request(LOGIN, LoginParams { r#type: "apiKey", api_key }).await.map_err(|error| format!("codex did not take the API key: {error}"))?;
    }
    // Rules 2 and 3, together: neither waits on the other.
    let (hears, response) = tokio::join!(hears(agent, connection), take_up(agent, thread, connection));
    hearing::heard(hears).await;
    Ok(response?.thread.id)
}

/// Rule 3: the thread taken up.
async fn take_up(agent: &Agent, thread: &Thread, connection: &Connection) -> Result<ThreadResponse, String> {
    match thread {
        Thread::Resume(thread_id) => connection
            .request(THREAD_RESUME, ThreadResumeParams { thread_id, model: &agent.model, approval_policy: APPROVAL, sandbox: SANDBOX, exclude_turns: true })
            .await
            .map_err(|error| format!("the conversation's thread {thread_id} could not be resumed: {error}")),
        Thread::Start => connection
            .request(THREAD_START, ThreadStartParams { model: &agent.model, approval_policy: APPROVAL, sandbox: SANDBOX })
            .await
            .map_err(|error| format!("a thread could not be started: {error}")),
    }
}

/// Whether the agent's model hears audio, by Codex's catalog: every
/// page of it read until the model is found. A model the catalog does
/// not have, or a catalog that cannot be read, is taken as Codex takes
/// it: text and images, and no audio.
async fn hears(agent: &Agent, connection: &Connection) -> bool {
    let mut cursor = None;
    loop {
        let Ok(page) = connection.request::<_, ModelListResponse>(MODEL_LIST, ModelListParams { cursor: cursor.take(), include_hidden: true }).await else {
            return false;
        };
        if let Some(model) = page.data.iter().find(|model| model.model == agent.model || model.id == agent.model) {
            return model.input_modalities.iter().any(|modality| modality == "audio");
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return false,
        }
    }
}
