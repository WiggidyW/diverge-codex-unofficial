//! `POST /register`: the arguments, once, and what the tool asks of
//! the civilization.

use axum::Json;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register;
use diverge_sdk::container_proxy::inside::register::response::Response;
use diverge_sdk::shared::permission::{Grant, agents_templates};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::arguments::Arguments;

/// The arguments of the one registration, once it has happened.
static REGISTERED: OnceCell<Arguments> = OnceCell::const_new();

/// What the tool was registered with; none before it was.
pub fn registered() -> Option<&'static Arguments> {
    REGISTERED.get()
}

/// What the tool asks of the civilization: over the templates of the agents
/// that have it, and no other template, `get` and `arguments`.
/// It reads one thing of one kind of template: whether a Codex
/// agent's says it may manage the credentials. See
/// [`caller`](crate::caller).
fn permissions() -> Vec<Grant> {
    vec![Grant::AgentsTemplates(agents_templates::Permission::Over {
        actions: vec![agents_templates::Over::Get, agents_templates::Over::Arguments],
        within: agents_templates::Within::Attached,
    })]
}

/// `POST /register`: arguments that are not [`Arguments`], or that
/// name an empty digest, are `400`; a second registration, whatever
/// it carries, is `409`; otherwise `200` with the tool's
/// [`permissions`]. It depends on nothing.
pub async fn register(Json(request): Json<register::request::Request>) -> Result<(StatusCode, Json<Response>), (StatusCode, Json<Value>)> {
    let arguments = match serde_json::from_value::<Arguments>(request.arguments) {
        Ok(arguments) => arguments,
        Err(error) => return Err((StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() })))),
    };
    if arguments.codex_agent_digest.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": "`codex_agent_digest` is required, and is not empty" }))));
    }
    match REGISTERED.set(arguments) {
        Ok(()) => Ok((
            StatusCode::OK,
            Json(Response {
                permissions: permissions(),
                ..Response::default()
            }),
        )),
        Err(_) => Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "the tool is registered, and it never changes" })))),
    }
}
