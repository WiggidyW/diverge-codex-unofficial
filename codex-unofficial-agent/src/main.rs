//! The `codex` agent, as a container.
//!
//! The program an agent container runs for a Codex (OpenAI Codex CLI)
//! agent: an HTTP server on the container's loopback, at the port the
//! SDK's [`diverge_sdk::container_proxy::inside::port()`] names, that
//! the proxy beside it forwards the provider's asks to. `POST /run`
//! runs a loop, one at a time, the lock held until the run is settled,
//! so a run after the first resumes the same thread and a run beside it
//! is refused, and streams its chunks back as server-sent events;
//! `POST /enqueue` hands the running loop a message, answered at once;
//! `--schema`, the program's one argument, prints the JSON Schema of
//! the agent value this image accepts (see [`main`]); `POST /register`
//! is that value, told once for the container's life before any run.
//! The run itself is [`run`]: Codex's app-server, signed in
//! with a credential the keyring hands it, on the conversation's
//! thread, whose rollouts are the continuation in the agent's
//! compartment of the scope `instance`, reached through the proxy's
//! loopback pgwire.
//!
//! # Nothing of the proxy's before a request
//!
//! The proxy is not part of this image: the host injects it at
//! runtime, and it may not be up at all until a request comes. So the
//! server binds and waits, and the first thing to touch the proxy is
//! `POST /register` or `POST /run` itself. Making the [`Client`] is no
//! I/O.
//!
//! # What is an error, and what is not
//!
//! Anything that fails before the run has said a single thing is a real
//! error: a non-`2xx`, with a JSON reason, and no stream. A failure on
//! the stream is held: a later chunk proves the run outlived it, and it
//! is said as a non-fatal `notification`; the one the stream ends on is
//! the run's death, said as the fatal last chunk. The stream never
//! carries an error of its own: it is chunks, and only chunks.

mod agent;
mod appserver;
mod claim;
mod config;
mod content;
mod continuation;
mod credentials;
mod keyring;
mod registration;
mod run;

use std::convert::Infallible;
use std::io::Write as _;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use diverge_sdk::container_proxy::inside::Client;
use diverge_sdk::container_proxy::inside::agent::enqueue;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use futures_util::{Stream, StreamExt as _};
use serde_json::Value;
use sqlx::PgPool;

use crate::agent::Agent;
use crate::claim::Claim;
use crate::run::notification;

/// A refusal: the status, and a JSON reason.
type Refusal = (StatusCode, Json<Value>);

/// The program: the server, or — on `--schema` — the schema.
///
/// The program takes one argument, `--schema`, and no other: exactly
/// that prints the JSON Schema of [`Agent`] on stdout and exits 0
/// ([`schema`]); no argument is the server, for the container's
/// life; anything else — another argument, or more than one — is a
/// usage line on stderr and exit 2. The image's ENTRYPOINT never
/// passes the argument. It exists so the image's `/.diverge/DIVERGE.md`,
/// whose frontmatter's `schema` is this schema and which the proxy reads for
/// what the `arguments` may be, is generated from the type the run
/// reads — `cargo run -- --schema`, by the assembler — and never
/// written by hand, so the file and the type cannot disagree.
fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => {}
        (Some(argument), None) if argument == "--schema" => return schema(),
        _ => {
            usage();
            std::process::exit(2);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the runtime could not be built");
    runtime.block_on(serve());
}

/// `--schema`: the JSON Schema of [`Agent`], pretty-printed on stdout
/// with a trailing newline.
///
/// This is the one thing the program ever writes to stdout, and
/// deliberately: stdout IS the answer, read whole by the assembler
/// that writes `/.diverge/DIVERGE.md`. Either failure is said on stderr and
/// the exit is 1 — never a partial or empty schema passed off as
/// the answer: serialising, which cannot fail (a [`schemars::Schema`]
/// is a JSON value already), and the write, which can, when the
/// reader closes the pipe early.
fn schema() {
    let text = match serde_json::to_string_pretty(&schemars::schema_for!(Agent)) {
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

/// The usage line, on stderr, for arguments that are not the one.
fn usage() {
    let _ = writeln!(std::io::stderr(), "usage: codex-unofficial-agent [--schema]");
}

/// The server, for the container's life.
///
/// Bound on the loopback: the proxy is the only thing that dials it,
/// and the proxy is beside it.
async fn serve() {
    let app = axum::Router::new()
        .route("/register", axum::routing::post(register))
        .route("/run", axum::routing::post(run))
        .route("/enqueue", axum::routing::post(enqueue))
        // No limit here: the civilization's own, 64 MiB for each message, is
        // the only one, and the proxy joins those that wait into one request.
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(Arc::new(Client::new()));

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", diverge_sdk::container_proxy::inside::port()))
        .await
        .expect("the port could not be bound");
    axum::serve(listener, app)
        .await
        .expect("the server stopped unexpectedly");
}

/// `POST /run`: the run.
///
/// Refused, in order, for what is knowable before the stream: a
/// structured decision (`400`); a run before the agent is registered
/// (`409`); a run beside one streaming (`409`: the [`Claim`], released
/// on every refusal below and otherwise by the run's settlement; a
/// request that lands while a settlement is still running waits for it
/// and is never refused); no message, or content this agent cannot
/// take (`400`); a compartment that will not answer, or a continuation
/// that will not restore (`500`); a config that will not write
/// (`500`); a keyring that will not answer, or holds nothing to try
/// (`500`); an app-server that will not start, sign in, or take up the
/// conversation (`500`); audio for a model that does not hear it, or a
/// message Codex refuses (`400`); and the run's FIRST item, pulled
/// before the response is decided. The run opens right behind the
/// claim, so a message enqueued from then on is held for it; every
/// refusal closes it again.
///
/// Then the stream, relayed by the rule FATALITY IS FINALITY: an error
/// is held, a later chunk flushes it as a non-fatal notification, and
/// the last one held when the stream ends is the fatal last chunk.
/// When the stream ends cleanly, or fatally after the model had spoken
/// (on any thread), the conversation's files are harvested into the
/// agent's compartment of the scope `instance`; a harvest that cannot happen is a fatal
/// notification. Then the run is settled: the keyring's reports waited
/// for, last, and the run lock released. A caller that leaves mid-stream
/// leaves the run to settle itself.
async fn run(
    State(client): State<Arc<Client>>,
    Json(request): Json<diverge_sdk::container_proxy::inside::agent::run::request::Request>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Refusal> {
    // The run is a chat run, or it is refused: this agent's image
    // declares no structured decisions, so a decision is never taken;
    // and it never asks for a run of its own, so none is taken.
    // Refused before anything is claimed, so nothing is to undo.
    let messages = match request {
        diverge_sdk::container_proxy::inside::agent::run::request::Request::Chat { messages } => messages,
        diverge_sdk::container_proxy::inside::agent::run::request::Request::StructuredDecisions(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "kind": "content",
                    "error": "structured decisions are not supported by this agent",
                })),
            ));
        }
        diverge_sdk::container_proxy::inside::agent::run::request::Request::Autonomous => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "kind": "autonomous",
                    "error": "this agent never asks for a run of its own",
                })),
            ));
        }
    };
    let Some(agent) = registration::registered() else {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "kind": "unregistered",
                "error": "no agent has been registered",
            })),
        ));
    };
    let Ok(claim) = Claim::take().await else {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "kind": "busy",
                "error": "a run is in progress",
            })),
        ));
    };
    // The run, open from here to its settlement, whatever becomes of
    // this request.
    let settlement = run::Settlement::open(claim).await;
    if messages.is_empty() {
        return Err(refuse(settlement, StatusCode::BAD_REQUEST, serde_json::json!({ "kind": "content", "error": "a run needs a message" })).await);
    }
    let (input, audio) = match batch(&messages) {
        Ok(batch) => batch,
        Err(error) => return Err(refuse(settlement, StatusCode::BAD_REQUEST, error).await),
    };
    // One after another, deliberately: the order is which refusal wins,
    // and each step needs the one before it to have answered.
    let pool = match sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&client.postgres_url(diverge_sdk::container_proxy::inside::Scope::Instance))
        .await
    {
        Ok(pool) => pool,
        Err(error) => {
            return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "kind": "continuation", "error": error.to_string() })).await);
        }
    };
    let thread = match continuation::load(&pool).await {
        Ok(thread) => thread,
        Err(error) => return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, error.message()).await),
    };
    if let Err(error) = config::write(&agent).await {
        return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "kind": "config", "error": error.to_string() })).await);
    }
    // The credentials, in the order this run tries them: the keyring's
    // to say, asked now, and again at the start of every run.
    let order = match keyring::credentials(&agent.keyring, &agent.model).await {
        Ok(order) => order,
        Err(error) => {
            return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "kind": "keyring", "error": error })).await);
        }
    };
    if order.is_empty() {
        return Err(refuse(
            settlement,
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({
                "kind": "credentials",
                "error": "the keyring holds no credential to try for this model: no access token with usage left, and no API key",
            }),
        )
        .await);
    }
    let stream = match run::start(agent, thread, messages, input, audio, settlement.reports(), order).await {
        Ok(stream) => stream,
        Err(run::Refused::Launch(error)) => {
            return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "kind": "spawn", "error": error })).await);
        }
        Err(run::Refused::Deaf) => {
            return Err(refuse(settlement, StatusCode::BAD_REQUEST, deaf()).await);
        }
        Err(run::Refused::Message(error)) => {
            return Err(refuse(settlement, StatusCode::BAD_REQUEST, serde_json::json!({ "kind": "content", "error": format!("codex refused the message: {error}") })).await);
        }
    };
    let mut stream = Box::pin(stream);
    // The first item decides. Pulled here, before the status is chosen:
    // an error is the request's own failure; nothing at all is a run
    // that never spoke; a chunk is the stream's first event.
    let first = match stream.next().await {
        None => {
            return Err(refuse(
                settlement,
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({
                    "kind": "empty_run",
                    "error": "the run ended without producing anything",
                }),
            )
            .await);
        }
        Some(Err(error)) => {
            return Err(refuse(settlement, StatusCode::INTERNAL_SERVER_ERROR, error.message()).await);
        }
        Some(Ok(chunk)) => chunk,
    };
    Ok(Sse::new(async_stream::stream! {
        let mut stream = stream;
        // Whether the model spoke: the harvest's criterion.
        let mut progressed = assistant_chunk(&first);
        // Fatality is finality: an error is HELD, not sent. A later
        // chunk proves the run outlived it and flushes it non-fatal, in
        // arrival order; at the stream's end, only the LAST held error
        // is the death itself.
        let mut held: Vec<Value> = Vec::new();
        yield Ok(event(&first));
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => {
                    for message in held.drain(..) {
                        yield Ok(event(&notification(message, false)));
                    }
                    progressed |= assistant_chunk(&chunk);
                    yield Ok(event(&chunk));
                }
                Err(error) => held.push(error.message()),
            }
        }
        match held.pop() {
            None => {
                if let Err(chunk) = harvest(&pool).await {
                    yield Ok(event(&chunk));
                }
            }
            Some(last) => {
                for message in held.drain(..) {
                    yield Ok(event(&notification(message, false)));
                }
                yield Ok(event(&notification(last, true)));
                if progressed && let Err(chunk) = harvest(&pool).await {
                    yield Ok(event(&chunk));
                }
            }
        }
        // Last of all: the reports waited for, and the run lock
        // released.
        settlement.settle().await;
    }))
}

/// `POST /register`: the `arguments`, the agent, once, for the
/// container's life.
///
/// A value this image will not take is `400` (`{"kind":"agent"}`); an
/// agent already registered is `409`, whatever the second carries: the
/// agent never changes. `204` is the agent held.
async fn register(
    Json(request): Json<diverge_sdk::container_proxy::inside::register::request::Request>,
) -> Result<StatusCode, Refusal> {
    let agent = serde_json::from_value::<Agent>(request.arguments).map_err(|error| error.to_string());
    let agent = match agent.and_then(|agent| agent.refused().map_or(Ok(agent), Err)) {
        Ok(agent) => agent,
        Err(error) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "kind": "agent",
                    "error": error,
                })),
            ));
        }
    };
    match registration::register(agent) {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(_) => Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "kind": "registered",
                "error": "the agent is registered, and it never changes",
            })),
        )),
    }
}

/// `POST /enqueue`: the proxy's batch, into the running conversation,
/// answered at once.
///
/// No message, or content the program will not take, is `400`, checked
/// before anything is taken; so is audio for a model that does not hear
/// it, and a batch Codex refuses. Otherwise the batch is the run's, ONE
/// message, every message's blocks in order: steered into the running
/// turn, beginning one, or held for the next app-server. Each message's
/// user parts are said under its own key when the batch enters the
/// conversation, and the `204` is its delivery. A run that has ended,
/// or no run at all, is `409` `{"kind":"closed"}`, nothing taken: the
/// proxy keeps the batch and starts the next run on it.
async fn enqueue(Json(request): Json<enqueue::request::Request>) -> Result<StatusCode, Refusal> {
    let messages = match request {
        enqueue::request::Request::Chat { messages } => messages,
        enqueue::request::Request::StructuredDecisions(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "kind": "content",
                    "error": "this agent takes no structured decisions",
                })),
            ));
        }
    };
    if messages.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "kind": "content",
                "error": "an enqueue needs a message",
            })),
        ));
    }
    let (input, audio) = batch(&messages).map_err(|error| (StatusCode::BAD_REQUEST, Json(error)))?;
    match run::enqueue::enqueue(messages, input, audio).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(run::enqueue::Refused::Closed) => Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "kind": "closed",
                "error": "the run has closed",
            })),
        )),
        Err(run::enqueue::Refused::Deaf) => Err((StatusCode::BAD_REQUEST, Json(deaf()))),
        Err(run::enqueue::Refused::Codex(error)) => Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "kind": "content",
                "error": format!("codex refused the message: {error}"),
            })),
        )),
    }
}

/// Messages as one message to Codex: every message checked, every
/// block an item of the input, in order, and whether any has audio.
/// The text of the whole is held to Codex's limit.
fn batch(messages: &[diverge_sdk::container_proxy::inside::agent::run::request::Message]) -> Result<(Vec<Value>, bool), Value> {
    let mut input = Vec::new();
    let mut audio = false;
    for message in messages {
        content::check(&message.content)?;
        input.extend(content::input(&message.content));
        audio |= content::audio(&message.content);
    }
    content::length(&input)?;
    Ok((input, audio))
}

/// The refusal of audio for a model that does not hear it.
fn deaf() -> Value {
    serde_json::json!({
        "kind": "content",
        "error": "the agent's model does not take audio in, by Codex's catalog",
    })
}

/// A refusal before the run's stream exists: the run settled, then the
/// status and the reason.
async fn refuse(settlement: run::Settlement, status: StatusCode, message: Value) -> Refusal {
    settlement.settle().await;
    (status, Json(message))
}

/// Save the conversation: the thread's files, as the run left them,
/// into the agent's compartment of the scope `instance`. A harvest that cannot happen is the fatal
/// notification the stream ends on.
async fn harvest(pool: &PgPool) -> Result<(), AgenticLoopChunk> {
    continuation::harvest(pool).await.map_err(|error| notification(error.message(), true))
}

/// Whether a chunk is the model speaking: the harvest's criterion. Any
/// of the six assistant kinds, on ANY thread: a sub-agent speaking is
/// progress the thread's files hold.
fn assistant_chunk(chunk: &AgenticLoopChunk) -> bool {
    matches!(
        chunk,
        AgenticLoopChunk::AssistantReasoning(_)
            | AgenticLoopChunk::AssistantTextContent(_)
            | AgenticLoopChunk::AssistantImageContent(_)
            | AgenticLoopChunk::AssistantAudioContent(_)
            | AgenticLoopChunk::AssistantToolCall(_)
            | AgenticLoopChunk::AssistantRefusal(_)
    )
}

/// One chunk, as the event that carries it: its JSON as the data.
///
/// Plain data never fails to serialize, so a chunk that does names a
/// bug rather than a circumstance; it goes out as a fatal notification
/// saying so, since the stream has no other way to speak.
fn event(chunk: &AgenticLoopChunk) -> Event {
    match serde_json::to_string(chunk) {
        Ok(data) => Event::default().data(data),
        Err(error) => {
            let fatal = notification(
                serde_json::json!({
                    "kind": "chunk",
                    "error": format!("a chunk would not serialize: {error}"),
                }),
                true,
            );
            Event::default().data(serde_json::to_string(&fatal).unwrap_or_default())
        }
    }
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
        assert_eq!(document["type"], "agent");
        assert_eq!(document["name"], "codex-unofficial-agent");
        assert_eq!(document["schema"], serde_json::to_value(schemars::schema_for!(Agent)).expect("the schema is JSON"));
    }
}
