//! Writing messages to the open app-server.

use serde_json::Value;

use crate::appserver::protocol::{TURN_START, TURN_STEER, TurnStartParams, TurnStartResponse, TurnSteerParams};
use crate::appserver::server::Error;

use super::ledger;
use super::writer::Open;

/// Begin a turn with `input`, under the id `uuid` where it is a
/// message: its id is returned, and recorded as the running turn.
/// Sent while a turn runs, Codex steers that turn instead, and its id
/// is what is returned.
pub async fn start(open: &mut Open, uuid: Option<&str>, input: &[Value]) -> Result<(), Error> {
    let response: TurnStartResponse = open.connection.request(TURN_START, TurnStartParams { thread_id: &open.thread_id, input, client_user_message_id: uuid }).await?;
    open.turn = Some(response.turn.id);
    Ok(())
}

/// Steer `input`, under the id `uuid`, into the turn `turn`.
pub async fn steer(open: &Open, turn: &str, uuid: &str, input: &[Value]) -> Result<(), Error> {
    let _: Value = open.connection.request(TURN_STEER, TurnSteerParams { thread_id: &open.thread_id, input, expected_turn_id: turn, client_user_message_id: uuid }).await?;
    Ok(())
}

/// Write every held message to the open app-server, in order, under
/// the writer lock the caller holds. What is returned is Codex's
/// refusals, one for each message it would not take. The rules:
///
/// 1. **While no turn runs, a message begins one**; while one runs, it
///    is steered into it.
/// 2. **A steer Codex refuses is held again, and so is every message
///    after it**: the turn has ended, or is ending, and the run writes
///    them when it reads that end. A turn is never begun in its place,
///    since the turn may have ended on a credential that failed.
/// 3. **A message Codex refuses as a turn is the run's no longer**: it
///    is taken out of the ledger, and the refusal is returned.
/// 4. **A message that cannot be written at all is held again**, and
///    so is every one after it: the app-server is gone, and the run
///    finds out by its output ending.
pub async fn held(open: &mut Open) -> Vec<String> {
    let mut refusals = Vec::new();
    let mut held = ledger::take_held().await.into_iter();
    while let Some((uuid, input)) = held.next() {
        // Rule 1.
        let (written, steered) = match open.turn.clone() {
            Some(turn) => (steer(open, &turn, &uuid, &input).await, true),
            None => (start(open, Some(&uuid), &input).await, false),
        };
        match written {
            Ok(()) => {}
            // Rule 3.
            Err(Error::Rpc(error)) if !steered => {
                ledger::remove(&uuid).await;
                refusals.push(error.message);
            }
            // Rules 2 and 4.
            Err(_) => {
                ledger::hold(&uuid).await;
                for (uuid, _) in held {
                    ledger::hold(&uuid).await;
                }
                break;
            }
        }
    }
    refusals
}
