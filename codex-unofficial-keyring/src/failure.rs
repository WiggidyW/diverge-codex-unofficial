//! Why a tool call did not do what it was asked.

use std::fmt;

/// A tool call's failure, said to the caller as the tool's error
/// result. No failure ever carries a credential.
#[derive(Debug)]
pub enum Failure {
    /// The tool's parameters are not what it takes.
    Parameters(String),
    /// The civilization could not be reached.
    Civilization(String),
    /// The database could not be reached, or refused a statement.
    Store(String),
    /// A credential given is empty.
    Empty(&'static str),
    /// No access token has this id.
    NoToken(i64),
    /// The call's own task ended before it answered.
    Ended(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Parameters(why) => write!(f, "the parameters are not what this tool takes: {why}"),
            Failure::Civilization(why) => write!(f, "the civilization could not be reached: {why}"),
            Failure::Store(why) => write!(f, "the credentials could not be read or written: {why}"),
            Failure::Empty(member) => write!(f, "`{member}` is empty, and a credential is not"),
            Failure::NoToken(id) => write!(f, "no access token has the id {id}: `list_codex_access_tokens` lists the ones there are"),
            Failure::Ended(why) => write!(f, "the call ended before it answered: {why}"),
        }
    }
}

impl std::error::Error for Failure {}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Failure::Store(error.to_string())
    }
}
