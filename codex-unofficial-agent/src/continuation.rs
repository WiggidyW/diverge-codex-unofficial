//! The continuation: the conversation's thread, and its rollout files,
//! in the agent's compartment of the scope `instance`.
//!
//! Codex keeps a conversation as a THREAD: append-only JSONL rollouts
//! under `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<ts>-<thread_id>
//! [_<n>].jsonl` (`.zst` once compressed; `archived_sessions/` once
//! archived), which `thread/resume` finds by the thread's id. So the
//! files ARE the continuation. Nothing else travels: not Codex's SQLite
//! databases, which each app-server has its own of and rebuilds from
//! the files, and not the config, which is the harness's.
//!
//! Two tables, reached through the proxy's loopback pgwire: the
//! thread's id, and the files, one row each, bytes verbatim, keyed by
//! their path under the home.
//!
//! # Restored once, harvested every run
//!
//! The files are written under the home the first time this program
//! runs, and never again: Codex appends to them itself, and the disk is
//! the authority from then on. The thread's id is read once, and
//! remembered from then on as each app-server names it. Every run
//! harvests at its end: the thread's files as they are, replacing the
//! rows whole in one transaction beside the id, so a run that dies
//! mid-harvest leaves the previous rows intact.

use std::io;
use std::path::{Component, Path, PathBuf};

use futures_util::TryStreamExt as _;
use sqlx::{PgPool, Row as _};
use tokio::sync::Mutex;

use crate::config::CODEX_HOME;

/// The subdirectories a thread's rollouts may be under.
const ROLLOUT_DIRS: [&str; 2] = ["sessions", "archived_sessions"];

const CREATE_THREAD: &str = "CREATE TABLE IF NOT EXISTS codex_thread (\
    id smallint PRIMARY KEY CHECK (id = 1), \
    thread_id text NOT NULL)";
const CREATE_FILES: &str = "CREATE TABLE IF NOT EXISTS codex_files (\
    path text PRIMARY KEY, content bytea NOT NULL)";
const SELECT_THREAD: &str = "SELECT thread_id FROM codex_thread WHERE id = 1";
const SELECT_FILES: &str = "SELECT path, content FROM codex_files ORDER BY path";
const UPSERT_THREAD: &str = "INSERT INTO codex_thread (id, thread_id) VALUES (1, $1) \
    ON CONFLICT (id) DO UPDATE SET thread_id = EXCLUDED.thread_id";
const CLEAR_FILES: &str = "DELETE FROM codex_files";
const INSERT_FILE: &str = "INSERT INTO codex_files (path, content) VALUES ($1, $2)";

/// What this program knows of the conversation.
struct Known {
    /// Whether the files have been restored from the rows, this
    /// program's life.
    restored: bool,
    /// The thread's id, once read or named.
    thread_id: Option<String>,
}

/// See [`Known`].
static KNOWN: Mutex<Known> = Mutex::const_new(Known { restored: false, thread_id: None });

/// The conversation's thread: known already, or read from the row, the
/// files restored under the home the first time this program looks.
/// None is a new conversation.
pub async fn load(pool: &PgPool) -> Result<Option<String>, Error> {
    let mut known = KNOWN.lock().await;
    if known.restored {
        return Ok(known.thread_id.clone());
    }
    // One after another: the pool is one connection, so the statements
    // run in turn whatever is asked, and each table is made before it is
    // read.
    sqlx::query(CREATE_THREAD).execute(pool).await?;
    sqlx::query(CREATE_FILES).execute(pool).await?;
    let row = sqlx::query(SELECT_THREAD).fetch_optional(pool).await?;
    restore(pool).await?;
    known.restored = true;
    known.thread_id = row.map(|row| row.get(0));
    Ok(known.thread_id.clone())
}

/// The conversation is now on the thread `thread_id`.
pub async fn remember(thread_id: String) {
    KNOWN.lock().await.thread_id = Some(thread_id);
}

/// Write every file row under the home, parents made. A path that is
/// absolute, names a root, or contains `..` is refused: the rows name
/// files inside the home and do not get to escape it.
async fn restore(pool: &PgPool) -> Result<(), Error> {
    let mut rows = sqlx::query(SELECT_FILES).fetch(pool);
    while let Some(row) = rows.try_next().await? {
        let path: String = row.get(0);
        let content: Vec<u8> = row.get(1);
        let relative = Path::new(&path);
        if !relative.components().all(|component| matches!(component, Component::Normal(_) | Component::CurDir)) {
            return Err(Error::Escape(path));
        }
        let target = Path::new(CODEX_HOME).join(relative);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(Error::Restore)?;
        }
        tokio::fs::write(&target, &content).await.map_err(Error::Restore)?;
    }
    Ok(())
}

/// Replace the rows with the thread and its files as the run left
/// them, in one transaction.
pub async fn harvest(pool: &PgPool) -> Result<(), Error> {
    let Some(thread_id) = KNOWN.lock().await.thread_id.clone() else {
        return Err(Error::NoThread);
    };
    let files = rollouts(&thread_id).await.map_err(Error::Harvest)?;
    let mut transaction = pool.begin().await?;
    sqlx::query(CREATE_THREAD).execute(&mut *transaction).await?;
    sqlx::query(CREATE_FILES).execute(&mut *transaction).await?;
    sqlx::query(UPSERT_THREAD).bind(&thread_id).execute(&mut *transaction).await?;
    sqlx::query(CLEAR_FILES).execute(&mut *transaction).await?;
    for (path, content) in files {
        sqlx::query(INSERT_FILE).bind(path).bind(content).execute(&mut *transaction).await?;
    }
    transaction.commit().await?;
    Ok(())
}

/// Every rollout of the thread, by path under the home: the files
/// under the rollout directories whose name carries the thread's id,
/// read as bytes.
async fn rollouts(thread_id: &str) -> io::Result<Vec<(String, Vec<u8>)>> {
    let home = Path::new(CODEX_HOME);
    let mut files = Vec::new();
    for dir in ROLLOUT_DIRS {
        let root = home.join(dir);
        if !tokio::fs::try_exists(&root).await? {
            continue;
        }
        let mut pending: Vec<PathBuf> = vec![root];
        while let Some(directory) = pending.pop() {
            let mut entries = tokio::fs::read_dir(&directory).await?;
            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                if entry.file_type().await?.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !entry.file_name().to_string_lossy().contains(thread_id) {
                    continue;
                }
                let relative = path.strip_prefix(home).map_err(|_| io::Error::other("a rollout is outside the home"))?;
                let relative = relative.components().map(|component| component.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                files.push((relative, tokio::fs::read(&path).await?));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// The continuation could not be restored or harvested.
#[derive(Debug)]
pub enum Error {
    /// The database would not answer.
    Database(sqlx::Error),
    /// A file row names a path outside the home.
    Escape(String),
    /// A file could not be written under the home.
    Restore(io::Error),
    /// The rollouts could not be read.
    Harvest(io::Error),
    /// No app-server ever named a thread, so there is nothing to
    /// harvest.
    NoThread,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Database(error) => write!(f, "the continuation's database failed: {error}"),
            Error::Escape(path) => write!(f, "a continuation file escapes the home: {path}"),
            Error::Restore(error) => write!(f, "a rollout could not be restored: {error}"),
            Error::Harvest(error) => write!(f, "the rollouts could not be read: {error}"),
            Error::NoThread => write!(f, "no thread was ever named"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Database(error) => Some(error),
            Error::Restore(error) | Error::Harvest(error) => Some(error),
            Error::Escape(_) | Error::NoThread => None,
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Error::Database(error)
    }
}

impl Error {
    /// The failure as JSON, the shape every failure has.
    pub fn message(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": "continuation",
            "error": self.to_string(),
        })
    }
}
