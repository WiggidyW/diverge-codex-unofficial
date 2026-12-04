//! Web search.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether, and how, the model may search the web: Codex's
/// `web_search`, its four values as Codex spells them. Codex performs
/// the search itself: it is a capability of the upstream, not a tool
/// the caller serves. The stream shows each search as a call of the
/// tool `web_search`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WebSearch {
    /// No search at all.
    Disabled,
    /// Search over a cached index.
    Cached,
    /// Search over the live index.
    Indexed,
    /// Live fetches of the pages themselves.
    Live,
}
