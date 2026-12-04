//! One Codex app-server: the process, and the connection to it.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::protocol::Notification;

/// The native Codex binary. The npm package's launcher finds it and
/// replaces itself with it; the image links it here when it is built,
/// so the harness starts it directly, and a stopped harness leaves no
/// launcher behind.
pub const PROGRAM: &str = "/usr/local/bin/codex-native";

/// The most lines of Codex's stderr that are kept, the last ones: what
/// is said of a Codex that exits before it answers.
const TAIL: usize = 32;

/// What Codex said that is not an answer to a request.
#[derive(Debug)]
pub enum Event {
    /// A notification the harness reads.
    Notification(Notification),
    /// Codex asked the client something, which was refused at once:
    /// the request's method.
    Request(String),
    /// A line that is not the protocol: why.
    Protocol(String),
}

/// Why a request was not answered.
#[derive(Debug)]
pub enum Error {
    /// Codex answered with an error.
    Rpc(RpcError),
    /// The connection is closed: the harness closed it, or Codex
    /// exited.
    Closed,
    /// The request could not be written.
    Io(std::io::Error),
    /// The answer is not the shape the request's answer has.
    Answer(serde_json::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Rpc(error) => write!(f, "codex refused the request, {}: {}", error.code, error.message),
            Error::Closed => write!(f, "codex is not running"),
            Error::Io(error) => write!(f, "the request could not be written to codex: {error}"),
            Error::Answer(error) => write!(f, "codex's answer does not read: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// An error Codex answered a request with (`app-server-protocol/src/rpc.rs`).
#[derive(Debug, Clone, Deserialize)]
pub struct RpcError {
    /// The code.
    pub code: i64,
    /// Codex's words.
    pub message: String,
}

/// The requests awaiting their answers, and the next request's id.
struct Pending {
    next: i64,
    waiting: HashMap<i64, oneshot::Sender<Result<Value, RpcError>>>,
    /// Whether Codex's output has ended: no answer comes any more, so
    /// a request is refused rather than awaited.
    ended: bool,
}

/// The connection's two halves that any task may use: the stdin, and
/// the requests awaiting answers.
struct Shared {
    /// Codex's stdin: none once closed. Holding the lock is the sole
    /// right to write a line, so lines never interleave.
    stdin: Mutex<Option<ChildStdin>>,
    /// See [`Pending`].
    pending: Mutex<Pending>,
}

/// The connection to one app-server: requests and notifications out.
/// Clones share it.
#[derive(Clone)]
pub struct Connection {
    shared: Arc<Shared>,
}

/// One message to Codex, as a line: no `"jsonrpc"` member, which the
/// app-server neither sends nor wants (`app-server-protocol/src/rpc.rs:1-2`).
#[derive(Serialize)]
struct Outgoing<'a, P: Serialize> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<P>,
}

impl Connection {
    /// Ask `method` with `params`, and wait for the answer, as `R`.
    ///
    /// The request is entered as awaited before it is written, so its
    /// answer always finds it. Nothing here gives up waiting: an
    /// answer comes, or the connection ends and the wait with it.
    pub async fn request<P: Serialize, R: DeserializeOwned>(&self, method: &str, params: P) -> Result<R, Error> {
        let (sender, receiver) = oneshot::channel();
        let id = {
            let mut pending = self.shared.pending.lock().await;
            if pending.ended {
                return Err(Error::Closed);
            }
            let id = pending.next;
            pending.next += 1;
            pending.waiting.insert(id, sender);
            id
        };
        if let Err(error) = self.write(&Outgoing { id: Some(id), method, params: Some(params) }).await {
            self.shared.pending.lock().await.waiting.remove(&id);
            return Err(error);
        }
        match receiver.await {
            Ok(Ok(answer)) => serde_json::from_value(answer).map_err(Error::Answer),
            Ok(Err(error)) => Err(Error::Rpc(error)),
            Err(_) => Err(Error::Closed),
        }
    }

    /// Tell Codex `method`, a notification: nothing is answered.
    pub async fn notify(&self, method: &str) -> Result<(), Error> {
        self.write(&Outgoing::<()> { id: None, method, params: None }).await
    }

    /// Write one message, as one line.
    async fn write<P: Serialize>(&self, message: &Outgoing<'_, P>) -> Result<(), Error> {
        let mut line = serde_json::to_vec(message).map_err(Error::Answer)?;
        line.push(b'\n');
        let mut stdin = self.shared.stdin.lock().await;
        let Some(pipe) = stdin.as_mut() else {
            return Err(Error::Closed);
        };
        pipe.write_all(&line).await.map_err(Error::Io)?;
        pipe.flush().await.map_err(Error::Io)
    }

    /// Close Codex's stdin: the app-server's sign to finish, shut its
    /// threads down, and exit (`app-server/src/lib.rs:1224-1247`).
    /// Every write after is [`Error::Closed`].
    pub async fn close(&self) {
        self.shared.stdin.lock().await.take();
    }
}

/// The app-server process: what is left to stop it.
pub struct Process {
    child: Child,
    /// The reader of Codex's stderr, which keeps its last lines.
    stderr: JoinHandle<VecDeque<String>>,
}

impl Process {
    /// Stop the process: its stdin closed, and its exit waited for, so
    /// everything it keeps on disk is written before another process
    /// reads it. What is returned is the last lines it wrote to stderr,
    /// joined, read to their end. Nothing here gives up waiting.
    pub async fn stop(mut self, connection: &Connection) -> String {
        connection.close().await;
        let _ = self.child.wait().await;
        match self.stderr.await {
            Ok(tail) => tail.into_iter().collect::<Vec<_>>().join("\n"),
            Err(_) => String::new(),
        }
    }
}

/// Codex's events, in the order it said them. The stream ends when
/// Codex's stdout does.
pub struct Events {
    receiver: mpsc::UnboundedReceiver<Event>,
}

impl Events {
    /// The next event, or none once Codex's stdout has ended.
    pub async fn next(&mut self) -> Option<Event> {
        self.receiver.recv().await
    }
}

/// Start one app-server: `command`, which the caller has given its
/// arguments and environment, with every pipe taken, and the
/// connection's reader running. Nothing is said to it yet.
///
/// The command is killed if it is dropped while running: an abandoned
/// run leaves nothing behind.
pub fn spawn(mut command: Command) -> std::io::Result<(Connection, Events, Process)> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn()?;
    let stdin = child.stdin.take().expect("stdin piped above");
    let stdout = child.stdout.take().expect("stdout piped above");
    let stderr = child.stderr.take().expect("stderr piped above");
    let shared = Arc::new(Shared { stdin: Mutex::new(Some(stdin)), pending: Mutex::new(Pending { next: 0, waiting: HashMap::new(), ended: false }) });
    let connection = Connection { shared };
    let (sender, receiver) = mpsc::unbounded_channel();
    tokio::spawn(read(stdout, connection.clone(), sender));
    let stderr = tokio::spawn(keep_tail(stderr));
    Ok((connection, Events { receiver }, Process { child, stderr }))
}

/// One line from Codex, as far as telling its kind goes
/// (`app-server-protocol/src/rpc.rs:35-88`).
#[derive(Deserialize)]
struct Incoming {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<RpcError>,
}

/// The connection's reader: every line of Codex's stdout, sorted. The
/// rules:
///
/// 1. **An answer** (an `id` with a `result` or an `error`) goes to
///    the request awaiting it.
/// 2. **A request** (an `id` with a `method`) is refused at once, on
///    a task of its own, so the reader never waits on the stdin. The
///    harness offers no approvals and no input, and under `never`
///    approval and full access Codex asks none. Its method is told as
///    an [`Event::Request`].
/// 3. **A notification** (a `method` alone) is parsed: one the
///    harness reads becomes an [`Event::Notification`]; one it does
///    not is skipped; one it reads that does not parse is an
///    [`Event::Protocol`].
/// 4. **Anything else** is an [`Event::Protocol`].
/// 5. **The reader never stops reading** while stdout is open, since
///    the events go to an unbounded channel: Codex is never held up
///    writing.
/// 6. **When stdout ends**, every request still awaiting an answer is
///    told the connection is closed, every request after is refused as
///    closed, the stdin is closed, and the events end.
async fn read(stdout: ChildStdout, connection: Connection, events: mpsc::UnboundedSender<Event>) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let incoming = match serde_json::from_str::<Incoming>(&line) {
            Ok(incoming) => incoming,
            Err(error) => {
                let _ = events.send(Event::Protocol(format!("codex wrote a line that is not JSON ({error}): {line}")));
                continue;
            }
        };
        match incoming {
            // Rule 1.
            Incoming { id: Some(id), method: None, result, error, .. } => {
                let Some(id) = id.as_i64() else { continue };
                let Some(sender) = connection.shared.pending.lock().await.waiting.remove(&id) else { continue };
                let _ = sender.send(match error {
                    Some(error) => Err(error),
                    None => Ok(result.unwrap_or(Value::Null)),
                });
            }
            // Rule 2.
            Incoming { id: Some(id), method: Some(method), .. } => {
                let _ = events.send(Event::Request(method));
                let connection = connection.clone();
                tokio::spawn(async move {
                    let refusal = serde_json::json!({
                        "id": id,
                        "error": { "code": -32000, "message": "this client answers no requests" },
                    });
                    let mut line = refusal.to_string().into_bytes();
                    line.push(b'\n');
                    let mut stdin = connection.shared.stdin.lock().await;
                    if let Some(pipe) = stdin.as_mut() {
                        let _ = pipe.write_all(&line).await;
                        let _ = pipe.flush().await;
                    }
                });
            }
            // Rule 3.
            Incoming { id: None, method: Some(method), params, .. } => match Notification::parse(&method, params.unwrap_or(Value::Null)) {
                Ok(Some(notification)) => {
                    let _ = events.send(Event::Notification(notification));
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = events.send(Event::Protocol(format!("codex's `{method}` does not read: {error}")));
                }
            },
            // Rule 4.
            Incoming { id: None, method: None, .. } => {
                let _ = events.send(Event::Protocol(format!("codex wrote a line that is not the protocol: {line}")));
            }
        }
    }
    // Rule 6: the senders dropped, every wait ends.
    {
        let mut pending = connection.shared.pending.lock().await;
        pending.ended = true;
        pending.waiting.clear();
    }
    connection.close().await;
}

/// Keep the last [`TAIL`] lines of Codex's stderr, reading it to its
/// end so Codex is never held up writing it. A line that is not UTF-8
/// is kept as near as it reads.
async fn keep_tail(stderr: ChildStderr) -> VecDeque<String> {
    let mut reader = BufReader::new(stderr);
    let mut tail = VecDeque::new();
    let mut line = Vec::new();
    while let Ok(read) = reader.read_until(b'\n', &mut line).await {
        if read == 0 {
            break;
        }
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(String::from_utf8_lossy(&line).trim_end().to_owned());
        line.clear();
    }
    tail
}
