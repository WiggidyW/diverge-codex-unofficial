//! Starting a run, and the chunk stream it becomes.

use std::collections::HashSet;

use diverge_sdk::container_proxy::inside::agent::run::request::Message;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{AgenticLoopChunk, user_parts};
use futures_util::Stream;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::agent::Agent;
use crate::appserver::protocol::{Item, Notification, TURN_START, TurnError, TurnStartParams, TurnStartResponse, TurnStatus};
use crate::appserver::server::{Connection, Event};
use crate::claim::Claim;
use crate::continuation;
use crate::credentials::usage::{Usage, fullest};
use crate::credentials::{Credential, Kind};
use crate::keyring;

use super::convert::Convert;
use super::error::{Error, Report};
use super::hearing;
use super::judge::{Failure, judge};
use super::launch::{self, Launched, Thread};
use super::ledger;
use super::notification;
use super::write;
use super::writer::{Open, WRITER, Writer};

/// Why a run could not start: said as the request's own failure, with
/// no stream.
pub enum Refused {
    /// The first app-server could not be started, signed in, or given
    /// the conversation: why.
    Launch(String),
    /// The run's messages have audio, and the model does not hear it.
    Deaf,
    /// Codex refused the run's own message: its words.
    Message(String),
}

/// Start the run: launch Codex's app-server on the first credential of
/// `credentials`, on the conversation's thread `thread`, or on a new
/// one where there is none; hand it the run's message, `input`, made of
/// `messages`; and return the RUN AS A STREAM, which whoever consumes
/// it drives. `audio` is whether the messages have audio.
///
/// One run at a time: the caller holds the [`Claim`], and has set the
/// writer between app-servers, so an enqueue arriving from the claim
/// on is held for the run. The run's settlement releases both: see
/// [`Teardown`].
///
/// Everything before the stream is the request's: a failure here is
/// [`Refused`], and the run is closed again.
pub async fn start(
    agent: Agent,
    thread: Option<String>,
    messages: Vec<Message>,
    input: Vec<Value>,
    audio: bool,
    claim: Claim,
    credentials: Vec<Credential>,
) -> Result<impl Stream<Item = Result<AgenticLoopChunk, Error>> + Send, Refused> {
    let mut credentials = credentials.into_iter();
    let Some(credential) = credentials.next() else {
        close().await;
        return Err(Refused::Launch("the run has no credential to try".to_owned()));
    };
    ledger::open(Uuid::new_v4().to_string(), input).await;
    // No app-server is up: whatever SQLite directory is left is an
    // abandoned run's.
    let _ = tokio::fs::remove_dir_all(launch::SQLITE_ROOT).await;
    let resumed = thread.is_some();
    let launched = match launch::launch(&agent, &credential, &thread.map_or(Thread::Start, Thread::Resume)).await {
        Ok(launched) => launched,
        Err(error) => {
            close().await;
            return Err(Refused::Launch(error));
        }
    };
    continuation::remember(launched.thread_id.clone()).await;
    if audio && hearing::hears().await != Some(true) {
        launched.process.stop(&launched.connection).await;
        close().await;
        return Err(Refused::Deaf);
    }
    // The run's message, and whatever was enqueued since the claim,
    // written; then the run is open.
    let refusals = {
        let mut writer = WRITER.lock().await;
        let mut open = Open { connection: launched.connection.clone(), thread_id: launched.thread_id.clone(), turn: None };
        let refusals = write::held(&mut open).await;
        if open.turn.is_none() {
            drop(writer);
            launched.process.stop(&launched.connection).await;
            close().await;
            return Err(match refusals.into_iter().next() {
                Some(refusal) => Refused::Message(refusal),
                None => Refused::Launch("codex exited before it took the run's message".to_owned()),
            });
        }
        *writer = Writer::Open(open);
        refusals
    };
    let run = Run { agent, credential, credentials, resumed, reports: Vec::new(), progressed: false };
    Ok(read(launched, claim, messages, refusals, run))
}

/// What a run carries from one app-server to the next.
struct Run {
    /// The agent.
    agent: Agent,
    /// The credential the app-server in hand was given.
    credential: Credential,
    /// The credentials not yet tried, in order.
    credentials: std::vec::IntoIter<Credential>,
    /// Whether the run began on a thread there was, rather than a new
    /// one.
    resumed: bool,
    /// The reports started, each a task: see [`reported`].
    reports: Vec<tokio::task::JoinHandle<()>>,
    /// Whether the model has spoken in this run: what a failure is
    /// told to the keyring as, partial or up front.
    progressed: bool,
}

/// What one app-server's turn has said of failing, before it ends.
#[derive(Default)]
struct Evidence {
    /// What Codex said while it retried, said after all where the turn
    /// is not a credential's failure.
    retries: Vec<AgenticLoopChunk>,
    /// The failure Codex said it would not retry.
    terminal: Option<TurnError>,
}

/// How one app-server's reading ended.
enum Ending {
    /// The run is over: nothing runs, nothing is held, and every
    /// message is in the conversation.
    Over,
    /// The credential failed: the run goes on with the next.
    Switch,
    /// Codex's output ended of its own accord.
    Exited,
}

/// The run, as a stream: the one reader of Codex's events, driven by
/// whoever polls it.
///
/// # Fatality is finality
///
/// A failure is yielded as an `Err`, wherever it falls, and the consumer
/// decides how bad it was by what follows: one that anything follows
/// was news, and the one the stream ends on is the run's death.
///
/// # The end, graceful or not
///
/// The run ends when the conversation's thread has no turn running, no
/// sub-agent's thread has one, nothing is held, and every message is in
/// the conversation: see [`completed`]. Then the writer is closed, the
/// app-server stopped and waited for, and the reports waited for. A
/// stream DROPPED instead gets the same settlement: the runtime kills
/// the app-server, and the [`Teardown`] guard, built outside the
/// generator, settles the locks.
fn read(
    launched: Launched,
    claim: Claim,
    messages: Vec<Message>,
    refusals: Vec<String>,
    run: Run,
) -> impl Stream<Item = Result<AgenticLoopChunk, Error>> + Send {
    // Outside the generator, deliberately: a stream dropped before its
    // first poll never runs a line of the body, but its captured locals
    // still drop.
    let teardown = Teardown { claim: Some(claim) };
    async_stream::stream! {
        let _teardown = teardown;
        let mut run = run;
        let Launched { mut connection, mut events, process, mut thread_id } = launched;
        let mut process = Some(process);
        // The messages the run started on, as the stream's first
        // chunks: their parts, each under its key.
        for message in messages {
            for chunk in user_parts(&message.key, message.content) {
                yield Ok(chunk);
            }
        }
        for refusal in refusals {
            yield Err(Error::Refused(refusal));
        }
        let mut convert = Convert::new(thread_id.clone());
        'run: loop {
            // The usage this app-server last reported.
            let mut usage: Option<Usage> = None;
            let mut evidence = Evidence::default();
            // The sub-agents' threads with a turn running.
            let mut busy: HashSet<String> = HashSet::new();
            let mut ending = Ending::Exited;
            while let Some(event) = events.next().await {
                let said = match event {
                    Event::Notification(said) => said,
                    Event::Request(method) => {
                        yield Ok(notification(json!({ "kind": "request", "error": format!("codex asked the client `{method}`, which it answers for no one: refused") }), false));
                        continue;
                    }
                    Event::Protocol(why) => {
                        yield Err(Error::Protocol(why));
                        continue;
                    }
                };
                match said {
                    Notification::TurnStarted(started) => {
                        if started.thread_id == thread_id {
                            running(started.turn.id).await;
                        } else {
                            busy.insert(started.thread_id);
                        }
                    }
                    Notification::ItemStarted(started) => {
                        for chunk in convert.started(&started.thread_id, started.item) {
                            run.progressed |= assistant(&chunk);
                            yield Ok(chunk);
                        }
                    }
                    Notification::ItemCompleted(completed) => {
                        // The echo: the message is in the conversation,
                        // and its user parts are said here, once.
                        if completed.thread_id == thread_id
                            && let Item::UserMessage { client_id: Some(uuid), .. } = &completed.item
                        {
                            for message in ledger::echoed(uuid).await {
                                for chunk in user_parts(&message.key, message.content) {
                                    yield Ok(chunk);
                                }
                            }
                        }
                        for chunk in convert.completed(&completed.thread_id, completed.item) {
                            run.progressed |= assistant(&chunk);
                            yield Ok(chunk);
                        }
                    }
                    Notification::Error(error) => {
                        if error.thread_id == thread_id {
                            if error.will_retry {
                                evidence.retries.push(notification(json!({ "kind": "retry", "error": error.error.message }), false));
                            } else {
                                evidence.terminal = Some(error.error);
                            }
                        } else if !error.will_retry {
                            yield Ok(notification(json!({ "kind": "sub_agent", "error": error.error.message }), false));
                        }
                    }
                    Notification::RateLimits(limits) => {
                        if let Some(reported) = fullest(&limits.rate_limits) {
                            usage = Some(reported);
                        }
                    }
                    Notification::TurnCompleted(ended) if ended.thread_id == thread_id => {
                        let turn = ended.turn;
                        let failed = turn.status != TurnStatus::Completed;
                        let error = turn.error.or(evidence.terminal.take());
                        let failure = if failed { judge(error.as_ref()) } else { Failure::Other };
                        if failure != Failure::Other {
                            // Nothing of the failed turn's retries is
                            // said. The credential is done with, and
                            // the keyring is told, on a task of its
                            // own: see [`reported`].
                            evidence.retries.clear();
                            let limited = failure == Failure::Usage;
                            run.reports.push(tokio::spawn(keyring::report(keyring::Report {
                                kind: run.credential.kind,
                                id: run.credential.id,
                                model: run.agent.model.clone(),
                                status: if limited { keyring::Status::UsageLimited } else { keyring::Status::AuthorizationFailure },
                                partial: Some(run.progressed),
                                // An API key has no usage to report.
                                usage: match (run.credential.kind, limited) {
                                    (Kind::CodexApiKey, _) => None,
                                    (_, true) => Some(refused(usage)),
                                    (_, false) => usage,
                                },
                            })));
                            yield Err(Error::Credential(Report {
                                credential: run.credential.name(),
                                failure,
                                model: run.agent.model.clone(),
                                until: if limited { usage.and_then(|usage| usage.resets_at) } else { None },
                                error: error.map(|error| error.message).unwrap_or_default(),
                            }));
                            ending = Ending::Switch;
                            break;
                        }
                        for retry in evidence.retries.drain(..) {
                            yield Ok(retry);
                        }
                        if failed {
                            yield Err(Error::Turn(error));
                        }
                        let (refusals, over) = completed(&turn.id, busy.is_empty()).await;
                        for refusal in refusals {
                            yield Err(Error::Refused(refusal));
                        }
                        if over {
                            ending = Ending::Over;
                            break;
                        }
                    }
                    Notification::TurnCompleted(ended) => {
                        busy.remove(&ended.thread_id);
                        if ended.turn.status != TurnStatus::Completed {
                            let error = ended.turn.error.map(|error| error.message);
                            yield Ok(notification(json!({ "kind": "sub_agent", "error": error.unwrap_or_else(|| "a sub-agent's turn failed".to_owned()) }), false));
                        }
                        if finished(busy.is_empty()).await {
                            ending = Ending::Over;
                            break;
                        }
                    }
                    Notification::McpServerStatus(status) => {
                        if status.status == "failed" {
                            yield Ok(notification(json!({ "kind": "mcp", "server": status.name, "error": status.error }), false));
                        }
                    }
                    Notification::Warning(warning) => {
                        yield Ok(notification(json!({ "kind": "warning", "error": warning.message }), false));
                    }
                    Notification::ConfigWarning(warning) | Notification::DeprecationNotice(warning) => {
                        yield Ok(notification(json!({ "kind": "warning", "warning": warning }), false));
                    }
                    Notification::ModelRerouted(rerouted) => {
                        yield Ok(notification(json!({ "kind": "model_rerouted", "rerouted": rerouted }), false));
                    }
                }
            }
            match ending {
                Ending::Over => {
                    if let Some(process) = process.take() {
                        process.stop(&connection).await;
                    }
                    // A run that ended well tells the keyring so, with
                    // the usage it saw, for the next run to be ordered
                    // by.
                    run.reports.push(tokio::spawn(keyring::report(keyring::Report {
                        kind: run.credential.kind,
                        id: run.credential.id,
                        model: run.agent.model.clone(),
                        status: keyring::Status::Success,
                        partial: None,
                        usage: if run.credential.kind == Kind::CodexApiKey { None } else { usage },
                    })));
                    break 'run;
                }
                Ending::Exited => {
                    for retry in evidence.retries.drain(..) {
                        yield Ok(retry);
                    }
                    let tail = match &process {
                        Some(process) => process.tail().await,
                        None => String::new(),
                    };
                    yield Err(Error::Exited(tail));
                    break 'run;
                }
                Ending::Switch => {}
            }
            // The switch: between app-servers the writer holds what is
            // enqueued, so nothing is refused or lost.
            *WRITER.lock().await = Writer::Between;
            if let Some(process) = process.take() {
                process.stop(&connection).await;
            }
            // With none left the run ends here, and what it said last
            // is the credential's failure: its death.
            let Some(next) = run.credentials.next() else {
                break 'run;
            };
            run.credential = next;
            let launched = match carry(&run, &thread_id).await {
                Ok(launched) => launched,
                Err(error) => {
                    yield Err(Error::Launch(error));
                    break 'run;
                }
            };
            connection = launched.connection;
            events = launched.events;
            process = Some(launched.process);
            if launched.thread_id != thread_id {
                thread_id = launched.thread_id;
                convert.thread(thread_id.clone());
                continuation::remember(thread_id.clone()).await;
            }
            match reopen(&connection, &thread_id).await {
                Ok(refusals) => {
                    for refusal in refusals {
                        yield Err(Error::Refused(refusal));
                    }
                }
                Err(error) => {
                    yield Err(Error::Launch(error));
                    break 'run;
                }
            }
        }
        close().await;
        // Stopped, where nothing above stopped it.
        if let Some(process) = process.take() {
            process.stop(&connection).await;
        }
        // Last of all: see [`reported`].
        reported(std::mem::take(&mut run.reports)).await;
    }
}

/// Carry the run to an app-server signed in with its next credential.
/// The rules:
///
/// 1. **The conversation's thread is resumed** wherever it holds
///    anything: the run began on it, or a message of the run is in it.
///    Every message not in it is held, to be written to the next
///    app-server.
/// 2. **A thread the run began, which holds nothing, is left**, and a
///    new one started: the run's message never reached it.
async fn carry(run: &Run, thread_id: &str) -> Result<Launched, String> {
    ledger::restart().await;
    let thread = if run.resumed || ledger::any_echoed().await { Thread::Resume(thread_id.to_owned()) } else { Thread::Start };
    launch::launch(&run.agent, &run.credential, &thread).await
}

/// Open the run on a new app-server, under the writer lock: every held
/// message written, or, with none held, an empty turn, which has the
/// model answer what the conversation holds. A message that was in
/// flight when the last credential failed is in the conversation, and
/// is not sent again. What is returned is Codex's refusals of messages.
async fn reopen(connection: &Connection, thread_id: &str) -> Result<Vec<String>, String> {
    let mut writer = WRITER.lock().await;
    let mut open = Open { connection: connection.clone(), thread_id: thread_id.to_owned(), turn: None };
    let refusals = write::held(&mut open).await;
    if open.turn.is_none() {
        let response: TurnStartResponse = connection
            .request(TURN_START, TurnStartParams { thread_id, input: &[], client_user_message_id: None })
            .await
            .map_err(|error| format!("codex did not take up the conversation: {error}"))?;
        open.turn = Some(response.turn.id);
    }
    *writer = Writer::Open(open);
    Ok(refusals)
}

/// The conversation's thread began the turn `turn`.
async fn running(turn: String) {
    if let Writer::Open(open) = &mut *WRITER.lock().await {
        open.turn = Some(turn);
    }
}

/// The conversation's thread ended the turn `turn`: what is held is
/// written, and whether the run is over is decided, under one writer
/// hold. `children_idle` is whether no sub-agent's thread has a turn
/// running. What is returned is Codex's refusals of messages, and
/// whether the run is over. The rules:
///
/// 1. **A message held while the turn ran is written now**, and begins
///    the next turn.
/// 2. **The run is over when no turn runs on any thread, nothing is
///    held, and every message is in the conversation.** A message
///    written and not yet echoed is on its way in; a turn Codex began
///    by itself, as it does when a sub-agent reports, is a turn
///    running.
/// 3. **The writer is closed under that same hold**, so no enqueue is
///    ever taken into a run that has ended.
async fn completed(turn: &str, children_idle: bool) -> (Vec<String>, bool) {
    let mut writer = WRITER.lock().await;
    let Writer::Open(open) = &mut *writer else {
        return (Vec::new(), false);
    };
    if open.turn.as_deref() == Some(turn) {
        open.turn = None;
    }
    // Rule 1.
    let refusals = if open.turn.is_none() { write::held(open).await } else { Vec::new() };
    // Rule 2.
    if open.turn.is_none() && children_idle && ledger::settled().await {
        // Rule 3.
        *writer = Writer::Closed;
        return (refusals, true);
    }
    (refusals, false)
}

/// A sub-agent's thread ended its turn: whether the run is over, by
/// [`completed`]'s rule 2, and closed, by its rule 3.
async fn finished(children_idle: bool) -> bool {
    let mut writer = WRITER.lock().await;
    let Writer::Open(open) = &*writer else {
        return false;
    };
    if open.turn.is_none() && children_idle && ledger::settled().await {
        *writer = Writer::Closed;
        return true;
    }
    false
}

/// Wait for every report the run started. The rules:
///
/// 1. **A report is started the moment a credential's turn is judged,
///    and not waited for there.** The run goes on to its next
///    credential at once.
/// 2. **They are all waited for here, once, when everything else of
///    the run is done**, however the run ended.
/// 3. **Whether a report got through is not asked.** Each is tried
///    once; one that failed is lost, and the run ends as it would have.
async fn reported(reports: Vec<tokio::task::JoinHandle<()>>) {
    for report in reports {
        let _ = report.await;
    }
}

/// The usage a token out of usage reports: what the run saw of it, or,
/// where it saw no fraction, the token as full, since it is refusing.
fn refused(usage: Option<Usage>) -> Usage {
    Usage { used: usage.map_or(1.0, |usage| usage.used), resets_at: usage.and_then(|usage| usage.resets_at) }
}

/// Whether a chunk is the model speaking.
fn assistant(chunk: &AgenticLoopChunk) -> bool {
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

/// The settlement: the run closed, its locks cleared one at a time.
/// Idempotent: the graceful end runs it inline and [`Teardown`] runs it
/// again.
///
/// The writer first: from then on every enqueue is refused as closed,
/// so nothing is entered behind the ledger's clearing. Whoever waits to
/// know whether the model hears audio looks again, and finds the run
/// closed.
pub async fn close() {
    *WRITER.lock().await = Writer::Closed;
    ledger::clear().await;
    hearing::closed();
}

/// Settles the run when the stream drops, however it drops, and THEN
/// releases the run lock.
///
/// [`Drop`] cannot await, so the closing rides a spawned task; the
/// graceful path makes it a no-op. Constructed before the generator and
/// captured into it, so even a stream dropped unpolled still settles.
/// The [`Claim`] rides with it and drops on that task's next line after
/// the settlement, so the next run can only open once this one's locks
/// are cleared; a request that lands meanwhile waits for the settlement
/// rather than being refused, because the claim is marked settling
/// before the task is spawned.
struct Teardown {
    claim: Option<Claim>,
}

impl Drop for Teardown {
    fn drop(&mut self) {
        let claim = self.claim.take();
        if let Some(claim) = &claim {
            claim.settling();
        }
        tokio::spawn(async move {
            close().await;
            drop(claim);
        });
    }
}
