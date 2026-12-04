//! The keyring's four tools.
//!
//! One sets the API key. Three keep the access tokens: list them, add
//! one, delete one. Nothing here returns a credential: the API key is
//! never read back, and an access token is listed by its id and its
//! last four characters.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::failure::Failure;
use crate::server::State;

/// `set_api_key`: the tool's name.
pub const SET_API_KEY: &str = "set_api_key";

/// `set_api_key`, as `tools/list` states it.
pub const SET_API_KEY_DESCRIPTION: &str = "Set the OpenAI API key the Codex agents sign in with, in place of any that was set \
before. The key is kept, and is never returned by any tool.";

/// `list_access_tokens`: the tool's name.
pub const LIST_ACCESS_TOKENS: &str = "list_access_tokens";

/// `list_access_tokens`, as `tools/list` states it.
pub const LIST_ACCESS_TOKENS_DESCRIPTION: &str = "List the Codex access tokens the Codex agents sign in with, oldest first. Each \
is given by its `id`, which `delete_access_token` takes, the last four characters of the token as `ending`, and when it was \
`added`. The tokens themselves are never returned.";

/// `add_access_token`: the tool's name.
pub const ADD_ACCESS_TOKEN: &str = "add_access_token";

/// `add_access_token`, as `tools/list` states it.
pub const ADD_ACCESS_TOKEN_DESCRIPTION: &str = "Add one Codex access token to the ones the Codex agents sign in with. Returns its \
`id`. A token that is there already is not added twice: its `id` is returned.";

/// `delete_access_token`: the tool's name.
pub const DELETE_ACCESS_TOKEN: &str = "delete_access_token";

/// `delete_access_token`, as `tools/list` states it.
pub const DELETE_ACCESS_TOKEN_DESCRIPTION: &str = "Delete one Codex access token, by the `id` `list_access_tokens` gives it.";

/// `set_api_key`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetApiKey {
    /// The OpenAI API key. Not empty.
    pub api_key: String,
}

/// `list_access_tokens`'s parameters: none.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAccessTokens {}

/// `add_access_token`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddAccessToken {
    /// The Codex access token. Not empty.
    pub access_token: String,
}

/// `delete_access_token`'s parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteAccessToken {
    /// The token's id, as `list_access_tokens` gives it.
    pub id: i64,
}

/// What a tool with nothing to say answers: an empty object.
#[derive(Debug, Clone, Serialize)]
pub struct Done {}

/// `list_access_tokens`'s answer.
#[derive(Debug, Clone, Serialize)]
pub struct AccessTokens {
    /// The access tokens, oldest first.
    pub access_tokens: Vec<AccessToken>,
}

/// One access token, as it is listed.
#[derive(Debug, Clone, Serialize)]
pub struct AccessToken {
    /// Its id.
    pub id: i64,
    /// The token's last four characters.
    pub ending: String,
    /// When it was added, RFC 3339, in UTC.
    pub added: String,
}

/// `add_access_token`'s answer.
#[derive(Debug, Clone, Serialize)]
pub struct Added {
    /// The token's id.
    pub id: i64,
}

/// Set the API key.
pub async fn set_api_key(state: &State, parameters: SetApiKey) -> Result<Done, Failure> {
    if parameters.api_key.is_empty() {
        return Err(Failure::Empty("api_key"));
    }
    state.store.set_api_key(state.daemon.client(), &parameters.api_key).await?;
    Ok(Done {})
}

/// List the access tokens.
pub async fn list_access_tokens(state: &State) -> Result<AccessTokens, Failure> {
    let listed = state.store.list(state.daemon.client()).await?;
    Ok(AccessTokens { access_tokens: listed.into_iter().map(|token| AccessToken { id: token.id, ending: token.ending, added: token.added }).collect() })
}

/// Add an access token.
pub async fn add_access_token(state: &State, parameters: AddAccessToken) -> Result<Added, Failure> {
    if parameters.access_token.is_empty() {
        return Err(Failure::Empty("access_token"));
    }
    Ok(Added { id: state.store.add(state.daemon.client(), &parameters.access_token).await? })
}

/// Delete an access token.
pub async fn delete_access_token(state: &State, parameters: DeleteAccessToken) -> Result<Done, Failure> {
    if state.store.delete(state.daemon.client(), parameters.id).await? {
        Ok(Done {})
    } else {
        Err(Failure::NoToken(parameters.id))
    }
}
