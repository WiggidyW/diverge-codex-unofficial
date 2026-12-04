//! How much of a ChatGPT plan's usage is used, as a run reports it.

use serde::Serialize;

use crate::appserver::protocol::RateLimitSnapshot;

/// The general limit's id: the plan's usage of Codex as a whole. A
/// model may have a limit of its own beside it.
const GENERAL: &str = "codex";

/// How much of a limit is used: one fraction, and when it resets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Usage {
    /// The fraction used, `0` to `1`.
    pub used: f64,
    /// When it resets, epoch seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<f64>,
}

/// What one app-server has said of its token's limits.
///
/// The rules:
///
/// 1. **A token's usage is its general limit's** (`codex`): the fullest
///    of its windows that has a reset, as Codex last reported it. A
///    model's own limit does not count toward it.
/// 2. **A refusal is the limit Codex reported last**: Codex reports the
///    limit that refused right before the failure
///    (`core/src/session/turn.rs:2244-2249`).
/// 3. **A token refused for want of usage reports as its usage**: the
///    general limit's fraction where a model's own limit refused (none
///    seen is `0`); the refusing limit's own fraction where the general
///    limit refused (none seen is `1`, since it is refusing). **And as
///    its reset, the refusing limit's**, which is when the keyring stops
///    leaving the model out.
#[derive(Debug, Default)]
pub struct Limits {
    /// The general limit's usage, as last reported.
    general: Option<Usage>,
    /// The limit reported last: whether it is the general one, and its
    /// usage.
    last: Option<(bool, Usage)>,
}

impl Limits {
    /// What a snapshot of the token's limits says.
    pub fn read(&mut self, snapshot: &RateLimitSnapshot) {
        let general = snapshot.limit_id.as_deref().is_none_or(|limit| limit.eq_ignore_ascii_case(GENERAL));
        let Some(usage) = fullest(snapshot) else {
            return;
        };
        // Rule 1.
        if general {
            self.general = Some(usage);
        }
        // Rule 2.
        self.last = Some((general, usage));
    }

    /// The token's usage: rule 1.
    pub fn usage(&self) -> Option<Usage> {
        self.general
    }

    /// What a token refused for want of usage reports: rule 3.
    pub fn refused(&self) -> Usage {
        match self.last {
            Some((true, refusing)) => refusing,
            Some((false, refusing)) => Usage { used: self.general.map_or(0.0, |general| general.used), resets_at: refusing.resets_at },
            None => Usage { used: 1.0, resets_at: None },
        }
    }
}

/// The usage a snapshot of one limit reports, or none where it reports
/// no window with a reset.
///
/// The rules:
///
/// 1. **A limit has two windows**, a shorter and a longer, each with
///    its own percentage used and its own reset. What is kept is the
///    FULLEST, with its own reset, since the fullest is the one that
///    will refuse first.
/// 2. **A window with no reset is not reported**: a fraction that
///    never resets is no interval's.
/// 3. **The percentage becomes a fraction, at most `1`**: Codex can
///    report a window past its limit.
fn fullest(snapshot: &RateLimitSnapshot) -> Option<Usage> {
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
