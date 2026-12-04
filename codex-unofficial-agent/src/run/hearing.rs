//! Whether the agent's model hears audio.

use tokio::sync::Mutex;

/// Whether the model hears audio, as the last app-server to start
/// said: none until one has.
///
/// Codex passes audio to a model only where its catalog says the model
/// takes it in, and otherwise replaces it with a line of text saying it
/// was left out. So the harness asks, and refuses a message with audio
/// for a model that does not hear it, rather than send it for nothing.
/// An app-server says before the run writes a message to it, so a run
/// open for writing always knows.
static HEARS: Mutex<Option<bool>> = Mutex::const_new(None);

/// Whether the model hears audio, as far as is known.
pub async fn hears() -> Option<bool> {
    *HEARS.lock().await
}

/// What the app-server just started says.
pub async fn heard(hears: bool) {
    *HEARS.lock().await = Some(hears);
}
