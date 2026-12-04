//! Codex's app-server: the process the harness drives, and the
//! protocol it speaks.
//!
//! `codex app-server` is Codex as a server on its stdio: the harness
//! writes requests and notifications to its stdin, one JSON object a
//! line, and reads answers, notifications and requests from its
//! stdout the same way. A run starts one, signed in with one
//! credential, and stops it when the run ends or the credential fails.
//!
//! [`server`] is the process and the connection; [`protocol`] is the
//! part of the protocol the harness speaks.

pub mod protocol;
pub mod server;
