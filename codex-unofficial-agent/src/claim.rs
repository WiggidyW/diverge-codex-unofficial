//! The run lock: one run at a time, and never a refusal for a run
//! that is merely still settling.

use tokio::sync::{OnceCell, watch};

/// Where the container is between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No run: the next request takes the lock at once.
    Idle,
    /// A run is streaming: the next request is refused.
    Running,
    /// A run's stream has ended and its settlement (the writer closed,
    /// so no `/enqueue` is taken for it) is on a task that has not
    /// finished yet: the next request WAITS for it, and then takes the
    /// lock. Never a refusal: a settlement takes microseconds, and a
    /// request that happened to land inside them is not a parallel run.
    Settling,
}

/// The phase, and every change of it told to whoever waits.
static PHASE: OnceCell<watch::Sender<Phase>> = OnceCell::const_new();

/// The phase, made idle the first time it is asked for.
async fn phase() -> &'static watch::Sender<Phase> {
    PHASE.get_or_init(|| async { watch::Sender::new(Phase::Idle) }).await
}

/// The run lock, held.
///
/// One run at a time, not one per container: the conversation and the
/// filesystem are one, and a second run beside the first would share
/// both; but a run AFTER the first resumes the same conversation.
///
/// Taken by [`take`](Self::take); the phase is `Running` while it is
/// held. The run's stream ending turns the phase to `Settling` by
/// [`settling`](Self::settling), before the settlement task starts;
/// dropping the claim (the settlement task's last act) turns it to
/// `Idle` and wakes every request waiting on it. A claim dropped on a
/// refusal before any stream existed goes straight from `Running` to
/// `Idle`, since there was nothing to settle.
#[must_use = "dropping the claim releases the run lock"]
pub struct Claim(());

/// A run is in progress: the request is refused, not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl Claim {
    /// Take the lock: at once when the container is idle, after the
    /// settlement when one is in flight, or not at all ([`Busy`]) when
    /// a run is streaming.
    ///
    /// The look and the change are one step of the phase's own, so two
    /// requests never both find it idle; and the wait is for a change
    /// seen since the look, so a settlement finishing between the two
    /// is not missed.
    pub async fn take() -> Result<Self, Busy> {
        let phase = phase().await;
        let mut changes = phase.subscribe();
        loop {
            let mut found = Phase::Settling;
            phase.send_if_modified(|current| {
                found = *current;
                if *current == Phase::Idle {
                    *current = Phase::Running;
                    return true;
                }
                false
            });
            match found {
                Phase::Idle => return Ok(Claim(())),
                Phase::Running => return Err(Busy),
                Phase::Settling => {
                    let _ = changes.wait_for(|current| *current != Phase::Settling).await;
                }
            }
        }
    }

    /// The run's stream has ended and its settlement is about to run:
    /// requests from here on wait instead of being refused.
    pub fn settling(&self) {
        if let Some(phase) = PHASE.get() {
            phase.send_replace(Phase::Settling);
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(phase) = PHASE.get() {
            phase.send_replace(Phase::Idle);
        }
    }
}
