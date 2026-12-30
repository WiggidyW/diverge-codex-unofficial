//! The part of Codex's app-server protocol the harness speaks, as
//! Codex 0.180.0 states it in `codex-rs/app-server-protocol`.
//!
//! Hand-written, and only what the harness sends or reads. The rules:
//!
//! 1. **What the harness sends is written exactly**, every field it
//!    sets named as Codex names it.
//! 2. **What it reads ignores what it does not read**: no type here
//!    denies an unknown field, so a field Codex adds later is passed
//!    over.
//! 3. **A notification of a method the harness does not read, and an
//!    item of a type it does not read, are skipped**: see
//!    [`Notification::parse`] and [`Item::Other`]. One of a method or
//!    a type it does read, which does not parse, is the protocol
//!    broken.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `initialize`: the first request, which names the client.
pub const INITIALIZE: &str = "initialize";

/// `initialized`: the notification that follows the answer to
/// [`INITIALIZE`].
pub const INITIALIZED: &str = "initialized";

/// `account/login/start`: how the API key goes in.
pub const LOGIN: &str = "account/login/start";

/// `model/list`: the models Codex knows, with what each takes in.
pub const MODEL_LIST: &str = "model/list";

/// `thread/start`: a new conversation.
pub const THREAD_START: &str = "thread/start";

/// `thread/resume`: the conversation there is.
pub const THREAD_RESUME: &str = "thread/resume";

/// `turn/start`: a turn begun on an idle thread. Sent while a turn
/// is running, it steers that turn instead (`turn_processor.rs:844-889`).
pub const TURN_START: &str = "turn/start";

/// `turn/steer`: input added to the running turn, and to no other.
pub const TURN_STEER: &str = "turn/steer";

/// `initialize`'s params (`protocol/v1.rs:29-33`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// Who the client is.
    pub client_info: ClientInfo,
    /// What the client asks of the connection.
    pub capabilities: Capabilities,
}

/// The client, as `initialize` names it (`protocol/v1.rs:37-41`). The
/// name is the originator Codex reports on every request it makes.
#[derive(Debug, Serialize)]
pub struct ClientInfo {
    /// The client's name.
    pub name: &'static str,
    /// No title.
    pub title: Option<&'static str>,
    /// The client's version.
    pub version: &'static str,
}

/// What the client asks of the connection (`protocol/v1.rs:46-74`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Always `false`: the harness uses no experimental method or
    /// field.
    pub experimental_api: bool,
    /// The notifications the harness never reads, which Codex then
    /// does not send.
    pub opt_out_notification_methods: Vec<&'static str>,
}

/// The notifications the connection opts out of: every one that
/// streams a part of an item the harness reads whole when it
/// completes, and the usage it does not report.
pub const OPTED_OUT: [&str; 12] = [
    "item/agentMessage/delta",
    "item/reasoning/summaryTextDelta",
    "item/reasoning/summaryPartAdded",
    "item/reasoning/textDelta",
    "item/commandExecution/outputDelta",
    "item/commandExecution/terminalInteraction",
    "item/fileChange/patchUpdated",
    "item/plan/delta",
    "item/mcpToolCall/progress",
    "turn/diff/updated",
    "turn/plan/updated",
    "thread/tokenUsage/updated",
];

/// `account/login/start` with an API key (`v2/account.rs:78-143`).
#[derive(Debug, Serialize)]
pub struct LoginParams<'a> {
    /// Always `apiKey`.
    pub r#type: &'static str,
    /// The key.
    #[serde(rename = "apiKey")]
    pub api_key: &'a str,
}

/// `model/list`'s params (`v2/model.rs:77-90`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListParams {
    /// Where the last page ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Always `true`: the agent's model may be one the picker hides.
    pub include_hidden: bool,
}

/// `model/list`'s answer (`v2/model.rs:222-227`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListResponse {
    /// One page of models.
    pub data: Vec<Model>,
    /// Where the next page begins; none on the last.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// One model Codex knows (`v2/model.rs:163-196`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// Its id.
    pub id: String,
    /// The model it names.
    pub model: String,
    /// What it takes in: `text`, `image`, `audio`. Absent, Codex reads
    /// text and image (`v2/model.rs:176-177`,
    /// `protocol/src/openai_models.rs:210-215`).
    #[serde(default = "text_and_image")]
    pub input_modalities: Vec<String>,
}

/// What a model takes in when Codex is not told.
fn text_and_image() -> Vec<String> {
    vec!["text".to_owned(), "image".to_owned()]
}

/// `thread/start`'s params (`v2/thread.rs:66-186`), as far as the
/// harness sets them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStartParams<'a> {
    /// The model.
    pub model: &'a str,
    /// Always `never`: no one is there to approve.
    pub approval_policy: &'static str,
    /// Always `danger-full-access`: the container is the sandbox.
    pub sandbox: &'static str,
}

/// `thread/resume`'s params (`v2/thread.rs:411-497`), as far as the
/// harness sets them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadResumeParams<'a> {
    /// The thread.
    pub thread_id: &'a str,
    /// The model.
    pub model: &'a str,
    /// Always `never`.
    pub approval_policy: &'static str,
    /// Always `danger-full-access`.
    pub sandbox: &'static str,
    /// Always `true`: the history is the thread's, and is not read
    /// back.
    pub exclude_turns: bool,
}

/// What `thread/start` and `thread/resume` answer, as far as the
/// harness reads it (`v2/thread.rs:208-250, 502-564`).
#[derive(Debug, Deserialize)]
pub struct ThreadResponse {
    /// The thread.
    pub thread: Thread,
}

/// A thread (`v2/thread_data.rs:205-305`).
#[derive(Debug, Deserialize)]
pub struct Thread {
    /// Its id.
    pub id: String,
}

/// `turn/start`'s params (`v2/turn.rs:187-325`), as far as the
/// harness sets them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStartParams<'a> {
    /// The thread.
    pub thread_id: &'a str,
    /// The message: none, for a turn that answers what the history
    /// holds.
    pub input: &'a [Value],
    /// The message's id, which its echo carries back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_user_message_id: Option<&'a str>,
}

/// What `turn/start` answers (`v2/turn.rs:330-332`).
#[derive(Debug, Deserialize)]
pub struct TurnStartResponse {
    /// The turn begun, or the running turn it steered.
    pub turn: Turn,
}

/// `turn/steer`'s params (`v2/turn.rs:339-370`), as far as the
/// harness sets them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnSteerParams<'a> {
    /// The thread.
    pub thread_id: &'a str,
    /// The message.
    pub input: &'a [Value],
    /// The turn the harness believes is running: Codex refuses the
    /// steer where another is, or none.
    pub expected_turn_id: &'a str,
    /// The message's id, which its echo carries back.
    pub client_user_message_id: &'a str,
}

/// A turn (`v2/thread_data.rs:402-428`), as far as the harness reads
/// it.
#[derive(Debug, Deserialize)]
pub struct Turn {
    /// Its id.
    pub id: String,
    /// How it stands.
    pub status: TurnStatus,
    /// Why it failed, where it did.
    #[serde(default)]
    pub error: Option<TurnError>,
}

/// How a turn stands (`v2/turn.rs:36-41`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    /// It ended, answered.
    Completed,
    /// It was interrupted.
    Interrupted,
    /// It failed.
    Failed,
    /// It is running.
    InProgress,
}

/// Why a turn failed (`v2/thread_data.rs:456-464`).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    /// Codex's words.
    pub message: String,
    /// Codex's kind for the failure: see [`ErrorInfo`].
    #[serde(default)]
    pub codex_error_info: Option<Value>,
    /// More of Codex's words, where it has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_details: Option<String>,
}

impl TurnError {
    /// The failure's kind, read from [`codex_error_info`](Self::codex_error_info).
    pub fn info(&self) -> ErrorInfo {
        ErrorInfo::read(self.codex_error_info.as_ref())
    }
}

/// A failure's kind, as Codex's `codexErrorInfo` states it
/// (`v2/shared.rs:76-138`): an externally tagged enum, whose plain
/// variants are a string, such as `"usageLimitExceeded"`, and whose
/// variants with an HTTP status are an object of one member, such as
/// `{"httpConnectionFailed":{"httpStatusCode":401}}`. A variant
/// Codex does not know reads as `"other"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInfo {
    /// The variant's name, or none where Codex gave no kind.
    pub name: Option<String>,
    /// The HTTP status, where the variant carries one.
    pub status: Option<u16>,
}

impl ErrorInfo {
    /// Read the kind from the JSON Codex gave, or from none.
    pub fn read(value: Option<&Value>) -> ErrorInfo {
        match value {
            Some(Value::String(name)) => ErrorInfo { name: Some(name.clone()), status: None },
            Some(Value::Object(object)) => match object.iter().next() {
                Some((name, inner)) => ErrorInfo {
                    name: Some(name.clone()),
                    status: inner.get("httpStatusCode").and_then(Value::as_u64).and_then(|status| u16::try_from(status).ok()),
                },
                None => ErrorInfo { name: None, status: None },
            },
            _ => ErrorInfo { name: None, status: None },
        }
    }

    /// Whether the variant is `name`.
    pub fn is(&self, name: &str) -> bool {
        self.name.as_deref() == Some(name)
    }
}

/// One notification the harness reads.
#[derive(Debug)]
pub enum Notification {
    /// `turn/started` (`v2/turn.rs:615-618`).
    TurnStarted(TurnNotification),
    /// `turn/completed` (`v2/turn.rs:632-635`).
    TurnCompleted(TurnNotification),
    /// `item/started` (`v2/item.rs:1456-1463`).
    ItemStarted(ItemNotification),
    /// `item/completed` (`v2/item.rs:1553-1566`).
    ItemCompleted(ItemNotification),
    /// `error` (`v2/notification.rs:62-69`).
    Error(ErrorNotification),
    /// `account/rateLimits/updated` (`v2/account.rs:879-881`).
    RateLimits(RateLimitsNotification),
    /// `model/rerouted` (`v2/model.rs:232-238`).
    ModelRerouted(Value),
    /// `mcpServer/startupStatus/updated` (`v2/mcp.rs:400-411`).
    McpServerStatus(McpServerStatusNotification),
    /// `warning` (`v2/notification.rs:31-36`).
    Warning(WarningNotification),
    /// `configWarning`.
    ConfigWarning(Value),
    /// `deprecationNotice`.
    DeprecationNotice(Value),
}

impl Notification {
    /// The notification of `method` with `params`: `Ok(None)` for a
    /// method the harness does not read, and `Err` for one it reads
    /// whose params do not parse.
    pub fn parse(method: &str, params: Value) -> Result<Option<Notification>, serde_json::Error> {
        Ok(Some(match method {
            "turn/started" => Notification::TurnStarted(serde_json::from_value(params)?),
            "turn/completed" => Notification::TurnCompleted(serde_json::from_value(params)?),
            "item/started" => Notification::ItemStarted(serde_json::from_value(params)?),
            "item/completed" => Notification::ItemCompleted(serde_json::from_value(params)?),
            "error" => Notification::Error(serde_json::from_value(params)?),
            "account/rateLimits/updated" => Notification::RateLimits(serde_json::from_value(params)?),
            "model/rerouted" => Notification::ModelRerouted(params),
            "mcpServer/startupStatus/updated" => Notification::McpServerStatus(serde_json::from_value(params)?),
            "warning" => Notification::Warning(serde_json::from_value(params)?),
            "configWarning" => Notification::ConfigWarning(params),
            "deprecationNotice" => Notification::DeprecationNotice(params),
            _ => return Ok(None),
        }))
    }
}

/// `turn/started` and `turn/completed`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnNotification {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn: Turn,
}

/// `item/started` and `item/completed`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemNotification {
    /// The item.
    pub item: Item,
    /// The thread.
    pub thread_id: String,
}

/// `error`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorNotification {
    /// The failure.
    pub error: TurnError,
    /// Whether Codex is trying again, in which case the turn goes on.
    pub will_retry: bool,
    /// The thread.
    pub thread_id: String,
}

/// `account/rateLimits/updated`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitsNotification {
    /// The limits as Codex last saw them.
    pub rate_limits: RateLimitSnapshot,
}

/// A credential's limits (`v2/account.rs:886-899`), as far as the
/// harness reads them.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitSnapshot {
    /// Which of the credential's limits this is: `codex`, the general
    /// one, or one of a model's own. None is the general one
    /// (`codex-api/src/rate_limits.rs:53-66`).
    #[serde(default)]
    pub limit_id: Option<String>,
    /// The shorter window.
    #[serde(default)]
    pub primary: Option<RateLimitWindow>,
    /// The longer window.
    #[serde(default)]
    pub secondary: Option<RateLimitWindow>,
}

/// One window of a credential's limits (`v2/account.rs:974-980`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitWindow {
    /// The percentage used, rounded.
    pub used_percent: i32,
    /// When it resets, epoch seconds.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

/// `mcpServer/startupStatus/updated`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatusNotification {
    /// The server's name.
    pub name: String,
    /// `starting`, `ready`, `failed` or `cancelled`.
    pub status: String,
    /// Why it failed, where it did.
    #[serde(default)]
    pub error: Option<String>,
}

/// `warning`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarningNotification {
    /// Codex's words.
    pub message: String,
}

/// One item of a thread (`v2/item.rs:326-541`), as far as the harness
/// reads it. The item's lifecycle times beside it are not read.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Item {
    /// A message entering the conversation: the echo of one the
    /// harness sent.
    #[serde(rename_all = "camelCase")]
    UserMessage {
        /// The id the harness gave the message, where it gave one.
        #[serde(default)]
        client_id: Option<String>,
    },
    /// The model's words.
    #[serde(rename_all = "camelCase")]
    AgentMessage {
        /// The words.
        text: String,
    },
    /// The model's reasoning.
    #[serde(rename_all = "camelCase")]
    Reasoning {
        /// The summary, a part at a time.
        #[serde(default)]
        summary: Vec<String>,
        /// The reasoning itself, where Codex shows it.
        #[serde(default)]
        content: Vec<String>,
    },
    /// A command the model ran.
    #[serde(rename_all = "camelCase")]
    CommandExecution {
        /// The item's id.
        id: String,
        /// The command.
        command: String,
        /// How it stands.
        status: ToolStatus,
        /// Its output, stdout and stderr together.
        #[serde(default)]
        aggregated_output: Option<String>,
        /// Its exit code.
        #[serde(default)]
        exit_code: Option<i32>,
    },
    /// Files the model changed.
    #[serde(rename_all = "camelCase")]
    FileChange {
        /// The item's id.
        id: String,
        /// The changes.
        changes: Vec<FileUpdateChange>,
        /// How it stands.
        status: ToolStatus,
    },
    /// A call of an MCP server's tool.
    #[serde(rename_all = "camelCase")]
    McpToolCall {
        /// The item's id.
        id: String,
        /// The server.
        server: String,
        /// The tool.
        tool: String,
        /// How it stands.
        status: ToolStatus,
        /// The arguments.
        arguments: Value,
        /// What the tool answered.
        #[serde(default)]
        result: Option<McpToolCallResult>,
        /// Why the call failed.
        #[serde(default)]
        error: Option<McpToolCallError>,
    },
    /// A search of the web.
    WebSearch(WebSearchItem),
    /// An image the model made.
    ImageGeneration(ImageGenerationItem),
    /// A call of one of the tools that drive sub-agents.
    #[serde(rename_all = "camelCase")]
    CollabAgentToolCall {
        /// The item's id.
        id: String,
        /// Which tool: `spawnAgent`, `sendInput`, `wait`, and others.
        tool: String,
        /// How it stands.
        status: ToolStatus,
        /// The threads of the sub-agents it reaches.
        #[serde(default)]
        receiver_thread_ids: Vec<String>,
        /// What it sent them.
        #[serde(default)]
        prompt: Option<String>,
        /// The model it asked for.
        #[serde(default)]
        model: Option<String>,
        /// How the sub-agents stand, by thread.
        #[serde(default)]
        agents_states: Value,
    },
    /// A sub-agent started, spoken to, interrupted or finished, as
    /// Codex says it on the thread of the agent that reached it, under
    /// the second version of its sub-agent tools
    /// (`core/src/tools/handlers/multi_agents_v2.rs:43-51`).
    #[serde(rename_all = "camelCase")]
    SubAgentActivity {
        /// `started`, `interacted`, `interrupted` or `completed`.
        kind: String,
        /// The sub-agent's thread.
        agent_thread_id: String,
        /// The sub-agent's place among the agents.
        #[serde(default)]
        agent_path: Option<String>,
        /// Its model.
        #[serde(default)]
        model: Option<String>,
    },
    /// The history compacted.
    ContextCompaction {},
    /// Any type the harness does not read.
    #[serde(other)]
    Other,
}

/// How a tool's item stands: the statuses of command executions, file
/// changes, MCP calls and sub-agent calls together (`v2/item.rs:1196,
/// 1278, 1324, 1342`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    /// Running.
    InProgress,
    /// Done.
    Completed,
    /// Failed.
    Failed,
    /// Refused.
    Declined,
    /// Interrupted.
    Interrupted,
}

impl ToolStatus {
    /// Whether the tool failed, was refused, or was interrupted.
    pub fn failed(self) -> bool {
        matches!(self, ToolStatus::Failed | ToolStatus::Declined | ToolStatus::Interrupted)
    }
}

/// One file changed (`v2/item.rs:1259-1263`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FileUpdateChange {
    /// The file.
    pub path: String,
    /// `add`, `delete` or `update`, with where an update moved it.
    pub kind: Value,
    /// The change, as a diff.
    pub diff: String,
}

/// What an MCP tool answered (`v2/mcp.rs:261-272`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolCallResult {
    /// The content blocks, as MCP's JSON.
    pub content: Vec<Value>,
    /// The structured content.
    #[serde(default)]
    pub structured_content: Option<Value>,
    /// The `_meta`.
    #[serde(rename = "_meta", default)]
    pub meta: Option<Value>,
}

/// Why an MCP call failed (`v2/mcp.rs:277-279`).
#[derive(Debug, Deserialize)]
pub struct McpToolCallError {
    /// Codex's words.
    pub message: String,
}

/// A search of the web (`ext/items/src/web_search.rs:10-48`).
#[derive(Debug, Deserialize)]
pub struct WebSearchItem {
    /// The item's id.
    pub id: String,
    /// What was searched for.
    pub query: String,
    /// What the search did: searched, opened a page, found in one.
    #[serde(default)]
    pub action: Option<Value>,
    /// What it found, where Codex has it.
    #[serde(default)]
    pub results: Option<Vec<Value>>,
}

/// An image the model made (`ext/items/src/image_generation.rs`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenerationItem {
    /// `in_progress`, `completed` or `failed`.
    pub status: String,
    /// The prompt the model asked with.
    #[serde(default)]
    pub revised_prompt: Option<String>,
    /// The image, base64 with no `data:` prefix. Stock app-server
    /// always sends the image here; a file id in its place is an
    /// image the harness cannot read (`image_generation.rs:80-97`).
    #[serde(default)]
    pub result: Option<String>,
    /// Why it failed, where it did.
    #[serde(default)]
    pub failure: Option<Value>,
}
