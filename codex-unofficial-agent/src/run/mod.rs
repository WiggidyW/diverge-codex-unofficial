//! The run on Codex's app-server: starting it, the enqueue verb
//! against it, and the chunk stream it becomes.
//!
//! One run at a time is one app-server at a time, behind two locks:
//! [`writer::WRITER`] is where the run's messages go (holding it is the
//! sole right to write one, and to change what the writer is), and the
//! [`ledger`] is every message of the run and whether it is in the
//! conversation yet, which the reader marks as Codex echoes each one,
//! yielding its user parts where it entered.
//!
//! The rules, in order:
//!
//! 1. **A run opens at its claim**: the writer is set between
//!    app-servers ([`open`]), so a message enqueued while the first
//!    app-server starts is held for it.
//! 2. **An enqueue is answered the moment the message is the run's**:
//!    steered into the running turn, beginning one, or held for the
//!    next app-server. Codex takes a steered message at its next step.
//! 3. **An enqueue checks the run open, enters its batch in the ledger
//!    and writes, all under one writer hold**; the run records each
//!    turn's start and end, and closes, under the same lock. So nothing
//!    is written into a run that has ended, and an enqueue after the
//!    close is refused as closed.
//! 4. **The ledger's lock is held for one change, never across a
//!    write.**
//! 5. **A credential that fails is replaced**: the app-server is
//!    stopped, the next started on the same thread, and the
//!    conversation carried to it: see [`judge`] and
//!    [`stream`](stream::start).
//! 6. **The run ends when nothing runs, nothing is held, and every
//!    message is in the conversation.**
//!
//! Failures travel as the stream's [`Error`], verdict unattached:
//! FATALITY IS FINALITY, the consumer's to decide by what follows.
//!
//! Deadlock audit: the reader takes the writer only to record a turn's
//! start or end, and the ledger only for one change; the connection's
//! own reader, which hands every answer to the request awaiting it,
//! takes neither. So a request awaited under the writer lock is always
//! answered, and no lock-order cycle exists: every nested hold is
//! writer then ledger.

mod convert;
pub mod enqueue;
mod error;
mod hearing;
mod judge;
mod launch;
mod ledger;
mod stream;
mod write;
mod writer;


pub use stream::{Refused, close, start};

use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{AgenticLoopChunk, NotificationChunk};
use serde_json::Value;

/// Open a run at its claim: messages enqueued from here on are held
/// for its first app-server. Rule 1.
pub async fn open() {
    *writer::WRITER.lock().await = writer::Writer::Between;
}

/// A notification chunk, its fatality the caller's verdict.
pub fn notification(message: Value, is_fatal: bool) -> AgenticLoopChunk {
    AgenticLoopChunk::Notification(NotificationChunk { r#type: Default::default(), is_fatal, message, meta: None })
}
