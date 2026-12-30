//! `codex-unofficial-keyring`, as a tool container: the credentials
//! the Codex agents sign in with, and the tools that keep them.
//!
//! The keyring holds one OpenAI API key and any number of Codex
//! access tokens, in its compartment of the scope `template`. It
//! serves six tools, [`tools`]: one sets the key, three list, add and
//! delete the tokens, and two list the runs made on a credential. No
//! tool returns a credential.
//!
//! It takes one argument: the image digest of the Codex agent. Its
//! tools are for whoever has it; its API is for the agents of that
//! image alone, by the caller the civilization attests on each request.
//! It asks nothing of the civilization.
//!
//! The program is an HTTP server on the container's loopback, at the
//! port [`diverge_sdk::container_proxy::inside::port()`] names, and
//! the proxy beside it is its only caller: `POST /register` once,
//! the MCP server at `/mcp`, and the API a Codex agent signs in
//! through, beneath `/api`: see [`api`]. `--schema`, the program's one
//! argument, prints the JSON Schema of the arguments it takes, which
//! is the `schema` of the image's `/.diverge/DIVERGE.md` frontmatter.
//!
//! # Nothing of the proxy's is counted on at the start
//!
//! The host injects the proxy at runtime, and it may not be up when
//! the program starts. So the database is reached when a call first
//! needs it, and kept.

mod api;
mod arguments;
mod failure;
mod register;
mod server;
mod store;
mod tools;

use std::io::Write as _;
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};

use crate::arguments::Arguments;
use crate::server::Server;

/// The program: the server, or — on `--schema` — the schema.
///
/// `--schema` alone prints the JSON Schema of [`Arguments`] on stdout
/// and exits 0; no argument is the server, for the container's life;
/// anything else is a usage line on stderr and exit 2. The image's
/// entrypoint never passes the argument: it exists so
/// `/.diverge/DIVERGE.md` is written from the type the registration
/// reads.
fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => {}
        (Some(argument), None) if argument == "--schema" => return schema(),
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: codex-unofficial-keyring [--schema]");
            std::process::exit(2);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the runtime could not be built");
    runtime.block_on(serve());
}

/// `--schema`: the JSON Schema of [`Arguments`], pretty-printed on
/// stdout with a trailing newline; a failure to write it is said on
/// stderr and exit 1, never a partial schema passed off as the answer.
fn schema() {
    let text = match serde_json::to_string_pretty(&schemars::schema_for!(Arguments)) {
        Ok(text) => text,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = writeln!(std::io::stdout(), "{text}") {
        let _ = writeln!(std::io::stderr(), "{error}");
        std::process::exit(1);
    }
}

/// The server, for the container's life, bound on the loopback: the
/// proxy is the only thing that dials it, and it is beside it. Every
/// MCP session the proxy opens shares one [`Server`], so the database
/// pool is made once.
async fn serve() {
    let server = Server::default();
    // The API's routes share the tools' state: one database pool
    // for the container.
    let state = server.state();
    // No session ends for being idle, and none for being slow to
    // begin. rmcp's defaults end a session after five minutes in
    // which neither side sent anything, and one that is not
    // initialized in time; those are for a server behind a network
    // proxy, whose connections die unsaid. The only caller here is
    // the proxy beside this program, on the loopback, and a session
    // of its ends when it ends it or the container does.
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = None;
    sessions.session_config.init_timeout = None;
    let mcp = StreamableHttpService::new(move || Ok(server.clone()), Arc::new(sessions), StreamableHttpServerConfig::default());
    let app = axum::Router::new()
        .route("/register", axum::routing::post(register::register))
        .route(api::CREDENTIALS, axum::routing::post(api::credentials))
        .route(api::REPORTS, axum::routing::post(api::reports))
        .with_state(state)
        .nest_service("/mcp", mcp);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", diverge_sdk::container_proxy::inside::port())).await.expect("the port could not be bound");
    axum::serve(listener, app).await.expect("the server stopped unexpectedly");
}

#[cfg(test)]
mod tests {
    use diverge_sdk::shared::containers::info::Document;

    use super::*;

    /// The image's `.diverge/DIVERGE.md` is one Diverge accepts, and
    /// its `schema` is what `--schema` prints.
    #[test]
    fn the_document_agrees_with_the_program() {
        let document = Document::parse(include_str!("../.diverge/DIVERGE.md"), false).expect("the document is valid");
        let document = serde_json::to_value(&document).expect("the document is JSON");
        assert_eq!(document["type"], "tool");
        assert_eq!(document["name"], "codex-unofficial-keyring");
        assert_eq!(document["schema"], serde_json::to_value(schemars::schema_for!(Arguments)).expect("the schema is JSON"));
    }
}
