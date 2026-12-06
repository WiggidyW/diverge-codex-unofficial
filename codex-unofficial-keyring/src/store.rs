//! The credentials, in the tool's compartment.
//!
//! Three tables: the API key, the access tokens, each with what is
//! known of its usage, and the runs made on either. The compartment
//! is the tool's of the scope `template`: the tool is one container
//! for every agent that declares its template, and runs for no one
//! agent, so it has no compartment of the scope `instance`, and its
//! template's is its alone.

use diverge_sdk::container_proxy::inside::{Client, Scope};
use sha2::{Digest as _, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::OnceCell;

use crate::failure::Failure;

/// A time as it is listed: RFC 3339, in UTC, to the second.
macro_rules! listed_time {
    ($column:literal) => {
        concat!("to_char(", $column, " at time zone 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')")
    };
}

/// Every statement that readies the store, in order: each table made
/// where absent, so readying it again is nothing. The rules:
///
/// 1. **The API key is the newest row of its table.** Each key set is
///    a new row with a new id, and the rows before it are deleted:
///    see [`Store::set_api_key`]. So a key has an id, as a token has,
///    and what refers to a key that was replaced refers to nothing.
/// 2. **An access token is stored once**, told apart by its SHA-256:
///    the same token added again is the row there already.
/// 3. **A token's usage is beside it**: the fraction used, when that
///    resets, when it was last reported, and the models the token is
///    refusing for want of usage. A token nobody has reported on has
///    used nothing, and refuses nothing.
/// 4. **The usage is one interval's, and a reset ends it.** Once
///    `resets_at` has passed, the token has used nothing, refuses no
///    model, and has no reset to state, whatever the row still
///    holds: the row is read by that rule, and rewritten by it the
///    next time it is reported on.
/// 5. **A run is one row**, numbered by its `index`, of the one
///    credential it was made on: an access token, or an API key. Its
///    `status` is `success`, `authorization_failure` or
///    `usage_limited`, and a failure states whether the run had gone
///    some way first, `partial`, or failed up front; a success states
///    neither.
/// 6. **A credential's runs go with it, for good**, by the reference:
///    deleting an access token deletes its runs, and setting the API
///    key deletes the runs of the key it replaces.
const STATEMENTS: [&str; 5] = [
    "create table if not exists codex_api_keys (
        id bigserial primary key,
        api_key text not null
    )",
    "create table if not exists codex_access_tokens (
        id bigserial primary key,
        access_token text not null,
        sha256 text not null unique,
        added timestamptz not null default now(),
        used double precision not null default 0,
        resets_at timestamptz,
        reported_at timestamptz,
        exhausted text[] not null default '{}'
    )",
    "create table if not exists codex_runs (
        \"index\" bigserial primary key,
        access_token bigint references codex_access_tokens (id) on delete cascade,
        api_key bigint references codex_api_keys (id) on delete cascade,
        at timestamptz not null default now(),
        status text not null check (status in ('success', 'authorization_failure', 'usage_limited')),
        partial boolean,
        check ((access_token is null) <> (api_key is null)),
        check ((status = 'success') = (partial is null))
    )",
    "create index if not exists codex_runs_by_access_token on codex_runs (access_token, \"index\" desc)",
    "create index if not exists codex_runs_by_api_key on codex_runs (api_key, \"index\" desc)",
];

/// An API key set: its id.
const SET_API_KEY: &str = "insert into codex_api_keys (api_key) values ($1) returning id";

/// Every API key before the one of this id, deleted, and their runs
/// with them.
const FORGET_API_KEYS: &str = "delete from codex_api_keys where id < $1";

/// The API key: its id and itself. Rule 1.
const API_KEY: &str = "select id, api_key from codex_api_keys order by id desc limit 1";

/// Every access token, oldest first, as it is listed: see [`Listed`].
/// Rule 4 of [`STATEMENTS`] is read here: once the reset has passed,
/// nothing is used, no model is refused, and no reset is stated.
/// The time is the database's own.
const LIST: &str = concat!(
    "select id, right(access_token, 4), ",
    listed_time!("added"),
    ", case when resets_at is not null and resets_at <= now() then 0 else used end, ",
    "case when resets_at <= now() then null else ",
    listed_time!("resets_at"),
    " end, ",
    listed_time!("reported_at"),
    ", case when resets_at is not null and resets_at <= now() then '{}'::text[] else exhausted end ",
    "from codex_access_tokens order by id",
);

/// The access tokens a run on the model `$1` is to try, in the order
/// to try them: see [`Store::order`].
const ORDER: &str = "select id, right(access_token, 4), access_token from codex_access_tokens \
    where not ($1 = any(exhausted) and (resets_at is null or resets_at > now())) \
    order by case when resets_at is not null and resets_at <= now() then 0 else used end, random()";

/// An access token added, or the one there already: its id.
/// The token is told apart by its SHA-256, `$2`, and not by itself: a
/// unique index on the token would refuse one longer than an index
/// entry can hold, as an Agent Identity JWT can be.
const ADD: &str = "insert into codex_access_tokens (access_token, sha256) values ($1, $2) \
    on conflict (sha256) do update set sha256 = excluded.sha256 returning id";

/// An access token deleted, by its id.
const DELETE: &str = "delete from codex_access_tokens where id = $1";

/// Whether there is an access token of this id.
const EXISTS: &str = "select exists (select 1 from codex_access_tokens where id = $1)";

/// An access token's runs, newest first: before the run `$2`, where
/// one is given; at most `$3` of them.
const RUNS_OF_ACCESS_TOKEN: &str = concat!(
    "select \"index\", ",
    listed_time!("at"),
    ", status, partial from codex_runs \
    where access_token = $1 and ($2::bigint is null or \"index\" < $2) \
    order by \"index\" desc limit $3",
);

/// The API key's runs, newest first: before the run `$1`, where one
/// is given; at most `$2` of them. The key is the one set now.
const RUNS_OF_API_KEY: &str = concat!(
    "select \"index\", ",
    listed_time!("at"),
    ", status, partial from codex_runs \
    where api_key = (select max(id) from codex_api_keys) and ($1::bigint is null or \"index\" < $1) \
    order by \"index\" desc limit $2",
);

/// One report on the access token `$1`, whole: see [`Store::report`].
/// `$2` is the model, `$3` and `$4` the usage reported and its reset
/// in epoch seconds, each null where there is none, `$5` the status
/// and `$6` whether a failure was partial. What is returned is the
/// run's index, and no row where the token is gone.
const REPORT_ACCESS_TOKEN: &str = "with base as (
        select id, used, resets_at, exhausted, (resets_at is not null and resets_at <= now()) as ended
        from codex_access_tokens where id = $1 for update
    ), next as (
        select id,
            coalesce($3::double precision, case when ended then 0 else used end) as used,
            case when $3::double precision is not null then to_timestamp($4::double precision)
                 when ended then null else resets_at end as resets_at,
            case when ended then '{}'::text[] else exhausted end as exhausted
        from base
    ), updated as (
        update codex_access_tokens token set
            used = next.used,
            resets_at = case when $5 = 'usage_limited' and (next.resets_at is null or next.resets_at <= now())
                             then now() + interval '1 hour' else next.resets_at end,
            reported_at = case when $3::double precision is not null then now() else token.reported_at end,
            exhausted = case when $5 = 'usage_limited' and not ($2 = any(next.exhausted))
                             then array_append(next.exhausted, $2) else next.exhausted end
        from next where token.id = next.id returning token.id
    )
    insert into codex_runs (access_token, status, partial) select id, $5, $6 from updated returning \"index\"";

/// One report on the API key `$1`: a run of it, where it is still
/// there. `$2` is the status and `$3` whether a failure was partial.
const REPORT_API_KEY: &str = "insert into codex_runs (api_key, status, partial) \
    select id, $2, $3 from codex_api_keys where id = $1 returning \"index\"";

/// One access token, as it is listed: never the token itself.
pub struct Listed {
    /// Its id.
    pub id: i64,
    /// Its last four characters, to tell it from the others.
    pub ending: String,
    /// When it was added.
    pub added: String,
    /// The fraction of its subscription used, as last reported.
    pub used: f64,
    /// When the interval ends, where it was reported and has not
    /// passed.
    pub resets_at: Option<String>,
    /// When usage was last reported, if ever.
    pub reported_at: Option<String>,
    /// The models it is refusing for want of usage.
    pub exhausted: Vec<String>,
}

/// One run, as it is listed.
pub struct Run {
    /// Its index.
    pub index: i64,
    /// When it began.
    pub at: String,
    /// How it ended: `success`, `authorization_failure` or
    /// `usage_limited`.
    pub status: String,
    /// For a failure, whether the run had gone some way first; none
    /// for a success.
    pub partial: Option<bool>,
}

/// One credential, as a run is handed it.
pub struct Credential {
    /// Its id.
    pub id: i64,
    /// A token's last four characters; none for the API key.
    pub ending: Option<String>,
    /// The credential itself.
    pub secret: String,
}

/// Which credential a report is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The access token of this id.
    AccessToken(i64),
    /// The API key of this id.
    ApiKey(i64),
}

/// The usage a report carries: the fullest fraction the run saw, and
/// when it resets, in epoch seconds, where the run was told.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reported {
    /// The fraction used.
    pub used: f64,
    /// When it resets.
    pub resets_at: Option<f64>,
}

/// The pool, made on the first use that needs the database, with the
/// tables ensured. A failure leaves nothing behind, so the next use
/// tries again.
#[derive(Default)]
pub struct Store {
    pool: OnceCell<PgPool>,
}

impl Store {
    /// The pool, through the proxy's loopback pgwire.
    async fn pool(&self, client: &Client) -> Result<&PgPool, Failure> {
        self.pool
            .get_or_try_init(|| async {
                let pool = PgPoolOptions::new().max_connections(4).connect(&client.postgres_url(Scope::Template)).await?;
                for statement in STATEMENTS {
                    sqlx::query(statement).execute(&pool).await?;
                }
                Ok::<_, Failure>(pool)
            })
            .await
    }

    /// Set the API key, in place of any there was: a new row, and the
    /// rows before it deleted, with their runs, in one transaction.
    /// Two sets at once leave the later one's key: the key is the
    /// newest row, and the next set deletes whatever is before it.
    pub async fn set_api_key(&self, client: &Client, api_key: &str) -> Result<(), Failure> {
        let mut transaction = self.pool(client).await?.begin().await?;
        let (id,): (i64,) = sqlx::query_as(SET_API_KEY).bind(api_key).fetch_one(&mut *transaction).await?;
        sqlx::query(FORGET_API_KEYS).bind(id).execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Every access token, oldest first.
    pub async fn list(&self, client: &Client) -> Result<Vec<Listed>, Failure> {
        let rows: Vec<(i64, String, String, f64, Option<String>, Option<String>, Vec<String>)> = sqlx::query_as(LIST).fetch_all(self.pool(client).await?).await?;
        Ok(rows
            .into_iter()
            .map(|(id, ending, added, used, resets_at, reported_at, exhausted)| Listed { id, ending, added, used, resets_at, reported_at, exhausted })
            .collect())
    }

    /// Add an access token: its id, which is the one it had where it
    /// was there already.
    pub async fn add(&self, client: &Client, access_token: &str) -> Result<i64, Failure> {
        let sha256: String = Sha256::digest(access_token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
        let (id,): (i64,) = sqlx::query_as(ADD).bind(access_token).bind(sha256).fetch_one(self.pool(client).await?).await?;
        Ok(id)
    }

    /// Delete the access token `id`, and its runs with it: whether
    /// there was one.
    pub async fn delete(&self, client: &Client, id: i64) -> Result<bool, Failure> {
        let deleted = sqlx::query(DELETE).bind(id).execute(self.pool(client).await?).await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// Whether there is an access token `id`.
    pub async fn exists(&self, client: &Client, id: i64) -> Result<bool, Failure> {
        let (exists,): (bool,) = sqlx::query_as(EXISTS).bind(id).fetch_one(self.pool(client).await?).await?;
        Ok(exists)
    }

    /// The runs of the access token `id`: newest first, before the run
    /// `before` where one is given, at most `limit` of them.
    pub async fn runs_of_access_token(&self, client: &Client, id: i64, before: Option<i64>, limit: i64) -> Result<Vec<Run>, Failure> {
        let rows: Vec<(i64, String, String, Option<bool>)> =
            sqlx::query_as(RUNS_OF_ACCESS_TOKEN).bind(id).bind(before).bind(limit).fetch_all(self.pool(client).await?).await?;
        Ok(rows.into_iter().map(|(index, at, status, partial)| Run { index, at, status, partial }).collect())
    }

    /// The runs of the API key that is set now: newest first, before
    /// the run `before` where one is given, at most `limit` of them.
    pub async fn runs_of_api_key(&self, client: &Client, before: Option<i64>, limit: i64) -> Result<Vec<Run>, Failure> {
        let rows: Vec<(i64, String, String, Option<bool>)> = sqlx::query_as(RUNS_OF_API_KEY).bind(before).bind(limit).fetch_all(self.pool(client).await?).await?;
        Ok(rows.into_iter().map(|(index, at, status, partial)| Run { index, at, status, partial }).collect())
    }

    /// The access tokens a run on `model` is to try, in the order to
    /// try them, and then the API key. The rules:
    ///
    /// 1. **A token nobody has reported on has used nothing**, and
    ///    neither has one whose interval has ended.
    /// 2. **A token exhausted for the model is left out**, while its
    ///    interval runs.
    /// 3. **The rest are in order of usage, least first**, and tokens
    ///    of equal usage in an order drawn at random, so that agents
    ///    starting together are not all handed the same one first.
    /// 4. **The API key, where one is set, is last**: it has no
    ///    usage, and is what a run falls back to.
    pub async fn order(&self, client: &Client, model: &str) -> Result<(Vec<Credential>, Option<Credential>), Failure> {
        let pool = self.pool(client).await?;
        let tokens: Vec<(i64, String, String)> = sqlx::query_as(ORDER).bind(model).fetch_all(pool).await?;
        let key: Option<(i64, String)> = sqlx::query_as(API_KEY).fetch_optional(pool).await?;
        Ok((
            tokens.into_iter().map(|(id, ending, secret)| Credential { id, ending: Some(ending), secret }).collect(),
            key.map(|(id, secret)| Credential { id, ending: None, secret }),
        ))
    }

    /// Take one report on a credential: whether the credential was
    /// still there. One statement, so it is whole or not at all. The
    /// rules:
    ///
    /// 1. **A run is recorded** of the credential, with its status.
    /// 2. **Usage, where given, replaces the token's**: the fraction,
    ///    its reset, and the time it was reported, now.
    /// 3. **An interval that has ended is ended in the row too**: the
    ///    usage is none, and no model is exhausted, before anything
    ///    of this report is added.
    /// 4. **`usage_limited` adds the model to the exhausted**, once.
    ///    They last as long as the interval, so where the token then
    ///    has no reset still to come, the interval is taken to end in
    ///    one hour.
    /// 5. **The API key has no usage**: a report on it is rule 1
    ///    alone.
    pub async fn report(&self, client: &Client, which: Which, model: &str, status: &str, partial: Option<bool>, usage: Option<Reported>) -> Result<bool, Failure> {
        let pool = self.pool(client).await?;
        let run: Option<(i64,)> = match which {
            Which::AccessToken(id) => {
                sqlx::query_as(REPORT_ACCESS_TOKEN)
                    .bind(id)
                    .bind(model)
                    .bind(usage.map(|usage| usage.used))
                    .bind(usage.and_then(|usage| usage.resets_at))
                    .bind(status)
                    .bind(partial)
                    .fetch_optional(pool)
                    .await?
            }
            Which::ApiKey(id) => sqlx::query_as(REPORT_API_KEY).bind(id).bind(status).bind(partial).fetch_optional(pool).await?,
        };
        Ok(run.is_some())
    }
}
