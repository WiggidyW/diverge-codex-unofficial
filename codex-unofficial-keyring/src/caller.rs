//! Who is calling, and so whether the tools are served.

use std::collections::HashMap;

use diverge_sdk::civilization::endpoints::agents::templates;
use diverge_sdk::shared::mcp::attestation::{self, Caller};
use rmcp::RoleServer;
use rmcp::model::{MetaObject, RequestMetaObject};
use rmcp::service::RequestContext;
use tokio::sync::Mutex;

use crate::civilization::Civilization;
use crate::register::registered;

/// The member of a Codex agent's template arguments that says whether
/// the agent may manage the credentials.
const KEYRING_MANAGER: &str = "keyring_manager";

/// What each Codex agent template has been found to say, by the
/// template's id. A template's id is a hash of the template, so what
/// one says never changes, and it is read from the civilization once.
#[derive(Default)]
pub struct Permitted {
    templates: Mutex<HashMap<String, bool>>,
}

/// Whether the caller of a request is served the tools. The rules:
///
/// 1. **Only the attestation counts.** The caller is read from the
///    civilization's stamp under its key of the request's `_meta`, never
///    from anything the request says of itself.
/// 2. **Before the tool is registered, nobody is served.** It does
///    not yet know which image the Codex agent's is.
/// 3. **A Codex agent is told by its image**: an agent whose image
///    digest is the tool's
///    [`codex_agent_digest`](crate::arguments::Arguments::codex_agent_digest).
///    It is served only where its template's arguments have
///    `keyring_manager: true`. So an agent may have the keyring,
///    which it needs to sign in, and not be able to change what is in
///    it.
/// 4. **The template is read from the civilization**, with its arguments,
///    and what it says is kept: see [`Permitted`]. A template that
///    could not be read is not served, and is asked for again the
///    next time.
/// 5. **Everyone else is served**: an agent of another image, a client
///    over a connect, and a request with no attestation.
pub async fn served(civilization: &Civilization, permitted: &Permitted, context: &RequestContext<RoleServer>, own: Option<&RequestMetaObject>) -> bool {
    // Rule 2.
    let Some(arguments) = registered() else {
        return false;
    };
    match attestation::request(meta(context, own)) {
        // Rule 3.
        Ok(Caller::Agent(agent)) if agent.image.digest == arguments.codex_agent_digest => permits(civilization, permitted, &agent.key.template).await,
        // Rule 5.
        _ => true,
    }
}

/// Rule 4 of [`served`]: whether the template `id` says its agents
/// may manage the credentials.
async fn permits(civilization: &Civilization, permitted: &Permitted, id: &str) -> bool {
    if let Some(known) = permitted.templates.lock().await.get(id) {
        return *known;
    }
    let Ok(handle) = civilization.handle().await else {
        return false;
    };
    let request = templates::get::client::request::Frame { id: id.to_owned(), arguments: true, relay: None };
    let found = match templates::get::client::execute::execute(&handle, &request).await {
        Ok(templates::get::server::response::Frame::Found(found)) => found,
        // The civilization does not show the tool the template.
        Ok(_) => return false,
        // The request could not be put: the connection may be dead.
        Err(_) => {
            civilization.forget().await;
            return false;
        }
    };
    let says = found
        .template
        .arguments
        .as_ref()
        .and_then(|arguments| arguments.get(KEYRING_MANAGER))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    permitted.templates.lock().await.insert(id.to_owned(), says);
    says
}

/// The `_meta` the attestation is read from. rmcp moves a request's
/// `_meta` into the context before the handler runs; the params' own
/// is read only when the context holds no attestation and the params
/// do.
fn meta<'a>(context: &'a RequestContext<RoleServer>, own: Option<&'a RequestMetaObject>) -> &'a MetaObject {
    let attested = |meta: &MetaObject| meta.contains_key(diverge_sdk::shared::mcp::KEY);
    match own {
        Some(own) if !attested(&context.meta.0) && attested(&own.0) => &own.0,
        _ => &context.meta.0,
    }
}
