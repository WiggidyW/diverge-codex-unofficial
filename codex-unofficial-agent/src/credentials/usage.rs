//! How much of a ChatGPT plan's usage is used, as a run reports it.

use serde::Serialize;

use crate::appserver::protocol::RateLimitSnapshot;

/// How much of a plan's usage is used: one fraction, and when it
/// resets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Usage {
    /// The fraction used, `0` to `1`.
    pub used: f64,
    /// When it resets, epoch seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<f64>,
}

/// The usage a snapshot of a credential's limits reports, or none
/// where it reports no window with a reset.
///
/// The rules:
///
/// 1. **A plan has two windows**, a shorter and a longer, each with
///    its own percentage used and its own reset. They are not told
///    apart here: what is kept is the FULLEST, with its own reset,
///    since the fullest is the one that will refuse first.
/// 2. **A window with no reset is not reported**: a fraction that
///    never resets is no interval's.
/// 3. **The percentage becomes a fraction, at most `1`**: Codex can
///    report a window past its limit.
pub fn fullest(snapshot: &RateLimitSnapshot) -> Option<Usage> {
    [snapshot.primary, snapshot.secondary]
        .into_iter()
        .flatten()
        // Rule 2.
        .filter_map(|window| window.resets_at.map(|resets_at| (window.used_percent, resets_at)))
        // Rule 3.
        .map(|(percent, resets_at)| Usage { used: (f64::from(percent) / 100.0).clamp(0.0, 1.0), resets_at: Some(resets_at as f64) })
        // Rule 1.
        .max_by(|left, right| left.used.total_cmp(&right.used))
}
