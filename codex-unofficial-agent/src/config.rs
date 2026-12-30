//! Codex's `config.toml`, rendered from the agent.
//!
//! Every key written here is one the agent names or one the harness
//! always sets, and nothing else. The rules:
//!
//! 1. **The agent's knobs**: the model, its reasoning effort and
//!    summary, its verbosity, and web search. The summary is `auto`,
//!    the most detailed a model offers, or `none`.
//! 2. **No one is there to approve, and the container is the
//!    sandbox**: approval `never`, sandbox `danger-full-access`.
//! 3. **No credential is kept on disk**: the credentials store is
//!    `ephemeral`, so the API key given by login is held in memory
//!    alone. An access token is in the environment.
//! 4. **Sub-agents and image generation are the agent's to switch**;
//!    apps, plugins, the sleep tool and memories are always off, and a
//!    message steered into a turn does not cut off the answer being
//!    written.
//! 5. **No command the model runs is shown a credential**: every
//!    variable that can carry one is excluded from their environment.
//! 6. **Exactly one MCP server, the proxy's**, and a thread that
//!    cannot reach it does not start. A tool call takes as long as it
//!    takes: see [`TOOL_TIMEOUT`].
//! 7. **The provider is OpenAI's own**, which Codex selects by itself.
//!
//! Written before every run: the agent never changes, but the file is
//! the run's, and a mounted home may not carry one.

use std::collections::BTreeMap;
use std::io;

use serde::Serialize;

use crate::agent::{Agent, Effort, Verbosity, WebSearch};

/// Codex's home: its config, and the conversation's rollouts.
pub const CODEX_HOME: &str = "/root/.codex";

/// Where the file goes.
pub const CONFIG_FILE: &str = "/root/.codex/config.toml";

/// The name of the one MCP server.
pub const DIVERGE: &str = "diverge";

/// The file's shape: the keys, as Codex spells them
/// (`config/src/config_toml.rs`).
#[derive(Debug, Serialize)]
struct Config<'a> {
    model: &'a str,
    model_reasoning_effort: Effort,
    model_reasoning_summary: &'static str,
    model_verbosity: Verbosity,
    web_search: WebSearch,
    hide_agent_reasoning: bool,
    approval_policy: &'static str,
    sandbox_mode: &'static str,
    cli_auth_credentials_store: &'static str,
    agents: Agents,
    features: Features,
    shell_environment_policy: ShellEnvironmentPolicy,
    mcp_servers: BTreeMap<&'static str, McpServer>,
}

/// `[agents]`: whether the model may spawn sub-agents
/// (`core/src/config/mod.rs:4338-4342`).
#[derive(Debug, Serialize)]
struct Agents {
    enabled: bool,
}

/// `[features]` (`features/src/lib.rs`).
#[derive(Debug, Serialize)]
struct Features {
    /// Written `false` with sub-agents off, since it would switch them
    /// on whatever `[agents]` says (`core/src/config/mod.rs:1826-1833`);
    /// left to the model with them on.
    #[serde(skip_serializing_if = "Option::is_none")]
    multi_agent_v2: Option<bool>,
    image_generation: bool,
    apps: bool,
    plugins: bool,
    sleep_tool: bool,
    memories: bool,
    instant_interrupt: bool,
}

/// `[shell_environment_policy]`: what the model's commands are not
/// shown.
#[derive(Debug, Serialize)]
struct ShellEnvironmentPolicy {
    exclude: Vec<&'static str>,
}

/// One `mcp_servers` entry: a streamable HTTP server, by its URL.
#[derive(Debug, Serialize)]
struct McpServer {
    url: String,
    required: bool,
    tool_timeout_sec: f64,
}

/// The longest a tool call may take, seconds: some thirty years, which
/// is no limit. Codex has no way to say none: left out, it is 300
/// seconds (`codex-mcp/src/rmcp_client.rs:124`), and `0` ends every
/// call at once.
const TOOL_TIMEOUT: f64 = 1_000_000_000.0;

/// The file's contents for the agent.
pub fn render(agent: &Agent) -> Result<String, toml::ser::Error> {
    let mut mcp_servers = BTreeMap::new();
    // Rule 6.
    mcp_servers.insert(DIVERGE, McpServer { url: diverge_sdk::container_proxy::inside::mcp_url(), required: true, tool_timeout_sec: TOOL_TIMEOUT });
    toml::to_string(&Config {
        // Rule 1.
        model: &agent.model,
        model_reasoning_effort: agent.effort,
        model_reasoning_summary: if agent.reasoning_summary { "auto" } else { "none" },
        model_verbosity: agent.verbosity,
        web_search: agent.web_search,
        hide_agent_reasoning: false,
        // Rule 2.
        approval_policy: "never",
        sandbox_mode: "danger-full-access",
        // Rule 3.
        cli_auth_credentials_store: "ephemeral",
        // Rule 4.
        agents: Agents { enabled: agent.sub_agents },
        features: Features {
            multi_agent_v2: (!agent.sub_agents).then_some(false),
            image_generation: agent.image_generation,
            apps: false,
            plugins: false,
            sleep_tool: false,
            memories: false,
            instant_interrupt: false,
        },
        // Rule 5.
        shell_environment_policy: ShellEnvironmentPolicy { exclude: crate::credentials::VARIABLES.to_vec() },
        mcp_servers,
    })
}

/// Write the file for the agent, the home made as needed.
pub async fn write(agent: &Agent) -> io::Result<()> {
    let contents = render(agent).map_err(io::Error::other)?;
    tokio::fs::create_dir_all(CODEX_HOME).await?;
    tokio::fs::write(CONFIG_FILE, contents).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_mcp_server_is_the_proxys_and_its_calls_have_no_limit() {
        let rendered = render(&crate::agent::example(&"a1".repeat(32))).expect("TOML");
        let config: toml::Table = rendered.parse().expect("TOML");
        let servers = config["mcp_servers"].as_table().expect("a table");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[DIVERGE]["url"].as_str(), Some(diverge_sdk::container_proxy::inside::mcp_url().as_str()));
        assert_eq!(servers[DIVERGE]["tool_timeout_sec"].as_float(), Some(1e9));
        // The keyring is the harness's, and none of Codex's.
        assert!(!rendered.contains("keyring"));
    }
}
