//! The keyring's API: what a Codex agent signs in with, and
//! what became of each.
//!
//! Two requests, beneath `/api`, which the civilization carries from an
//! agent to this program. The rules:
//!
//! 1. **Only a Codex agent is answered.** The civilization stamps
//!    each request with who is asking, in its `diverge.network`
//!    header, and the asker is read from that and never from what
//!    the request says of itself. An agent whose image is the
//!    keyring's
//!    [`codex_agent_digest`](crate::arguments::Arguments::codex_agent_digest)
//!    is answered; anyone else is `403`. Whether the agent has the
//!    keyring as a tool plays no part: that gives it the tools, and
//!    every agent signs in.
//! 2. **[`credentials`] is `POST` [`CREDENTIALS`]**, with the agent's
//!    model: `{"model":…}`. It answers the credentials a run on that
//!    model is to try, in the order to try them:
//!    `{"credentials":[{"kind":…,"id":…,"ending":…,"credential":…}]}`.
//!    The order is the keyring's: see
//!    [`Store::order`](crate::store::Store::order). With nothing to
//!    try, the list is empty.
//! 3. **[`reports`] is `POST` [`REPORTS`]**, with what became of one
//!    credential a run tried:
//!    `{"kind":…,"id":…,"model":…,"status":…,"partial":…,"usage":{"used":…,"resets_at":…}}`.
//!    `status` is `success`, `authorization_failure` or
//!    `usage_limited`; `partial` is given with a failure, and only
//!    with one; `usage` is optional, and an access token's. It answers
//!    `204`. What it does is
//!    [`Store::report`](crate::store::Store::report).
//! 4. **A report on a credential that is gone is `404`**: a token
//!    deleted, or a key replaced, since the run was handed it.
//!    Nothing is recorded.
//! 5. **A body that is not the request's is `400`**, and a store
//!    that fails is `503`. Every refusal is a JSON object with a
//!    `kind` and an `error`, and none ever carries a credential.

use std::sync::Arc;

use axum::Json;
use axum::extract::State as Shared;
use axum::http::{HeaderMap, StatusCode};
use diverge_sdk::shared::mcp::attestation::Caller;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::register::registered;
use crate::server::State;
use crate::store::{Reported, Which};

/// The path of [`credentials`].
pub const CREDENTIALS: &str = "/api/credentials";

/// The path of [`reports`].
pub const REPORTS: &str = "/api/reports";

/// A refusal: its status, and its reason.
type Refusal = (StatusCode, Json<Value>);

/// A refusal, with its kind and why.
fn refused(status: StatusCode, kind: &str, error: &str) -> Refusal {
    (status, Json(json!({ "kind": kind, "error": error })))
}

/// Which kind of credential one is, as the API names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Codex access token.
    CodexAccessToken,
    /// The OpenAI API key.
    CodexApiKey,
}

/// [`credentials`]'s request.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// The agent's model.
    pub model: String,
}

/// One credential, as [`credentials`] answers it.
#[derive(Debug, Clone, Serialize)]
pub struct Credential {
    /// Which kind it is.
    pub kind: Kind,
    /// Its id, which a report names it by.
    pub id: i64,
    /// A token's last four characters, to speak of it by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    /// The credential itself.
    pub credential: String,
}

/// How a run on a credential ended, as [`reports`] takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The credential worked.
    Success,
    /// The credential was refused.
    AuthorizationFailure,
    /// The subscription was out of usage.
    UsageLimited,
}

impl Status {
    /// The status as the store keeps it.
    fn stored(self) -> &'static str {
        match self {
            Status::Success => "success",
            Status::AuthorizationFailure => "authorization_failure",
            Status::UsageLimited => "usage_limited",
        }
    }
}

/// The usage a report carries.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    /// The fullest fraction used the run saw, `0` to `1`.
    pub used: f64,
    /// When it resets, epoch seconds, where the run was told.
    #[serde(default)]
    pub resets_at: Option<f64>,
}

/// [`reports`]'s request.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Which kind of credential it is on.
    pub kind: Kind,
    /// The credential's id, as [`credentials`] gave it.
    pub id: i64,
    /// The agent's model.
    pub model: String,
    /// How the run ended.
    pub status: Status,
    /// With a failure, whether the run had gone some way first.
    #[serde(default)]
    pub partial: Option<bool>,
    /// The usage the run saw, where it saw any: an access token's.
    #[serde(default)]
    pub usage: Option<Usage>,
}

/// Rule 1: the request is a Codex agent's, or its refusal.
fn agent(headers: &HeaderMap) -> Result<(), Refusal> {
    let Some(arguments) = registered() else {
        return Err(refused(StatusCode::CONFLICT, "unregistered", "the keyring is not registered"));
    };
    let stamp = headers
        .get(diverge_sdk::shared::mcp::KEY)
        .and_then(|stamp| stamp.to_str().ok())
        .ok_or_else(|| refused(StatusCode::FORBIDDEN, "forbidden", "the request carries no stamp of the civilization's"))?;
    match serde_json::from_str::<Caller>(stamp) {
        Ok(Caller::Agent(agent)) if agent.image.digest == arguments.codex_agent_digest => Ok(()),
        Ok(Caller::Agent(_)) => Err(refused(StatusCode::FORBIDDEN, "forbidden", "an agent of another image than the one this keyring is for")),
        Ok(_) => Err(refused(StatusCode::FORBIDDEN, "forbidden", "not an agent")),
        Err(_) => Err(refused(StatusCode::FORBIDDEN, "forbidden", "the civilization's stamp does not read as a caller")),
    }
}

/// Rule 5: the request's body as `T`, or its refusal.
fn body<T: serde::de::DeserializeOwned>(body: Value) -> Result<T, Refusal> {
    serde_json::from_value(body).map_err(|error| refused(StatusCode::BAD_REQUEST, "body", &error.to_string()))
}

/// Rule 5: a store that failed, as its refusal.
fn store(failure: crate::failure::Failure) -> Refusal {
    refused(StatusCode::SERVICE_UNAVAILABLE, "store", &failure.to_string())
}

/// Rule 2: the credentials a run is to try, in order.
pub async fn credentials(Shared(state): Shared<Arc<State>>, headers: HeaderMap, Json(asked): Json<Value>) -> Result<Json<Value>, Refusal> {
    agent(&headers)?;
    let asked: Asked = body(asked)?;
    let (tokens, key) = state.store.order(&state.client, &asked.model).await.map_err(store)?;
    let mut credentials: Vec<Credential> = tokens
        .into_iter()
        .map(|token| Credential { kind: Kind::CodexAccessToken, id: token.id, ending: token.ending, credential: token.secret })
        .collect();
    credentials.extend(key.map(|key| Credential { kind: Kind::CodexApiKey, id: key.id, ending: None, credential: key.secret }));
    Ok(Json(json!({ "credentials": credentials })))
}

/// Rules 3 and 4: what became of one credential.
pub async fn reports(Shared(state): Shared<Arc<State>>, headers: HeaderMap, Json(report): Json<Value>) -> Result<StatusCode, Refusal> {
    agent(&headers)?;
    let report: Report = body(report)?;
    // Rule 3: a failure says whether it was partial, and a success
    // does not.
    if (report.status == Status::Success) != report.partial.is_none() {
        return Err(refused(StatusCode::BAD_REQUEST, "body", "`partial` is given with a failure, and only with one"));
    }
    let (which, usage) = match report.kind {
        Kind::CodexAccessToken => (Which::AccessToken(report.id), report.usage.map(|usage| Reported { used: usage.used, resets_at: usage.resets_at })),
        // The API key has no usage.
        Kind::CodexApiKey => (Which::ApiKey(report.id), None),
    };
    let there = state.store.report(&state.client, which, &report.model, report.status.stored(), report.partial, usage).await.map_err(store)?;
    if there {
        Ok(StatusCode::NO_CONTENT)
    } else {
        // Rule 4.
        Err(refused(StatusCode::NOT_FOUND, "gone", "the keyring holds no such credential any more"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The request's headers, stamped with `caller`.
    fn stamped(caller: Value) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(diverge_sdk::shared::mcp::KEY, caller.to_string().parse().expect("a header"));
        headers
    }

    /// One test, since the registration is the program's one.
    #[tokio::test]
    async fn only_an_agent_of_the_image_is_answered() {
        let ours = format!("sha256:{}", "a".repeat(64));
        let of = |digest: &str| stamped(json!({ "kind": "agent", "image": { "digest": digest }, "template": "b".repeat(64), "index": 0 }));
        assert_eq!(agent(&of(&ours)).expect_err("unregistered").0, StatusCode::CONFLICT);
        let request = json!({ "kind": "tool", "template": "c".repeat(64), "image": { "digest": format!("sha256:{}", "d".repeat(64)) }, "owner": "template", "arguments": { "codex_agent_digest": ours } });
        let status = crate::register::register(Json(serde_json::from_value(request).expect("a registration"))).await.expect("registered");
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(agent(&of(&ours)).is_ok());
        for refused in [
            of(&format!("sha256:{}", "e".repeat(64))),
            stamped(json!({ "kind": "client", "identity": { "issuer": "https://identity.example", "subject": "a.b" }, "scope": "s" })),
            stamped(json!({ "kind": "public", "scope": "s" })),
            stamped(json!("nobody")),
            HeaderMap::new(),
        ] {
            assert_eq!(agent(&refused).expect_err("refused").0, StatusCode::FORBIDDEN);
        }
    }
}
