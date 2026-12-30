//! Starting a run, and the chunk stream it becomes.

use std::collections::HashSet;
use std::sync::Arc;

use diverge_sdk::container_proxy::inside::agent::run::request::Message;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::{AgenticLoopChunk, user_parts};
use futures_util::Stream;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::agent::Agent;
use crate::appserver::protocol::{Item, Notification, TURN_START, TurnError, TurnStartParams, TurnStartResponse, TurnStatus};
use crate::appserver::server::{Connection, Event};
use crate::claim::Claim;
use crate::continuation;
use crate::credentials::usage::{Limits, Usage};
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
use super::writer::{self, Open, WRITER, Writer};

/// The keyring reports a run has started, each a task, waited for when
/// the run is settled: see [`Settlement::settle`].
pub type Reports = Arc<Mutex<Vec<JoinHandle<()>>>>;

/// A run, held from its claim to its settlement. Whoever holds it holds
/// the run lock. The rules:
///
/// 1. **It opens the run at the claim**: the ledger emptied, and the
///    writer set between app-servers, so an enqueue waits for the run's
///    first app-server rather than being refused.
/// 2. **It is settled once everything of the run is done**, the
///    conversation's harvest among it: the run closed, every report the
///    run started waited for, last, and only then the lock released.
///    So no run begins while the last one's harvest or reports are
///    still under way.
/// 3. **Dropped instead, as when the caller leaves**, it settles all
///    the same, on a task, since [`Drop`] cannot await: the claim is
///    marked settling first, so a request landing meanwhile waits for
///    the settlement rather than being refused. The reports are not
///    waited for then; each is tried once wherever it is.
pub struct Settlement {
    claim: Option<Claim>,
    reports: Reports,
}

impl Settlement {
    /// Open the run held by `claim`: rule 1.
    pub async fn open(claim: Claim) -> Settlement {
        ledger::clear().await;
        writer::set(&mut *WRITER.lock().await, Writer::Between);
        Settlement { claim: Some(claim), reports: Arc::new(Mutex::new(Vec::new())) }
    }

    /// Where the run puts the reports it starts.
    pub fn reports(&self) -> Reports {
        self.reports.clone()
    }

    /// Settle the run: rule 2.
    pub async fn settle(mut self) {
        close().await;
        let reports = std::mem::take(&mut *self.reports.lock().await);
        for report in reports {
            let _ = report.await;
        }
        drop(self.claim.take());
    }
}

impl Drop for Settlement {
    /// Rule 3.
    fn drop(&mut self) {
        let Some(claim) = self.claim.take() else {
            return;
        };
        claim.settling();
        tokio::spawn(async move {
            close().await;
            drop(claim);
        });
    }
}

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
/// it drives. `audio` is whether the messages have audio. The reports
/// the run starts go in `reports`.
///
/// The caller holds the run's [`Settlement`], and settles it however
/// this ends. Everything before the stream is the request's: a failure
/// here is [`Refused`], and the app-server is stopped.
pub async fn start(
    agent: Agent,
    thread: Option<String>,
    messages: Vec<Message>,
    input: Vec<Value>,
    audio: bool,
    reports: Reports,
    credentials: Vec<Credential>,
) -> Result<impl Stream<Item = Result<AgenticLoopChunk, Error>> + Send, Refused> {
    let mut credentials = credentials.into_iter();
    let Some(credential) = credentials.next() else {
        return Err(Refused::Launch("the run has no credential to try".to_owned()));
    };
    ledger::open(Uuid::new_v4().to_string(), input).await;
    let resumed = thread.is_some();
    let launched = launch::launch(&agent, &credential, &thread.map_or(Thread::Start, Thread::Resume)).await.map_err(Refused::Launch)?;
    if audio && hearing::hears().await != Some(true) {
        launched.process.stop(&launched.connection).await;
        return Err(Refused::Deaf);
    }
    // The run's message written, alone, since no enqueue is taken
    // before the writer opens; then the run is open.
    {
        let mut held = WRITER.lock().await;
        let mut open = Open { connection: launched.connection.clone(), thread_id: launched.thread_id.clone(), turn: None };
        let refusal = write::held(&mut open).await.into_iter().next();
        if open.turn.is_none() {
            drop(held);
            let stderr = launched.process.stop(&launched.connection).await;
            return Err(match refusal {
                Some(refusal) => Refused::Message(refusal),
                None => Refused::Launch(format!("codex exited before it took the run's message: {stderr}")),
            });
        }
        writer::set(&mut held, Writer::Open(open));
    }
    let run = Run { agent, credential, credentials, resumed, reports, progressed: false };
    Ok(read(launched, messages, run))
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
    /// The reports started: see [`Settlement::settle`].
    reports: Reports,
    /// Whether the model has spoken in this run: what a failure is
    /// told to the keyring as, partial or up front.
    progressed: bool,
}

impl Run {
    /// Tell the keyring what became of the credential in hand, on a task
    /// of its own: the run does not wait for it.
    async fn report(&self, status: keyring::Status, partial: Option<bool>, usage: Option<Usage>) {
        let report = keyring::Report {
            kind: self.credential.kind,
            id: self.credential.id,
            model: self.agent.model.clone(),
            status,
            partial,
            // An API key has no usage to report.
            usage: if self.credential.kind == Kind::CodexApiKey { None } else { usage },
        };
        self.reports.lock().await.push(tokio::spawn(keyring::report(self.agent.keyring.clone(), report)));
    }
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
/// was news, and the one the stream ends on is the run's death. What
/// Codex refused of a message enqueued into the run is news, and never
/// a death: it is a non-fatal notification.
///
/// # The end
///
/// The run ends when the conversation's thread has no turn running, no
/// sub-agent's thread has one, nothing is held, and every message is in
/// the conversation: see [`completed`]. Then the writer is closed, the
/// app-server stopped and waited for, and the stream ends. A stream
/// DROPPED instead kills the app-server with it, and the caller's
/// [`Settlement`] settles the run.
fn read(launched: Launched, messages: Vec<Message>, run: Run) -> impl Stream<Item = Result<AgenticLoopChunk, Error>> + Send {
    async_stream::stream! {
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
        let mut convert = Convert::new(thread_id.clone());
        'run: loop {
            // What this app-server has said of its token's limits.
            let mut limits = Limits::default();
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
                        if completed.thread_id == thread_id
                            && let Item::UserMessage { client_id: Some(uuid), .. } = &completed.item
                        {
                            for chunk in echoed(uuid, &thread_id).await {
                                yield Ok(chunk);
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
                    Notification::RateLimits(snapshot) => limits.read(&snapshot.rate_limits),
                    Notification::TurnCompleted(ended) if ended.thread_id == thread_id => {
                        let turn = ended.turn;
                        let failed = turn.status != TurnStatus::Completed;
                        let error = turn.error.or(evidence.terminal.take());
                        let failure = if failed { judge(error.as_ref()) } else { Failure::Other };
                        if failure != Failure::Other {
                            // Nothing of the failed turn's retries is
                            // said. The credential is done with, and the
                            // keyring is told.
                            evidence.retries.clear();
                            let limited = failure == Failure::Usage;
                            let usage = if limited { Some(limits.refused()) } else { limits.usage() };
                            run.report(if limited { keyring::Status::UsageLimited } else { keyring::Status::AuthorizationFailure }, Some(run.progressed), usage).await;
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
                            yield Ok(refused(refusal));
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
                    run.report(keyring::Status::Success, None, limits.usage()).await;
                    break 'run;
                }
                Ending::Exited => {
                    for retry in evidence.retries.drain(..) {
                        yield Ok(retry);
                    }
                    let stderr = match process.take() {
                        Some(process) => process.stop(&connection).await,
                        None => String::new(),
                    };
                    yield Err(Error::Exited { stderr, error: evidence.terminal.take() });
                    break 'run;
                }
                Ending::Switch => {}
            }
            // The switch. With a credential left, the writer is between
            // app-servers, and an enqueue waits for the next. With none,
            // the run is over, and an enqueue is refused as closed: what
            // the run said last is the credential's failure, its death.
            let next = run.credentials.next();
            writer::set(&mut *WRITER.lock().await, if next.is_some() { Writer::Between } else { Writer::Closed });
            if let Some(process) = process.take() {
                process.stop(&connection).await;
            }
            // What Codex said after the failed turn, read to its end: a
            // message it took into the conversation as the turn failed
            // is echoed here, and not written again.
            while let Some(event) = events.next().await {
                if let Event::Notification(Notification::ItemCompleted(completed)) = event
                    && completed.thread_id == thread_id
                    && let Item::UserMessage { client_id: Some(uuid), .. } = &completed.item
                {
                    for chunk in echoed(uuid, &thread_id).await {
                        yield Ok(chunk);
                    }
                }
            }
            let Some(next) = next else {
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
            }
            match reopen(&connection, &thread_id).await {
                Ok(refusals) => {
                    for refusal in refusals {
                        yield Ok(refused(refusal));
                    }
                }
                Err(error) => {
                    yield Err(Error::Launch(error));
                    break 'run;
                }
            }
        }
        // What no call ever reached, said as the main thread's.
        for chunk in convert.unreached() {
            yield Ok(chunk);
        }
        close().await;
        // Stopped, where nothing above stopped it.
        if let Some(process) = process.take() {
            process.stop(&connection).await;
        }
    }
}

/// A message of the run's is in the conversation, echoed on the
/// thread `thread_id`: its user parts, each message's under its own
/// key, said here, once. The thread is now the conversation's for
/// good: Codex writes a thread's files when the first message enters
/// it, and not before, so a thread is remembered only here.
async fn echoed(uuid: &str, thread_id: &str) -> Vec<AgenticLoopChunk> {
    continuation::remember(thread_id.to_owned()).await;
    ledger::echoed(uuid).await.into_iter().flat_map(|message| user_parts(&message.key, message.content)).collect()
}

/// Codex refused a message enqueued into the run: news, never the run's
/// death.
fn refused(why: String) -> AgenticLoopChunk {
    notification(json!({ "kind": "message", "error": format!("codex refused a message: {why}") }), false)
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

/// Open the run on a new app-server, under the writer lock. What is
/// returned is Codex's refusals of messages. The rules:
///
/// 1. **Every message not in the conversation is written**, the first
///    beginning a turn.
/// 2. **With none, an empty turn is begun**, which has the model answer
///    what the conversation holds: the message that was in flight when
///    the last credential failed entered the conversation before the
///    model was asked, and is not sent again.
/// 3. **Then the writer is open**, and every enqueue that waited goes
///    on.
async fn reopen(connection: &Connection, thread_id: &str) -> Result<Vec<String>, String> {
    let mut held = WRITER.lock().await;
    let mut open = Open { connection: connection.clone(), thread_id: thread_id.to_owned(), turn: None };
    // Rule 1.
    let refusals = write::held(&mut open).await;
    // Rule 2.
    if open.turn.is_none() {
        let response: TurnStartResponse = connection
            .request(TURN_START, TurnStartParams { thread_id, input: &[], client_user_message_id: None })
            .await
            .map_err(|error| format!("codex did not take up the conversation: {error}"))?;
        open.turn = Some(response.turn.id);
    }
    // Rule 3.
    writer::set(&mut held, Writer::Open(open));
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
    let mut held = WRITER.lock().await;
    let Writer::Open(open) = &mut *held else {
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
        writer::set(&mut held, Writer::Closed);
        return (refusals, true);
    }
    (refusals, false)
}

/// A sub-agent's thread ended its turn: whether the run is over, by
/// [`completed`]'s rule 2, and closed, by its rule 3.
async fn finished(children_idle: bool) -> bool {
    let mut held = WRITER.lock().await;
    let Writer::Open(open) = &*held else {
        return false;
    };
    if open.turn.is_none() && children_idle && ledger::settled().await {
        writer::set(&mut held, Writer::Closed);
        return true;
    }
    false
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

/// The run closed: the writer first, so every enqueue from then on is
/// refused as closed, and nothing is entered behind the ledger's
/// clearing. Idempotent.
pub async fn close() {
    writer::set(&mut *WRITER.lock().await, Writer::Closed);
    ledger::clear().await;
}
