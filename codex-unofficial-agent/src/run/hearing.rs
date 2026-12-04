//! Whether the agent's model hears audio.

use std::pin::pin;

use tokio::sync::{Mutex, Notify};

use super::writer::{WRITER, Writer};

/// Whether the model hears audio, as the last app-server to start
/// said: none until one has.
///
/// Codex passes audio to a model only where its catalog says the model
/// takes it in, and otherwise replaces it with a line of text saying it
/// was left out. So the harness asks, and refuses a message with audio
/// for a model that does not hear it, rather than send it for nothing.
static HEARS: Mutex<Option<bool>> = Mutex::const_new(None);

/// Rung when [`HEARS`] is set, and when a run closes.
static HEARD: Notify = Notify::const_new();

/// Whether the model hears audio, as far as is known.
pub async fn hears() -> Option<bool> {
    *HEARS.lock().await
}

/// What the app-server just started says.
pub async fn heard(hears: bool) {
    *HEARS.lock().await = Some(hears);
    HEARD.notify_waiters();
}

/// A run has closed: whoever waits on [`known`] looks again.
pub fn closed() {
    HEARD.notify_waiters();
}

/// Whether the model hears audio, waited for until an app-server has
/// said: none if no run is open to say it. Only a message enqueued
/// while the first app-server of the container's life is starting
/// waits at all.
///
/// The bell is armed before each look, so an answer that comes
/// between the look and the wait is not missed.
pub async fn known() -> Option<bool> {
    loop {
        let notified = HEARD.notified();
        let mut notified = pin!(notified);
        notified.as_mut().enable();
        if let Some(hears) = hears().await {
            return Some(hears);
        }
        if matches!(*WRITER.lock().await, Writer::Closed) {
            return None;
        }
        notified.await;
    }
}
