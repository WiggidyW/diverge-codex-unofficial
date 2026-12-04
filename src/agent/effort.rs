//! Reasoning effort.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How much effort the model spends before answering: Codex's
/// `model_reasoning_effort`, its named rungs as Codex 0.173.0 spells
/// them. A model takes the rungs it has: one it has not is the model's
/// to refuse or to move to the nearest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    /// No reasoning.
    None,
    /// Least.
    Minimal,
    /// Little.
    Low,
    /// Balanced.
    Medium,
    /// More.
    High,
    /// More again.
    Xhigh,
    /// The most of the ordinary rungs.
    Max,
    /// Beyond `max`, where a model has it.
    Ultra,
    /// Reasoning that persists, where a model has it.
    Persistent,
}
