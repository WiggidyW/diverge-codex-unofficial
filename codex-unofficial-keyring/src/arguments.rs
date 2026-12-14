//! What the tool takes as its arguments.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which Codex agents the keyring is for.
//
// The tool holds the credentials Codex signs in with: one OpenAI API
// key, and any number of Codex access tokens. It is one for every
// agent that has it with the same arguments, and it serves its tools
// to whoever has it; except that an agent of the Codex agent's own
// image is served them only where its template says it may be. See
// [`caller`](crate::caller).
//
// A Codex agent declares the tool itself, and gives its own image's
// digest, which it is told at its registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The digest of the Codex agent image whose agents sign in from
    /// this keyring, as `sha256:…`. A different digest is a different
    /// keyring, with credentials of its own.
    pub codex_agent_digest: String,
}
