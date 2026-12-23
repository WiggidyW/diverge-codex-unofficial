//! The keyring's six tools.
//!
//! One sets the OpenAI API key. Three keep the Codex access
//! tokens: list them, add one, delete one. Two list the runs made on
//! a credential: an access token's, and the API key's. Nothing here
//! returns a credential: the API key is never read back, and an
//! access token is listed by its id and its last four characters.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::failure::Failure;
use crate::server::State;

/// `set_codex_api_key`: the tool's name.
pub const SET_CODEX_API_KEY: &str = "set_codex_api_key";

/// `set_codex_api_key`, as `tools/list` states it.
pub const SET_CODEX_API_KEY_DESCRIPTION: &str = "Set the OpenAI API key the Codex agents sign in with, in place of \
any that was set before. The key is kept, and is never returned by any tool. The runs of the key it replaces are deleted \
with it, for good.";

/// `list_codex_access_tokens`: the tool's name.
pub const LIST_CODEX_ACCESS_TOKENS: &str = "list_codex_access_tokens";

/// `list_codex_access_tokens`, as `tools/list` states it.
pub const LIST_CODEX_ACCESS_TOKENS_DESCRIPTION: &str = "List the Codex access tokens the Codex agents sign in with, oldest first. Each is given by its `id`, which `delete_codex_access_token` takes, the last four characters of the token as `ending`, when it was `added`, and its `usage` in the current interval: the fraction of its subscription `used`, when the interval ends as `resets_at`, when usage was last `reported_at`, and the models it is `exhausted` for. Once the interval has ended, `used` is 0, `resets_at` is null and `exhausted` is empty. The tokens themselves are never returned.";

/// `add_codex_access_token`: the tool's name.
pub const ADD_CODEX_ACCESS_TOKEN: &str = "add_codex_access_token";

/// `add_codex_access_token`, as `tools/list` states it.
pub const ADD_CODEX_ACCESS_TOKEN_DESCRIPTION: &str = "Add one Codex access token, a personal access token or an Agent Identity JWT, \
to the ones the Codex agents sign in with. Returns its `id`. A token that is there already is not added twice: its `id` \
is returned.";

/// `delete_codex_access_token`: the tool's name.
pub const DELETE_CODEX_ACCESS_TOKEN: &str = "delete_codex_access_token";

/// `delete_codex_access_token`, as `tools/list` states it.
pub const DELETE_CODEX_ACCESS_TOKEN_DESCRIPTION: &str = "Delete one Codex access token, by the `id` \
`list_codex_access_tokens` gives it. Its runs are deleted with it, for good.";

/// `list_codex_access_token_runs`: the tool's name.
pub const LIST_CODEX_ACCESS_TOKEN_RUNS: &str = "list_codex_access_token_runs";

/// `list_codex_access_token_runs`, as `tools/list` states it.
pub const LIST_CODEX_ACCESS_TOKEN_RUNS_DESCRIPTION: &str = "List the runs made on one Codex access token, by the \
token's `id`, newest first, at most `limit` of them. Each run has its `index`, when it began as `at`, and its `status`: `success`, \
`authorization_failure` or `usage_limited`. A failure also has `partial`: true where the run had gone some way before it \
failed, false where it failed up front. To read further back, give the `index` of the oldest run you have as `before_index`.";

/// `list_codex_api_key_runs`: the tool's name.
pub const LIST_CODEX_API_KEY_RUNS: &str = "list_codex_api_key_runs";

/// `list_codex_api_key_runs`, as `tools/list` states it.
pub const LIST_CODEX_API_KEY_RUNS_DESCRIPTION: &str = "List the runs made on the OpenAI API key that is set now, newest \
first, at most `limit` of them. Each run has its `index`, when it began as `at`, and its `status`: `success`, \
`authorization_failure` or `usage_limited`. A failure also has `partial`: true where the run had gone some way before it \
failed, false where it failed up front. To read further back, give the `index` of the oldest run you have as `before_index`.";

/// The most runs one call lists.
const MOST: u32 = 1000;

/// `set_codex_api_key`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCodexApiKey {
    /// The OpenAI API key. Not empty.
    pub codex_api_key: String,
}

/// `list_codex_access_tokens`'s parameters: none.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCodexAccessTokens {}

/// `add_codex_access_token`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddCodexAccessToken {
    /// The Codex access token. Not empty.
    pub codex_access_token: String,
}

/// `delete_codex_access_token`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteCodexAccessToken {
    /// The token's id, as `list_codex_access_tokens` gives it.
    pub id: i64,
}

/// `list_codex_access_token_runs`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCodexAccessTokenRuns {
    /// The token's id, as `list_codex_access_tokens` gives it.
    pub id: i64,
    /// The most runs to list: at least 1, and at most 1000.
    #[schemars(range(min = 1, max = 1000))]
    pub limit: u32,
    /// List only runs older than the run of this index. Absent
    /// lists from the newest.
    #[serde(default)]
    pub before_index: Option<i64>,
}

/// `list_codex_api_key_runs`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCodexApiKeyRuns {
    /// The most runs to list: at least 1, and at most 1000.
    #[schemars(range(min = 1, max = 1000))]
    pub limit: u32,
    /// List only runs older than the run of this index. Absent
    /// lists from the newest.
    #[serde(default)]
    pub before_index: Option<i64>,
}

/// What a tool with nothing to say answers: an empty object.
#[derive(Debug, Clone, Serialize)]
pub struct Done {}

/// `list_codex_access_tokens`'s answer.
#[derive(Debug, Clone, Serialize)]
pub struct CodexAccessTokens {
    /// The access tokens, oldest first.
    pub codex_access_tokens: Vec<CodexAccessToken>,
}

/// One access token, as it is listed.
#[derive(Debug, Clone, Serialize)]
pub struct CodexAccessToken {
    /// Its id.
    pub id: i64,
    /// The token's last four characters.
    pub ending: String,
    /// When it was added, RFC 3339, in UTC.
    pub added: String,
    /// What is known of its subscription's usage.
    pub usage: Usage,
}

/// What is known of a token's subscription's usage: what the agents
/// that ran on it last reported.
#[derive(Debug, Clone, Serialize)]
pub struct Usage {
    /// The fraction used, `0` to `1`, in this interval: `0` once its
    /// reset has passed, and for a token nobody has reported on.
    pub used: f64,
    /// When this interval ends and the usage resets, RFC 3339, in
    /// UTC; `null` where none was reported, and once it has passed.
    pub resets_at: Option<String>,
    /// When usage was last reported, RFC 3339, in UTC; `null` for a
    /// token nobody has reported on.
    pub reported_at: Option<String>,
    /// The models the token is refusing for want of usage, in this
    /// interval: empty once `resets_at` has passed.
    pub exhausted: Vec<String>,
}

/// `add_codex_access_token`'s answer.
#[derive(Debug, Clone, Serialize)]
pub struct Added {
    /// The token's id.
    pub id: i64,
}

/// Set the API key.
pub async fn set_codex_api_key(state: &State, parameters: SetCodexApiKey) -> Result<Done, Failure> {
    if parameters.codex_api_key.is_empty() {
        return Err(Failure::Empty("codex_api_key"));
    }
    state.store.set_api_key(state.civilization.client(), &parameters.codex_api_key).await?;
    Ok(Done {})
}

/// List the access tokens.
pub async fn list_codex_access_tokens(state: &State) -> Result<CodexAccessTokens, Failure> {
    let listed = state.store.list(state.civilization.client()).await?;
    let mut codex_access_tokens = Vec::with_capacity(listed.len());
    for token in listed {
        codex_access_tokens.push(CodexAccessToken {
            id: token.id,
            ending: token.ending,
            added: token.added,
            usage: Usage { used: token.used, resets_at: token.resets_at, reported_at: token.reported_at, exhausted: token.exhausted },
        });
    }
    Ok(CodexAccessTokens { codex_access_tokens })
}

/// Add an access token.
pub async fn add_codex_access_token(state: &State, parameters: AddCodexAccessToken) -> Result<Added, Failure> {
    if parameters.codex_access_token.is_empty() {
        return Err(Failure::Empty("codex_access_token"));
    }
    Ok(Added { id: state.store.add(state.civilization.client(), &parameters.codex_access_token).await? })
}

/// Delete an access token.
pub async fn delete_codex_access_token(state: &State, parameters: DeleteCodexAccessToken) -> Result<Done, Failure> {
    if state.store.delete(state.civilization.client(), parameters.id).await? {
        Ok(Done {})
    } else {
        Err(Failure::NoToken(parameters.id))
    }
}

/// The answer of the two tools that list runs.
#[derive(Debug, Clone, Serialize)]
pub struct Runs {
    /// The runs, newest first.
    pub runs: Vec<Run>,
}

/// One run, as it is listed.
#[derive(Debug, Clone, Serialize)]
pub struct Run {
    /// Its index: a number that tells it from every other run, and
    /// grows with time. It is no id: ids are the credentials'.
    pub index: i64,
    /// When it began, RFC 3339, in UTC.
    pub at: String,
    /// How it ended: `success`, `authorization_failure` or
    /// `usage_limited`.
    pub status: String,
    /// For a failure, whether the run had gone some way before it
    /// failed: `false` is a failure up front. Absent for a success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
}

/// `limit`, held to 1 through [`MOST`].
fn limit(limit: u32) -> Result<i64, Failure> {
    if limit == 0 || limit > MOST {
        return Err(Failure::Parameters(format!("`limit` is at least 1 and at most {MOST}")));
    }
    Ok(i64::from(limit))
}

/// Runs, as they are listed.
fn listed(runs: Vec<crate::store::Run>) -> Runs {
    Runs { runs: runs.into_iter().map(|run| Run { index: run.index, at: run.at, status: run.status, partial: run.partial }).collect() }
}

/// List the runs of one access token.
pub async fn list_codex_access_token_runs(state: &State, parameters: ListCodexAccessTokenRuns) -> Result<Runs, Failure> {
    let limit = limit(parameters.limit)?;
    if !state.store.exists(state.civilization.client(), parameters.id).await? {
        return Err(Failure::NoToken(parameters.id));
    }
    Ok(listed(state.store.runs_of_access_token(state.civilization.client(), parameters.id, parameters.before_index, limit).await?))
}

/// List the runs of the API key that is set now.
pub async fn list_codex_api_key_runs(state: &State, parameters: ListCodexApiKeyRuns) -> Result<Runs, Failure> {
    let limit = limit(parameters.limit)?;
    Ok(listed(state.store.runs_of_api_key(state.civilization.client(), parameters.before_index, limit).await?))
}
