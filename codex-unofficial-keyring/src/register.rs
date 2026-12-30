//! `POST /register`: the arguments, once.

use axum::Json;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::arguments::Arguments;

/// The arguments of the one registration, once it has happened.
static REGISTERED: OnceCell<Arguments> = OnceCell::const_new();

/// What the tool was registered with; none before it was.
pub fn registered() -> Option<&'static Arguments> {
    REGISTERED.get()
}

/// `POST /register`: arguments that are not [`Arguments`], or that
/// name an empty digest, are `400`; a second registration, whatever
/// it carries, is `409`; otherwise `204`.
pub async fn register(Json(request): Json<register::request::Request>) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    let arguments = match serde_json::from_value::<Arguments>(request.arguments) {
        Ok(arguments) => arguments,
        Err(error) => return Err((StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() })))),
    };
    if arguments.codex_agent_digest.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": "`codex_agent_digest` is required, and is not empty" }))));
    }
    match REGISTERED.set(arguments) {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(_) => Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "the tool is registered, and it never changes" })))),
    }
}
