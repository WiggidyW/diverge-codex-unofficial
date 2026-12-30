//! What the tool takes as its arguments.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which Codex agents the keyring is for.
//
// The tool holds the credentials Codex signs in with: one OpenAI API
// key, and any number of Codex access tokens. It is one for every
// agent that has it or names it with the same template. Its tools are
// for whoever has it, and its API is for the agents of the image named
// here: see [`api`](crate::api).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The digest of the Codex agent image whose agents sign in from
    /// this keyring, as `sha256:…`. A different digest is a different
    /// keyring, with credentials of its own.
    pub codex_agent_digest: String,
}
