//! The Codex agent.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Effort, Verbosity, WebSearch};

/// What the agent runs: the model, how it reasons and answers, and
/// what it may do. Every argument is required. No credential is an
/// argument.
//
// What Codex signs in with is in the agent's keyring, a tool every
// agent of this image declares and shares. See
// [`keyring`](crate::keyring).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    /// The model to run, as OpenAI names it.
    pub model: String,
    /// Whether the agent itself may change the credentials it signs
    /// in with: set the API key, list, add and delete access tokens,
    /// and list the runs made on each. With `false` it signs in from
    /// its keyring and cannot change what is in it.
    pub keyring_manager: bool,
    /// How much effort the model spends reasoning.
    pub effort: Effort,
    /// Whether the model's reasoning is shown: with `true`, the most
    /// detailed summary OpenAI gives of it; with `false`, none.
    pub reasoning_summary: bool,
    /// How long the model's answers run.
    pub verbosity: Verbosity,
    /// Whether, and how, the model may search the web.
    pub web_search: WebSearch,
    /// Whether the model may start sub-agents: other Codex agents it
    /// hands work to, on threads of their own, whose work the stream
    /// shows under the call that started them.
    pub sub_agents: bool,
    /// Whether the model may make images. Codex offers it only signed
    /// in with an access token of a paid ChatGPT plan, and only to a
    /// model that takes images in; signed in with the API key, the
    /// model has no way to make one.
    pub image_generation: bool,
}
