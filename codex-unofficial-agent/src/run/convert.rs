//! Codex's items, as the container's chunks.

use std::collections::HashMap;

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
///    call said first, under a fresh id. A web search is said only when
///    it completes, since Codex names its query only then.
/// 2. **The conversation's thread is the main thread**: its chunks
///    name no parent.
/// 3. **A sub-agent's thread is the call that reached it**: its chunks
///    name, as their parent, the call that started the sub-agent. Codex
///    says which threads a call reached in one of two ways: the
///    receivers of a call of its first sub-agent tools
///    (`collabAgentToolCall`), or the thread of a sub-agent's activity
///    under its second (`subAgentActivity`), which is said as a call of
///    `spawn_agent` when the sub-agent starts.
/// 4. **A thread no call has reached yet is held**, its chunks kept
///    until one does, since a sub-agent can speak before its start is
///    said. What is still held when the run ends is said as the main
///    thread's.
/// 5. **What Codex makes whole is said whole**: the model's words, its
///    reasoning and its images, each once, when its item completes.
pub struct Convert {
    /// The conversation's thread.
    thread: String,
    /// Tool calls begun and not ended: the thread and the item's id,
    /// and the id minted for it.
    calls: HashMap<(String, String), String>,
    /// Each sub-agent's thread, and the id of the call that reached it.
    children: HashMap<String, String>,
    /// Rule 4: each thread no call has reached yet, and its chunks.
    held: HashMap<String, Vec<AgenticLoopChunk>>,
    /// Chunks a thread's reaching has let go, to be said next.
    released: Vec<AgenticLoopChunk>,
}

/// Where a thread's chunks go.
enum Place {
    /// The main thread's: no parent.
    Main,
    /// A sub-agent's, under the call that reached it.
    Child(String),
    /// A thread no call has reached yet: held.
    Unreached,
}

impl Convert {
    /// The conversion of a run on `thread`.
    pub fn new(thread: String) -> Self {
        Convert { thread, calls: HashMap::new(), children: HashMap::new(), held: HashMap::new(), released: Vec::new() }
    }

    /// The conversation's thread is now `thread`: a new one, begun by
    /// another app-server for a message never taken.
    pub fn thread(&mut self, thread: String) {
        self.thread = thread;
    }

    /// Where a chunk of `thread` goes: rules 2, 3 and 4.
    fn place(&self, thread: &str) -> Place {
        if thread == self.thread {
            return Place::Main;
        }
        match self.children.get(thread) {
            Some(call) => Place::Child(call.clone()),
            None => Place::Unreached,
        }
    }

    /// The chunks an item beginning becomes: a tool's call, or nothing.
    pub fn started(&mut self, thread: &str, item: Item) -> Vec<AgenticLoopChunk> {
        let place = self.place(thread);
        let parent = match &place {
            Place::Child(call) => Some(call.clone()),
            Place::Main | Place::Unreached => None,
        };
        let chunks = self.begin(thread, parent, item);
        self.said(thread, place, chunks)
    }

    /// The chunks an item ending becomes.
    pub fn completed(&mut self, thread: &str, item: Item) -> Vec<AgenticLoopChunk> {
        let place = self.place(thread);
        let parent = match &place {
            Place::Child(call) => Some(call.clone()),
            Place::Main | Place::Unreached => None,
        };
        let chunks = self.end(thread, parent, item);
        self.said(thread, place, chunks)
    }

    /// What is said of `thread`'s chunks, and of whatever a reaching let
    /// go: rule 4.
    fn said(&mut self, thread: &str, place: Place, chunks: Vec<AgenticLoopChunk>) -> Vec<AgenticLoopChunk> {
        let mut said = match place {
            Place::Unreached => {
                self.held.entry(thread.to_owned()).or_default().extend(chunks);
                Vec::new()
            }
            Place::Main | Place::Child(_) => chunks,
        };
        said.append(&mut self.released);
        said
    }

    /// Rule 4: whatever is still held when the run ends, said as the
    /// main thread's.
    pub fn unreached(&mut self) -> Vec<AgenticLoopChunk> {
        self.held.drain().flat_map(|(_, chunks)| chunks).collect()
    }

    /// The chunks an item beginning becomes, under `parent`.
    fn begin(&mut self, thread: &str, parent: Option<String>, item: Item) -> Vec<AgenticLoopChunk> {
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
            Item::CollabAgentToolCall { id, tool, receiver_thread_ids, prompt, model, .. } => {
                let id = self.open(thread, &id);
                self.reach(&receiver_thread_ids, &id);
                vec![call(parent, id, &snake(&tool), json!({ "prompt": prompt, "model": model }).to_string())]
            }
            // Rule 1: said when it completes.
            Item::WebSearch(_)
            // Said once, when it completes.
            | Item::SubAgentActivity { .. }
            | Item::UserMessage { .. }
            | Item::AgentMessage { .. }
            | Item::Reasoning { .. }
            | Item::ImageGeneration(_)
            | Item::ContextCompaction { .. }
            | Item::Other => Vec::new(),
        }
    }

    /// The chunks an item ending becomes, under `parent`.
    fn end(&mut self, thread: &str, parent: Option<String>, item: Item) -> Vec<AgenticLoopChunk> {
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
            // Rule 3: a sub-agent of the second tools, said as the call
            // that started it, the first time it is heard of.
            Item::SubAgentActivity { kind, agent_thread_id, agent_path, model } => {
                if self.children.contains_key(&agent_thread_id) {
                    return Vec::new();
                }
                let id = uuid::Uuid::new_v4().to_string();
                let name = if kind == "started" { "spawn_agent".to_owned() } else { format!("sub_agent_{}", snake(&kind)) };
                let chunks = vec![
                    call(parent.clone(), id.clone(), &name, json!({ "agent_path": agent_path, "model": model }).to_string()),
                    response(parent, id.clone(), result(vec![ContentBlock::text(json!({ "agent_thread_id": agent_thread_id }).to_string())], false)),
                ];
                self.reach(std::slice::from_ref(&agent_thread_id), &id);
                chunks
            }
            Item::ContextCompaction { .. } => vec![notification(json!({ "kind": "compaction", "message": "codex compacted the conversation" }), false)],
            Item::AgentMessage { .. } | Item::UserMessage { .. } | Item::Other => Vec::new(),
        }
    }

    /// Rule 3: the threads `receivers` are reached by the call `id`,
    /// where no call has reached them before. Rule 4: what each held is
    /// let go, under that call.
    fn reach(&mut self, receivers: &[String], id: &str) {
        for receiver in receivers {
            if receiver == &self.thread || self.children.contains_key(receiver) {
                continue;
            }
            self.children.insert(receiver.clone(), id.to_owned());
            if let Some(held) = self.held.remove(receiver) {
                self.released.extend(held.into_iter().map(|chunk| parented(chunk, id)));
            }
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
            let mime = crate::content::sniffed(&data).unwrap_or("image/png");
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

/// A chunk held for a thread no call had reached, now under the call
/// `parent` that reached it.
fn parented(chunk: AgenticLoopChunk, parent: &str) -> AgenticLoopChunk {
    let parent = Some(parent.to_owned());
    match chunk {
        AgenticLoopChunk::AssistantTextContent(mut inner) => {
            inner.parent_tool_call_id = parent;
            AgenticLoopChunk::AssistantTextContent(inner)
        }
        AgenticLoopChunk::AssistantReasoning(mut inner) => {
            inner.parent_tool_call_id = parent;
            AgenticLoopChunk::AssistantReasoning(inner)
        }
        AgenticLoopChunk::AssistantImageContent(mut inner) => {
            inner.parent_tool_call_id = parent;
            AgenticLoopChunk::AssistantImageContent(inner)
        }
        AgenticLoopChunk::AssistantToolCall(mut inner) => {
            inner.parent_tool_call_id = parent;
            AgenticLoopChunk::AssistantToolCall(inner)
        }
        AgenticLoopChunk::ToolResponse(mut inner) => {
            inner.parent_tool_call_id = parent;
            AgenticLoopChunk::ToolResponse(inner)
        }
        chunk => chunk,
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
