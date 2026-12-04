//! Codex's items, as the container's chunks.

use std::collections::HashMap;

use base64::Engine as _;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{
    AgenticLoopChunk, AssistantImageContentChunk, AssistantReasoningChunk, AssistantTextContentChunk, AssistantToolCallChunk,
    ToolResponseChunk,
};
use rmcp::model::{CallToolResult, ContentBlock, ImageContent, MetaObject, TextContent};
use serde_json::{Value, json};

use crate::appserver::protocol::{ImageGenerationItem, Item, McpToolCallError, McpToolCallResult, ToolStatus, WebSearchItem};
use crate::config::DIVERGE;

use super::notification;

/// The run's conversion state, across every app-server it starts.
///
/// The rules:
///
/// 1. **A tool call's id is minted here**, a v4 uuid, when its item
///    starts, and its response is said under the same id when the item
///    completes. An item that completes without having started has its
///    call said first, under a fresh id.
/// 2. **The conversation's thread is the main thread**: its chunks
///    name no parent.
/// 3. **A sub-agent's thread is the call that reached it**: its chunks
///    name, as their parent, the call of the sub-agent tool whose
///    receivers include the thread. A thread no call has named yet is
///    taken as the main thread's.
/// 4. **What Codex makes whole is said whole**: the model's words, its
///    reasoning and its images, each once, when its item completes.
pub struct Convert {
    /// The conversation's thread.
    thread: String,
    /// Tool calls begun and not ended: the thread and the item's id,
    /// and the id minted for it.
    calls: HashMap<(String, String), String>,
    /// Each sub-agent's thread, and the id of the call that reached it.
    children: HashMap<String, String>,
}

impl Convert {
    /// The conversion of a run on `thread`.
    pub fn new(thread: String) -> Self {
        Convert { thread, calls: HashMap::new(), children: HashMap::new() }
    }

    /// The conversation's thread is now `thread`: a new one, begun by
    /// another app-server for a message never taken.
    pub fn thread(&mut self, thread: String) {
        self.thread = thread;
    }

    /// The parent a chunk of `thread` names: rules 2 and 3.
    fn parent(&self, thread: &str) -> Option<String> {
        if thread == self.thread {
            return None;
        }
        self.children.get(thread).cloned()
    }

    /// The chunks an item beginning becomes: a tool's call, or nothing.
    pub fn started(&mut self, thread: &str, item: Item) -> Vec<AgenticLoopChunk> {
        let parent = self.parent(thread);
        match item {
            Item::CommandExecution { id, command, .. } => {
                let id = self.open(thread, &id);
                vec![call(parent, id, "command_execution", command_arguments(&command))]
            }
            Item::FileChange { id, changes, .. } => {
                let id = self.open(thread, &id);
                vec![call(parent, id, "file_change", json!({ "changes": changes }).to_string())]
            }
            Item::McpToolCall { id, server, tool, arguments, .. } => {
                let id = self.open(thread, &id);
                vec![call(parent, id, &mcp_name(&server, &tool), arguments.to_string())]
            }
            Item::WebSearch(search) => {
                let id = self.open(thread, &search.id);
                vec![call(parent, id, "web_search", web_search_arguments(&search))]
            }
            Item::CollabAgentToolCall { id, tool, receiver_thread_ids, prompt, model, .. } => {
                let id = self.open(thread, &id);
                self.reach(&receiver_thread_ids, &id);
                vec![call(parent, id, &snake(&tool), json!({ "prompt": prompt, "model": model }).to_string())]
            }
            Item::UserMessage { .. }
            | Item::AgentMessage { .. }
            | Item::Reasoning { .. }
            | Item::ImageGeneration(_)
            | Item::ContextCompaction { .. }
            | Item::Other => Vec::new(),
        }
    }

    /// The chunks an item ending becomes.
    pub fn completed(&mut self, thread: &str, item: Item) -> Vec<AgenticLoopChunk> {
        let parent = self.parent(thread);
        match item {
            Item::AgentMessage { text, .. } if !text.is_empty() => vec![AgenticLoopChunk::AssistantTextContent(AssistantTextContentChunk {
                r#type: Default::default(),
                parent_tool_call_id: parent,
                logprobs: None,
                inner: TextContent::new(text),
            })],
            Item::Reasoning { summary, content, .. } => {
                // The summary where there is one; the reasoning itself
                // where Codex shows it and there is no summary.
                let text = if summary.is_empty() { content.join("\n\n") } else { summary.join("\n\n") };
                if text.is_empty() {
                    return Vec::new();
                }
                vec![AgenticLoopChunk::AssistantReasoning(AssistantReasoningChunk {
                    r#type: Default::default(),
                    parent_tool_call_id: parent,
                    logprobs: None,
                    inner: TextContent::new(text),
                })]
            }
            Item::CommandExecution { id, command, status, aggregated_output, exit_code } => {
                let (id, mut chunks) = self.close(thread, &id, parent.clone(), "command_execution", || command_arguments(&command));
                let mut output = aggregated_output.unwrap_or_default();
                if let Some(code) = exit_code.filter(|code| *code != 0) {
                    output = format!("{output}\n(exit code {code})");
                }
                chunks.push(response(parent, id, result(vec![ContentBlock::text(output)], status.failed())));
                chunks
            }
            Item::FileChange { id, changes, status } => {
                let (id, mut chunks) = self.close(thread, &id, parent.clone(), "file_change", || json!({ "changes": changes }).to_string());
                let lines = changes
                    .iter()
                    .map(|change| format!("{} {}", change.kind.get("type").and_then(Value::as_str).unwrap_or("update"), change.path))
                    .collect::<Vec<_>>()
                    .join("\n");
                chunks.push(response(parent, id, result(vec![ContentBlock::text(lines)], status.failed())));
                chunks
            }
            Item::McpToolCall { id, server, tool, status, arguments, result: answered, error } => {
                let (id, mut chunks) = self.close(thread, &id, parent.clone(), &mcp_name(&server, &tool), || arguments.to_string());
                chunks.push(response(parent, id, mcp_result(status, answered, error)));
                chunks
            }
            Item::WebSearch(search) => {
                let (id, mut chunks) = self.close(thread, &search.id, parent.clone(), "web_search", || web_search_arguments(&search));
                // The action, and behind it the results, where Codex
                // has them: a part of their own.
                let mut content = vec![ContentBlock::text(search.action.as_ref().map(Value::to_string).unwrap_or_default())];
                if let Some(results) = &search.results {
                    content.push(ContentBlock::text(Value::Array(results.clone()).to_string()));
                }
                chunks.push(response(parent, id, result(content, false)));
                chunks
            }
            Item::ImageGeneration(image) => image_chunks(parent, image),
            Item::CollabAgentToolCall { id, tool, status, receiver_thread_ids, prompt, model, agents_states } => {
                let (id, mut chunks) = self.close(thread, &id, parent.clone(), &snake(&tool), || json!({ "prompt": prompt, "model": model }).to_string());
                self.reach(&receiver_thread_ids, &id);
                let answer = json!({ "receiver_thread_ids": receiver_thread_ids, "agents_states": agents_states });
                chunks.push(response(parent, id, result(vec![ContentBlock::text(answer.to_string())], status.failed())));
                chunks
            }
            Item::ContextCompaction { .. } => vec![notification(json!({ "kind": "compaction", "message": "codex compacted the conversation" }), false)],
            Item::AgentMessage { .. } | Item::UserMessage { .. } | Item::Other => Vec::new(),
        }
    }

    /// Rule 3: the threads `receivers` are reached by the call `id`.
    fn reach(&mut self, receivers: &[String], id: &str) {
        for receiver in receivers {
            self.children.entry(receiver.clone()).or_insert_with(|| id.to_owned());
        }
    }

    /// Rule 1: an id minted for an item beginning.
    fn open(&mut self, thread: &str, item: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.calls.insert((thread.to_owned(), item.to_owned()), id.clone());
        id
    }

    /// Rule 1: the id an item ending answers under, and the call it
    /// never had, put first, where it never began.
    fn close(&mut self, thread: &str, item: &str, parent: Option<String>, name: &str, arguments: impl FnOnce() -> String) -> (String, Vec<AgenticLoopChunk>) {
        match self.calls.remove(&(thread.to_owned(), item.to_owned())) {
            Some(id) => (id, Vec::new()),
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                let chunks = vec![call(parent, id.clone(), name, arguments())];
                (id, chunks)
            }
        }
    }
}

/// An image the model made: the image, as an image, its type read from
/// its bytes; or, where none was made, a notification saying why.
fn image_chunks(parent: Option<String>, image: ImageGenerationItem) -> Vec<AgenticLoopChunk> {
    match (image.status.as_str(), image.result) {
        ("completed", Some(data)) if !data.is_empty() => {
            let mime = sniff(&data);
            vec![AgenticLoopChunk::AssistantImageContent(AssistantImageContentChunk {
                r#type: Default::default(),
                parent_tool_call_id: parent,
                inner: ImageContent::new(data, mime),
            })]
        }
        _ => vec![notification(
            json!({
                "kind": "image_generation",
                "error": "codex could not make the image",
                "failure": image.failure,
                "prompt": image.revised_prompt,
            }),
            false,
        )],
    }
}

/// An image's type, read from its first bytes: PNG, JPEG, GIF or WebP.
/// Codex names none, and asks for none.
fn sniff(base64: &str) -> &'static str {
    let head: String = base64.chars().take(16).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(head.as_bytes()).unwrap_or_default();
    match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        _ => "image/png",
    }
}

/// A sub-agent tool's name, as the stream names tools: `spawnAgent` is
/// `spawn_agent`.
fn snake(name: &str) -> String {
    let mut snake = String::with_capacity(name.len() + 4);
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            snake.push('_');
            snake.push(character.to_ascii_lowercase());
        } else {
            snake.push(character);
        }
    }
    snake
}

/// An MCP call's name: the tool's, the server being the proxy's;
/// another server's is named ahead of it.
fn mcp_name(server: &str, tool: &str) -> String {
    if server == DIVERGE { tool.to_owned() } else { format!("{server}/{tool}") }
}

/// An MCP call's result, as MCP's own: the content blocks read as
/// rmcp's, a block that does not read kept as a text block of its
/// JSON; `structuredContent` and `_meta` carried; an error without a
/// result as one text block of its message.
fn mcp_result(status: ToolStatus, answered: Option<McpToolCallResult>, error: Option<McpToolCallError>) -> CallToolResult {
    match answered {
        Some(answered) => {
            let content = answered
                .content
                .into_iter()
                .map(|block| serde_json::from_value::<ContentBlock>(block.clone()).unwrap_or_else(|_| ContentBlock::text(block.to_string())))
                .collect();
            let mut converted = result(content, status.failed());
            converted.structured_content = answered.structured_content;
            converted.meta = answered.meta.and_then(|meta| match meta {
                Value::Object(map) => Some(MetaObject(map)),
                _ => None,
            });
            converted
        }
        None => result(vec![ContentBlock::text(error.map(|error| error.message).unwrap_or_else(|| "the call returned no result".to_owned()))], true),
    }
}

/// A tool's result: its content, and whether it failed.
fn result(content: Vec<ContentBlock>, failed: bool) -> CallToolResult {
    let mut result = CallToolResult::success(content);
    result.is_error = Some(failed);
    result
}

/// A command's arguments, as JSON text.
fn command_arguments(command: &str) -> String {
    json!({ "command": command }).to_string()
}

/// A web search's arguments, as JSON text.
fn web_search_arguments(search: &WebSearchItem) -> String {
    json!({ "query": search.query, "action": search.action }).to_string()
}

/// A tool call chunk.
fn call(parent: Option<String>, id: String, name: &str, arguments: String) -> AgenticLoopChunk {
    AgenticLoopChunk::AssistantToolCall(AssistantToolCallChunk {
        r#type: Default::default(),
        parent_tool_call_id: parent,
        id,
        meta: None,
        name: name.to_owned(),
        arguments: Some(arguments),
    })
}

/// A tool response chunk.
fn response(parent: Option<String>, id: String, inner: CallToolResult) -> AgenticLoopChunk {
    AgenticLoopChunk::ToolResponse(ToolResponseChunk { r#type: Default::default(), parent_tool_call_id: parent, id, inner })
}
