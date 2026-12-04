//! The writer lock.

use tokio::sync::{Mutex, Notify};

use crate::appserver::server::Connection;

/// Where a run's messages go.
pub enum Writer {
    /// No run is open: none started, or the one there was has ended.
    /// An enqueue is refused as closed.
    Closed,
    /// A run is open and no app-server is up to take a message: the
    /// first is starting, or one has failed and the next has not
    /// started. An enqueue waits for the writer to open or close.
    Between,
    /// A run is open, and this is its app-server. An enqueue is
    /// written to it.
    Open(Open),
}

/// The app-server a run's messages are written to.
pub struct Open {
    /// The connection.
    pub connection: Connection,
    /// The conversation's thread.
    pub thread_id: String,
    /// The thread's running turn, as Codex last said: none while it is
    /// idle. Set from the answer to the `turn/start` that began it and
    /// from `turn/started`; cleared by `turn/completed`. A message
    /// written while a turn runs is steered into it; one written while
    /// none does begins one.
    pub turn: Option<String>,
}

/// The writer: closed before a run starts and after it ends.
///
/// Holding this lock is the sole right to write a message to the
/// app-server, and to change what the writer is: an enqueue checks and
/// writes under one hold, the run records each turn's start and end
/// under one hold, and the run closes under one hold. So no message is
/// written into a run that has ended, and none is steered into a turn
/// whose end the run has already read. The lock is FIFO-fair, so
/// enqueues write in the order they arrived.
pub static WRITER: Mutex<Writer> = Mutex::const_new(Writer::Closed);

/// Rung whenever the writer is set open or closed, for the enqueues
/// waiting while it was between app-servers.
static LEFT_BETWEEN: Notify = Notify::const_new();

/// Set the writer, under the hold `writer`, to `to`; an enqueue waiting
/// while it was between app-servers looks again.
pub fn set(writer: &mut Writer, to: Writer) {
    let left = !matches!(to, Writer::Between);
    *writer = to;
    if left {
        LEFT_BETWEEN.notify_waiters();
    }
}

/// The bell that rings when the writer leaves `Between`: armed before
/// a look, so a change between the look and the wait is not missed.
pub fn left_between() -> tokio::sync::futures::Notified<'static> {
    LEFT_BETWEEN.notified()
}
