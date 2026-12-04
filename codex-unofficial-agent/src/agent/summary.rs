//! Reasoning summaries.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How much of its reasoning the model says out loud: Codex's
/// `model_reasoning_summary`. What the run's reasoning chunks carry:
/// the summary, or, where a model gives none and Codex shows the
/// reasoning itself, the reasoning.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Summary {
    /// The model decides.
    Auto,
    /// Short.
    Concise,
    /// Long.
    Detailed,
    /// No summary: the reasoning chunks stay empty.
    None,
}
