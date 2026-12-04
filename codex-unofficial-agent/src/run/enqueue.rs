//! The enqueue verb.

use std::pin::pin;

use diverge_sdk::container_proxy::inside::agent::run::request::Message;
use serde_json::Value;
use uuid::Uuid;

use crate::appserver::server::Error;

use super::hearing;
use super::ledger;
use super::write;
use super::writer;

/// Why an enqueue was not taken.
pub enum Refused {
    /// No run is open to write to: none started, or the one there was
    /// has ended. Nothing is taken.
    Closed,
    /// The batch has audio, and the model does not hear it.
    Deaf,
    /// Codex refused the batch: its words.
    Codex(String),
}

/// Hand the proxy's batch to the running conversation: ONE message,
/// every message's blocks in order, as `input`, answered the moment it
/// is the run's. `audio` is whether the batch has audio.
///
/// The writer lock is held for the whole write, so neither the run's
/// close nor a change of app-server is interleaved. Under it, by what
/// the [`Writer`](writer::Writer) is:
///
/// 1. **Between app-servers:** nothing is answered yet. The enqueue
///    waits, holding no lock, until the writer is open or closed, and
///    then goes by that. So a batch is never answered as the run's and
///    then lost with a run that never opened, or a credential that was
///    the last.
/// 2. **Closed:** [`Closed`](Refused::Closed), and nothing entered.
/// 3. **Open, the batch with audio the model does not hear:**
///    [`Deaf`](Refused::Deaf), and nothing entered: see [`hearing`].
/// 4. **Open, a turn running:** the batch is entered in the [`ledger`]
///    before the write, so its echo always finds it, and is steered
///    into the turn. A steer Codex refuses, as it does once the turn
///    has ended, holds the batch, and the run writes it when it reads
///    the turn's end. Either way it is the run's.
/// 5. **Open, no turn running:** the batch is entered, and begins a
///    turn. Codex refusing it takes it back out, and is
///    [`Codex`](Refused::Codex).
/// 6. **Open, and the write fails**: the app-server is gone. The batch
///    is taken back out, and is [`Closed`](Refused::Closed).
pub async fn enqueue(messages: Vec<Message>, input: Vec<Value>, audio: bool) -> Result<(), Refused> {
    let uuid = Uuid::new_v4().to_string();
    loop {
        let left = writer::left_between();
        let mut left = pin!(left);
        left.as_mut().enable();
        let mut held = writer::WRITER.lock().await;
        let open = match &mut *held {
            // Rule 1.
            writer::Writer::Between => {
                drop(held);
                left.await;
                continue;
            }
            // Rule 2.
            writer::Writer::Closed => return Err(Refused::Closed),
            writer::Writer::Open(open) => open,
        };
        // Rule 3.
        if audio && hearing::hears().await != Some(true) {
            return Err(Refused::Deaf);
        }
        ledger::push(ledger::Entry { uuid: uuid.clone(), input: input.clone(), messages, state: ledger::State::Written, echoed: false }).await;
        return match open.turn.clone() {
            // Rule 4.
            Some(turn) => match write::steer(open, &turn, &uuid, &input).await {
                Ok(()) => Ok(()),
                Err(Error::Rpc(_)) => {
                    ledger::hold(&uuid).await;
                    Ok(())
                }
                // Rule 6.
                Err(_) => {
                    ledger::remove(&uuid).await;
                    Err(Refused::Closed)
                }
            },
            // Rule 5.
            None => match write::start(open, Some(&uuid), &input).await {
                Ok(()) => Ok(()),
                Err(Error::Rpc(error)) => {
                    ledger::remove(&uuid).await;
                    Err(Refused::Codex(error.message))
                }
                // Rule 6.
                Err(_) => {
                    ledger::remove(&uuid).await;
                    Err(Refused::Closed)
                }
            },
        };
    }
}
