//! The Codex agent.

use diverge_sdk::shared::containers::dependencies::Template;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Effort, Verbosity, WebSearch};

/// An agent running against Codex.
///
/// Every argument is required, and none has a default: what the agent
/// does is stated in full by whoever makes it. No credential is an
/// argument: what Codex signs in with is in the agent's keyring, a
/// dependency tool every agent of this image declares and shares. See
/// [`keyring`](crate::keyring).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    /// The model to run: `model`, in OpenAI's own naming.
    pub model: String,
    /// Whether the agent may manage the credentials in its keyring:
    /// set the API key, list, add and delete access tokens, and list
    /// the runs made on each. The agent has the keyring either way.
    /// `false` leaves it no tool of the keyring's to call.
    pub keyring_manager: bool,
    /// How much effort the model spends reasoning:
    /// `model_reasoning_effort`. See [`Effort`].
    pub effort: Effort,
    /// Whether the model's reasoning is shown: Codex's
    /// `model_reasoning_summary`, `auto` when `true`, the most detailed
    /// summary OpenAI gives of the model's reasoning, and `none` when
    /// `false`. What the stream's reasoning chunks carry.
    pub reasoning_summary: bool,
    /// How long the model's answers run: `model_verbosity`. See
    /// [`Verbosity`].
    pub verbosity: Verbosity,
    /// Whether, and how, the model may search the web: `web_search`.
    /// Codex performs the search itself. See [`WebSearch`].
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
    /// The tool containers this agent depends on, beside its keyring,
    /// each a dependency tool template the caller deploys and serves to
    /// it as an MCP server, exactly as the SDK's [`Template`] states
    /// one. Empty is none.
    pub dependencies: Vec<Template>,
}
