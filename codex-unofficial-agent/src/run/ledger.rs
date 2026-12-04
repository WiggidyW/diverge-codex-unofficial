//! The run's ledger: every message sent to Codex, and whether it has
//! entered the conversation.

use diverge_sdk::container_proxy::inside::agent::run::request::Message;
use serde_json::Value;
use tokio::sync::Mutex;

/// One message of the run: the one it started on, or a batch enqueued
/// into it.
pub struct Entry {
    /// Its id: the `clientUserMessageId` it is written with, which its
    /// echo carries back.
    pub uuid: String,
    /// The message, as Codex's input: kept so it can be written again
    /// to another app-server.
    pub input: Vec<Value>,
    /// The proxy's messages it was made of, whose user parts are
    /// yielded when it enters the conversation. Taken out when they are
    /// yielded, so they are yielded once. Empty for the run's own
    /// message, whose parts open the stream.
    pub messages: Vec<Message>,
    /// Whether it is written to the app-server in hand.
    pub state: State,
    /// Whether Codex has echoed it: it is in the conversation.
    pub echoed: bool,
}

/// Whether a message is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not written to any app-server yet, or to be written again to
    /// the next one.
    Held,
    /// Written to the app-server in hand.
    Written,
}

/// The ledger: the run's messages, in the order they were sent.
///
/// The rules:
///
/// 1. **One run's.** [`open`] empties it and enters the run's own
///    message, before any enqueue can enter one, since an enqueue waits
///    until the run's first app-server is up; [`clear`] empties it when
///    the run ends.
/// 2. **Entered under the writer lock, before the write**, so no echo
///    of Codex's can name a message that is not here.
/// 3. **Its own lock, held for one change and never across a write**,
///    so the reader, which takes it on every echo, never waits on a
///    write. Where both locks are held, the writer's is taken first.
/// 4. **A message is settled once echoed**: it is in the conversation,
///    and whatever becomes of the app-server, the conversation keeps
///    it.
static LEDGER: Mutex<Vec<Entry>> = Mutex::const_new(Vec::new());

/// Begin a run's ledger with its own message, not yet written.
pub async fn open(uuid: String, input: Vec<Value>) {
    let mut ledger = LEDGER.lock().await;
    ledger.clear();
    ledger.push(Entry { uuid, input, messages: Vec::new(), state: State::Held, echoed: false });
}

/// Enter one message.
pub async fn push(entry: Entry) {
    LEDGER.lock().await.push(entry);
}

/// Take a message back out: it was never the run's.
pub async fn remove(uuid: &str) {
    LEDGER.lock().await.retain(|entry| entry.uuid != uuid);
}

/// Mark a message held again: its write did not take, and it is
/// written when the run next writes.
pub async fn hold(uuid: &str) {
    let mut ledger = LEDGER.lock().await;
    if let Some(entry) = ledger.iter_mut().find(|entry| entry.uuid == uuid) {
        entry.state = State::Held;
    }
}

/// Empty the ledger: the run has ended.
pub async fn clear() {
    LEDGER.lock().await.clear();
}

/// Every message not yet written, in order, each marked written: its
/// id and its input.
pub async fn take_held() -> Vec<(String, Vec<Value>)> {
    let mut ledger = LEDGER.lock().await;
    let mut held = Vec::new();
    for entry in ledger.iter_mut().filter(|entry| entry.state == State::Held) {
        entry.state = State::Written;
        held.push((entry.uuid.clone(), entry.input.clone()));
    }
    held
}

/// Codex echoed the message `uuid`: it is in the conversation. What is
/// returned is the proxy's messages whose user parts are now to be
/// yielded: all of them the first time, and none after.
pub async fn echoed(uuid: &str) -> Vec<Message> {
    let mut ledger = LEDGER.lock().await;
    match ledger.iter_mut().find(|entry| entry.uuid == uuid) {
        Some(entry) => {
            entry.echoed = true;
            std::mem::take(&mut entry.messages)
        }
        None => Vec::new(),
    }
}

/// Whether every message of the run is in the conversation.
pub async fn settled() -> bool {
    LEDGER.lock().await.iter().all(|entry| entry.echoed)
}

/// Whether any message of the run is in the conversation.
pub async fn any_echoed() -> bool {
    LEDGER.lock().await.iter().any(|entry| entry.echoed)
}

/// The run goes on with another app-server: every message not in the
/// conversation is held, to be written to it.
pub async fn restart() {
    let mut ledger = LEDGER.lock().await;
    for entry in ledger.iter_mut().filter(|entry| !entry.echoed) {
        entry.state = State::Held;
    }
}
