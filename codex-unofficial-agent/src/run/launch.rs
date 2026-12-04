//! Starting one app-server, signed in with one credential, on the
//! conversation's thread.

use std::path::PathBuf;

use serde_json::Value;
use tokio::process::Command;
use uuid::Uuid;

use crate::agent::Agent;
use crate::appserver::protocol::{
    Capabilities, ClientInfo, INITIALIZE, INITIALIZED, InitializeParams, LOGIN, LoginParams, MODEL_LIST, ModelListParams,
    ModelListResponse, OPTED_OUT, THREAD_RESUME, THREAD_START, ThreadResponse, ThreadResumeParams, ThreadStartParams,
};
use crate::appserver::server::{self, Connection, Events, Process};
use crate::config::CODEX_HOME;
use crate::credentials::Credential;

use super::hearing;

/// Where every app-server's SQLite directory is made, one each, by its
/// own name. Emptied at the start of every run, when no app-server is
/// up, so a directory an abandoned run left is not left for long.
pub const SQLITE_ROOT: &str = "/tmp/diverge-codex-sqlite";

/// The variable Codex reads its SQLite directory from
/// (`state/src/lib.rs:149`).
const SQLITE_HOME: &str = "CODEX_SQLITE_HOME";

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
pub async fn launch(agent: &Agent, credential: &Credential, thread: &Thread) -> Result<Launched, String> {
    let sqlite_home = PathBuf::from(SQLITE_ROOT).join(Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&sqlite_home).await.map_err(|error| format!("codex's SQLite directory could not be made: {error}"))?;
    let mut command = Command::new(server::PROGRAM);
    command.arg("app-server").current_dir("/").env("CODEX_HOME", CODEX_HOME).env(SQLITE_HOME, &sqlite_home);
    // Rule 1.
    credential.give(&mut command);
    let (connection, events, process) = match server::spawn(command, sqlite_home.clone()) {
        Ok(spawned) => spawned,
        Err(error) => {
            let _ = tokio::fs::remove_dir_all(&sqlite_home).await;
            return Err(format!("codex could not be started: {error}"));
        }
    };
    match open(agent, credential, thread, &connection).await {
        Ok(thread_id) => Ok(Launched { connection, events, process, thread_id }),
        Err(error) => {
            let tail = process.tail().await;
            process.stop(&connection).await;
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
    // Rule 2.
    hearing::heard(hears(agent, connection).await).await;
    // Rule 3.
    let response: ThreadResponse = match thread {
        Thread::Resume(thread_id) => connection
            .request(THREAD_RESUME, ThreadResumeParams { thread_id, model: &agent.model, approval_policy: APPROVAL, sandbox: SANDBOX, exclude_turns: true })
            .await
            .map_err(|error| format!("the conversation's thread {thread_id} could not be resumed: {error}"))?,
        Thread::Start => connection
            .request(THREAD_START, ThreadStartParams { model: &agent.model, approval_policy: APPROVAL, sandbox: SANDBOX })
            .await
            .map_err(|error| format!("a thread could not be started: {error}"))?,
    };
    Ok(response.thread.id)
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
