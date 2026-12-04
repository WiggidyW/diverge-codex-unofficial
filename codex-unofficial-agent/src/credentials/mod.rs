//! What Codex signs in with, as the agent's keyring hands it.
//!
//! The agent holds no credential of its own. Its keyring holds them:
//! any number of Codex access tokens, and at most one OpenAI API key.
//! A run asks the keyring for the ones to try, in the order to try
//! them, and tells it what became of each: see
//! [`keyring`](crate::keyring).

pub mod usage;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

/// The variable Codex reads an access token from
/// (`login/src/auth/manager.rs:1662-1695`). An API key logged in with
/// the `ephemeral` store outranks it (`manager.rs:1629-1660`), so a
/// process is given exactly one of the two, never both.
const TOKEN: &str = "CODEX_ACCESS_TOKEN";

/// The variables an API key could be read from. The app-server reads
/// neither (`app-server/src/lib.rs:607-610`); they are cleared all the
/// same, so no key reaches Codex but the one it is given.
const API_KEYS: [&str; 2] = ["CODEX_API_KEY", "OPENAI_API_KEY"];

/// Every variable that can carry a credential: what a command the
/// model runs is never shown.
pub const VARIABLES: [&str; 3] = [TOKEN, API_KEYS[0], API_KEYS[1]];

/// Which kind of credential one is, as the keyring names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Codex access token: a ChatGPT plan's, with usage, which the
    /// keyring keeps.
    CodexAccessToken,
    /// The OpenAI API key: it has none.
    CodexApiKey,
}

/// One credential, as the keyring hands a run it.
#[derive(Clone, Deserialize)]
pub struct Credential {
    /// Which kind it is.
    pub kind: Kind,
    /// Its id in the keyring, which a report names it by.
    pub id: i64,
    /// A token's last four characters.
    #[serde(default)]
    ending: Option<String>,
    /// The credential itself.
    credential: String,
}

impl Credential {
    /// Give `command` this credential, if it is a token, and no other:
    /// every variable that can carry one is cleared first. A key is
    /// given by [`api_key`](Self::api_key) instead, once the
    /// app-server is up.
    pub fn give(&self, command: &mut Command) {
        for variable in VARIABLES {
            command.env_remove(variable);
        }
        if self.kind == Kind::CodexAccessToken {
            command.env(TOKEN, &self.credential);
        }
    }

    /// The API key, for `account/login/start`, if this is the key.
    pub fn api_key(&self) -> Option<&str> {
        match self.kind {
            Kind::CodexApiKey => Some(&self.credential),
            Kind::CodexAccessToken => None,
        }
    }

    /// What the credential is called wherever it is spoken of: its
    /// kind and its id, and a token's ending. Never its value.
    pub fn name(&self) -> String {
        match (self.kind, &self.ending) {
            (Kind::CodexAccessToken, Some(ending)) => format!("codex_access_token {} (…{ending})", self.id),
            (Kind::CodexAccessToken, None) => format!("codex_access_token {}", self.id),
            (Kind::CodexApiKey, _) => format!("codex_api_key {}", self.id),
        }
    }
}
