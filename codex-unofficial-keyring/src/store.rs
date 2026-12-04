//! The credentials, in the tool's database.
//!
//! Two tables: the one API key, and the access tokens. The database
//! is the tool's `template` one: the tool is one container for every
//! agent that declares its template, and runs for no one agent, so it
//! has no `instance` database, and its template's is its alone.

use diverge_sdk::container_proxy::inside::{Client, Database};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::OnceCell;

use crate::failure::Failure;

/// Every statement that readies the store, in order: each table made
/// where absent, so readying it again is nothing. The API key is one
/// row, its `id` pinned to `1`. An access token is stored once: the
/// same token added again is the row there already.
const STATEMENTS: [&str; 2] = [
    "create table if not exists codex_api_key (
        id smallint primary key check (id = 1),
        api_key text not null
    )",
    "create table if not exists codex_access_tokens (
        id bigserial primary key,
        access_token text not null unique,
        added timestamptz not null default now()
    )",
];

/// The API key, written or replaced.
const SET_API_KEY: &str = "insert into codex_api_key (id, api_key) values (1, $1) \
    on conflict (id) do update set api_key = excluded.api_key";

/// Every access token, oldest first: its id, its last four
/// characters, and when it was added, as RFC 3339 in UTC.
const LIST: &str = "select id, right(access_token, 4), \
    to_char(added at time zone 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
    from codex_access_tokens order by id";

/// An access token added, or the one there already: its id.
const ADD: &str = "insert into codex_access_tokens (access_token) values ($1) \
    on conflict (access_token) do update set access_token = excluded.access_token returning id";

/// An access token deleted, by its id.
const DELETE: &str = "delete from codex_access_tokens where id = $1";

/// One access token, as it is listed: never the token itself.
pub struct Listed {
    /// Its id, which `delete_access_token` takes.
    pub id: i64,
    /// Its last four characters, to tell it from the others.
    pub ending: String,
    /// When it was added.
    pub added: String,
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
                let pool = PgPoolOptions::new().max_connections(4).connect(&client.postgres_url(Database::Template)).await?;
                for statement in STATEMENTS {
                    sqlx::query(statement).execute(&pool).await?;
                }
                Ok::<_, Failure>(pool)
            })
            .await
    }

    /// Set the API key, in place of any there was.
    pub async fn set_api_key(&self, client: &Client, api_key: &str) -> Result<(), Failure> {
        sqlx::query(SET_API_KEY).bind(api_key).execute(self.pool(client).await?).await?;
        Ok(())
    }

    /// Every access token, oldest first.
    pub async fn list(&self, client: &Client) -> Result<Vec<Listed>, Failure> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(LIST).fetch_all(self.pool(client).await?).await?;
        Ok(rows.into_iter().map(|(id, ending, added)| Listed { id, ending, added }).collect())
    }

    /// Add an access token: its id, which is the one it had where it
    /// was there already.
    pub async fn add(&self, client: &Client, access_token: &str) -> Result<i64, Failure> {
        let (id,): (i64,) = sqlx::query_as(ADD).bind(access_token).fetch_one(self.pool(client).await?).await?;
        Ok(id)
    }

    /// Delete the access token `id`: whether there was one.
    pub async fn delete(&self, client: &Client, id: i64) -> Result<bool, Failure> {
        let deleted = sqlx::query(DELETE).bind(id).execute(self.pool(client).await?).await?;
        Ok(deleted.rows_affected() > 0)
    }
}
