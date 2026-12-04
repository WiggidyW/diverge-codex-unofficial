//! What the chunk stream can fail with.

use serde_json::json;

use crate::appserver::protocol::TurnError;

use super::judge::Failure;

/// An error on the chunk stream, yielded wherever it falls, with no
/// verdict attached. Fatality is finality, and it is the consumer's
/// call: an error that anything at all follows was survivable news (a
/// non-fatal notification); the one the stream ends on is the run's
/// death (the fatal final chunk).
#[derive(Debug)]
pub enum Error {
    /// Codex said something that is not the protocol.
    Protocol(String),
    /// A turn failed, for a reason that is not the credential's:
    /// Codex's failure, where it gave one.
    Turn(Option<TurnError>),
    /// A credential is done with for this run: see [`Failure`]. The run
    /// goes on with the next, so this is news; with none left it is the
    /// last thing the run says, and so its death.
    Credential(Report),
    /// Codex exited of its own accord: the last of what it said on
    /// stderr, and the failure it had said it would not retry, where it
    /// said one.
    Exited {
        /// The last of stderr.
        stderr: String,
        /// The failure Codex said last.
        error: Option<TurnError>,
    },
    /// The next app-server could not be started, signed in, or given
    /// the conversation: why.
    Launch(String),
}

/// A credential that failed, named by its place and never its value.
#[derive(Debug)]
pub struct Report {
    /// What the credential is called: its kind and its id in the
    /// keyring, and a token's ending.
    pub credential: String,
    /// How it failed: usage, or authorization.
    pub failure: Failure,
    /// The agent's model.
    pub model: String,
    /// For usage, when the limit resets, epoch seconds, where Codex
    /// reported it.
    pub until: Option<f64>,
    /// Codex's words.
    pub error: String,
}

impl Error {
    /// The failure as a notification's message.
    pub fn message(&self) -> serde_json::Value {
        match self {
            Error::Protocol(why) => json!({ "kind": "protocol", "error": why }),
            Error::Turn(Some(error)) => json!({
                "kind": "turn",
                "error": error.message,
                "codex_error_info": error.codex_error_info,
                "details": error.additional_details,
            }),
            Error::Turn(None) => json!({ "kind": "turn", "error": "the turn failed, and codex did not say why" }),
            Error::Credential(report) => json!({
                "kind": "credential",
                "credential": report.credential,
                "problem": match report.failure {
                    Failure::Usage => "usage",
                    _ => "authorization",
                },
                "model": report.model,
                "until": report.until,
                "error": match report.failure {
                    Failure::Usage => format!("{} is out of usage for the model {}: its limit is reached, or its credits or spend limit are spent ({})", report.credential, report.model, report.error),
                    _ => format!("{} was refused: authorization failed ({})", report.credential, report.error),
                },
            }),
            Error::Exited { stderr, error } => json!({
                "kind": "codex",
                "error": match error {
                    Some(error) => format!("codex exited before the run was over, after: {}", error.message),
                    None => "codex exited before the run was over".to_owned(),
                },
                "stderr": stderr,
            }),
            Error::Launch(why) => json!({ "kind": "spawn", "error": why }),
        }
    }
}
