//! The agent: Codex's parameters, as the caller states them.
//!
//! This is what the `arguments` on the container's request must be,
//! and every type here derives its JSON Schema so `--schema` can print
//! it: [`schemars::schema_for!`] over [`Agent`] is the whole document,
//! carried by the image's `/.diverge/DIVERGE.md`. One member is not this
//! image's to define: `dependencies`, each a dependency tool template
//! exactly as the SDK's `shared::containers::dependencies::Template`
//! states one.
//!
//! Codex (OpenAI's Codex CLI) is an agent harness in its own right,
//! driven here as `codex app-server` with a `config.toml` the harness
//! writes under `CODEX_HOME`. Every field here names a key of that file
//! the harness renders: see [`config`](crate::config).
//!
//! What is deliberately ABSENT, and why, so nobody re-opens it without
//! a new fact:
//! - CREDENTIALS: the keyring's, never an argument.
//! - A PROVIDER: Codex speaks to OpenAI, with OpenAI's credentials.
//! - SANDBOX AND APPROVAL: the container is the sandbox. The harness
//!   always runs `danger-full-access` with approval `never`, because a
//!   prompt waits on a user who is not there.
//! - MCP SERVERS: always exactly one, the proxy's, `mcp_servers.diverge`.
//! - APPS, PLUGINS, THE SLEEP TOOL AND MEMORIES: always off. Memories
//!   especially: Codex makes them only from a thread's other, older
//!   threads, and the agent keeps one thread for its life.
//! - SKILLS: mounts; a directory under Codex's skills path is a skill,
//!   and no switch decides it.
//! - A CHOICE OF REASONING SUMMARY: `reasoning_summary` is on or off.
//!   On is `auto`, which OpenAI resolves to the most detailed summary a
//!   model offers; `concise` and `detailed` would only offer less, or
//!   be refused by a model without them.

mod agent;
mod effort;
mod verbosity;
mod web_search;

pub use agent::*;
pub use effort::*;
pub use verbosity::*;
pub use web_search::*;
