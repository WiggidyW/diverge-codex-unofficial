//! The enqueue verb.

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
/// A batch with audio is refused where the model does not hear it:
/// see [`hearing`]. Then the writer lock is held throughout, so neither
/// the run's close nor a change of app-server is interleaved. Under it,
/// by what the [`Writer`](writer::Writer) is:
///
/// 1. **Open, a turn running:** the batch is entered in the [`ledger`]
///    before the write, so its echo always finds it, and is steered
///    into the turn. A steer Codex refuses, as it does once the turn
///    has ended, holds the batch, and the run writes it when it reads
///    the turn's end. Either way it is the run's.
/// 2. **Open, no turn running:** the batch is entered, and begins a
///    turn. Codex refusing it takes it back out, and is
///    [`Codex`](Refused::Codex).
/// 3. **Open, and the write fails**: the app-server is gone. The batch
///    is taken back out, and is [`Closed`](Refused::Closed).
/// 4. **Between app-servers:** the batch is entered, held, and written
///    to the next app-server when it is up. It is the run's.
/// 5. **Closed:** [`Closed`](Refused::Closed), and nothing entered.
pub async fn enqueue(messages: Vec<Message>, input: Vec<Value>, audio: bool) -> Result<(), Refused> {
    if audio {
        match hearing::known().await {
            None => return Err(Refused::Closed),
            Some(false) => return Err(Refused::Deaf),
            Some(true) => {}
        }
    }
    let uuid = Uuid::new_v4().to_string();
    let mut writer = writer::WRITER.lock().await;
    match &mut *writer {
        // Rule 5.
        writer::Writer::Closed => Err(Refused::Closed),
        // Rule 4.
        writer::Writer::Between => {
            ledger::push(ledger::Entry { uuid, input, messages, state: ledger::State::Held, echoed: false }).await;
            Ok(())
        }
        writer::Writer::Open(open) => {
            ledger::push(ledger::Entry { uuid: uuid.clone(), input: input.clone(), messages, state: ledger::State::Written, echoed: false }).await;
            match open.turn.clone() {
                // Rule 1.
                Some(turn) => match write::steer(open, &turn, &uuid, &input).await {
                    Ok(()) => Ok(()),
                    Err(Error::Rpc(_)) => {
                        ledger::hold(&uuid).await;
                        Ok(())
                    }
                    // Rule 3.
                    Err(_) => {
                        ledger::remove(&uuid).await;
                        Err(Refused::Closed)
                    }
                },
                // Rule 2.
                None => match write::start(open, Some(&uuid), &input).await {
                    Ok(()) => Ok(()),
                    Err(Error::Rpc(error)) => {
                        ledger::remove(&uuid).await;
                        Err(Refused::Codex(error.message))
                    }
                    // Rule 3.
                    Err(_) => {
                        ledger::remove(&uuid).await;
                        Err(Refused::Closed)
                    }
                },
            }
        }
    }
}
