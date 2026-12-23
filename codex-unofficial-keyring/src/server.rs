//! The MCP server: the keyring's state, and its tools, served by
//! caller.

use std::sync::Arc;

use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde_json::Value;

use crate::caller::{Permitted, served};
use crate::civilization::Civilization;
use crate::failure::Failure;
use crate::store::Store;
use crate::tools;

/// What every MCP session shares: the civilization connection and the
/// database pool, each made on first use, and what each Codex agent
/// template has been found to say.
#[derive(Default)]
pub struct State {
    /// The civilization, and the proxy it is reached through.
    pub civilization: Civilization,
    /// The credentials.
    pub store: Store,
    /// Which Codex agent templates may manage them.
    pub permitted: Permitted,
}

/// The server one MCP session is served by: every session the proxy
/// opens is a clone of one, so the state is the container's.
#[derive(Clone, Default)]
pub struct Server {
    state: Arc<State>,
}

impl Server {
    /// The state, which the API's routes share with the tools.
    pub fn state(&self) -> Arc<State> {
        Arc::clone(&self.state)
    }
}

/// The instructions a caller's MCP client is handed on connecting.
const INSTRUCTIONS: &str = "The keyring holds the credentials the Codex agents sign in with: one OpenAI API key, and any \
number of Codex access tokens. `set_codex_api_key` sets the key. `list_codex_access_tokens`, `add_codex_access_token` and `delete_codex_access_token` \
keep the tokens. `list_codex_access_token_runs` and `list_codex_api_key_runs` list the runs made on a credential. No \
tool returns a credential.";

/// A tool, its input schema the JSON Schema of `P`.
fn tool<P: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = serde_json::to_value(schemars::schema_for!(P)).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default();
    Tool::new(name, description, Arc::new(schema))
}

/// The keyring's tools.
fn all() -> Vec<Tool> {
    vec![
        tool::<tools::SetCodexApiKey>(tools::SET_CODEX_API_KEY, tools::SET_CODEX_API_KEY_DESCRIPTION),
        tool::<tools::ListCodexAccessTokens>(tools::LIST_CODEX_ACCESS_TOKENS, tools::LIST_CODEX_ACCESS_TOKENS_DESCRIPTION),
        tool::<tools::AddCodexAccessToken>(tools::ADD_CODEX_ACCESS_TOKEN, tools::ADD_CODEX_ACCESS_TOKEN_DESCRIPTION),
        tool::<tools::DeleteCodexAccessToken>(tools::DELETE_CODEX_ACCESS_TOKEN, tools::DELETE_CODEX_ACCESS_TOKEN_DESCRIPTION),
        tool::<tools::ListCodexAccessTokenRuns>(tools::LIST_CODEX_ACCESS_TOKEN_RUNS, tools::LIST_CODEX_ACCESS_TOKEN_RUNS_DESCRIPTION),
        tool::<tools::ListCodexApiKeyRuns>(tools::LIST_CODEX_API_KEY_RUNS, tools::LIST_CODEX_API_KEY_RUNS_DESCRIPTION),
    ]
}

/// The call's parameters, as the tool's `P`.
fn parameters<P: serde::de::DeserializeOwned>(request: CallToolRequestParams) -> Result<P, Failure> {
    serde_json::from_value(Value::Object(request.arguments.unwrap_or_default())).map_err(|error| Failure::Parameters(error.to_string()))
}

/// A tool's answer as a structured result.
fn structured<T: serde::Serialize>(answer: T) -> Result<Value, Failure> {
    serde_json::to_value(answer).map_err(|error| Failure::Parameters(error.to_string()))
}

/// The call, by the tool's name, to its answer.
async fn call(state: &State, request: CallToolRequestParams) -> Result<Value, Failure> {
    let name = request.name.to_string();
    match name.as_str() {
        tools::SET_CODEX_API_KEY => structured(tools::set_codex_api_key(state, parameters(request)?).await?),
        tools::LIST_CODEX_ACCESS_TOKENS => {
            let tools::ListCodexAccessTokens {} = parameters(request)?;
            structured(tools::list_codex_access_tokens(state).await?)
        }
        tools::ADD_CODEX_ACCESS_TOKEN => structured(tools::add_codex_access_token(state, parameters(request)?).await?),
        tools::DELETE_CODEX_ACCESS_TOKEN => structured(tools::delete_codex_access_token(state, parameters(request)?).await?),
        tools::LIST_CODEX_ACCESS_TOKEN_RUNS => structured(tools::list_codex_access_token_runs(state, parameters(request)?).await?),
        tools::LIST_CODEX_API_KEY_RUNS => structured(tools::list_codex_api_key_runs(state, parameters(request)?).await?),
        other => Err(Failure::Parameters(format!("the keyring has no tool named {other}"))),
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("codex-unofficial-keyring", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    /// The keyring's tools where the caller is served them, and none
    /// where it is not: see [`served`].
    async fn list_tools(&self, request: Option<PaginatedRequestParams>, context: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        let own = request.as_ref().and_then(|request| request.meta.as_ref());
        let tools = if served(&self.state.civilization, &self.state.permitted, &context, own).await { all() } else { Vec::new() };
        Ok(ListToolsResult::with_all_items(tools))
    }

    /// One of the keyring's tools, by name. The rules:
    ///
    /// 1. **A caller that is not served the tools has none to call.**
    ///    What is not listed to it cannot be called by it: a name is
    ///    then a protocol error, as a name the keyring has nowhere is.
    /// 2. **The call runs on a task of its own**, and is waited for,
    ///    so a request dropped part way does not leave a write half
    ///    made.
    /// 3. **The call's own failure is its error result**, for the
    ///    caller to read. It never carries a credential.
    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        // Rule 1.
        let listed = served(&self.state.civilization, &self.state.permitted, &context, request.meta.as_ref()).await;
        if !listed || !all().iter().any(|tool| tool.name == request.name) {
            return Err(ErrorData::invalid_params(format!("the keyring has no tool named {}", request.name), None));
        }
        // Rule 2.
        let state = Arc::clone(&self.state);
        let outcome = match tokio::spawn(async move { call(&state, request).await }).await {
            Ok(outcome) => outcome,
            Err(error) => Err(Failure::Ended(error.to_string())),
        };
        // Rule 3.
        Ok(CallToolResponse::from(match outcome {
            Ok(value) => CallToolResult::structured(value),
            Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.to_string())]),
        }))
    }
}
