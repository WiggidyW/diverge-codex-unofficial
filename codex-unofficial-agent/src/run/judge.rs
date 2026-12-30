//! Why a turn failed, as far as the credential goes.

use crate::appserver::protocol::TurnError;

/// Why a turn failed, as far as the credential goes.
///
/// A run tries its credentials in order, one app-server each. The
/// rules:
///
/// 1. **A turn is judged when it ends**, from the failure its
///    `turn/completed` carries, or else the last `error` Codex said
///    it would not retry. What Codex says while it retries is held,
///    since the turn may outlive it.
/// 2. **[`Usage`](Failure::Usage): out of usage**: a plan's limit, or
///    the account's credits or spend limit. The keyring is told, with
///    a token's usage as the run saw it, and the next credential is
///    tried.
/// 3. **[`Authorization`](Failure::Authorization): the credential was
///    refused.** The keyring is told, and the next credential is
///    tried.
/// 4. **[`Other`](Failure::Other): anything else**, throttling and an
///    unknown model among it. The credential is not at fault, the
///    keyring is told nothing, and nothing else is tried: the failure
///    is the run's own.
/// 5. **A switch is the same at the start of a run and in the middle
///    of one**: the app-server is stopped, a notification names the
///    credential, and the run goes on with the next.
/// 6. **A credential that failed is not tried again in the run.**
///    With none left, the run ends, and the last thing it said is the
///    last credential's failure: its death.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The credential is out of usage.
    Usage,
    /// The credential was refused.
    Authorization,
    /// Anything else.
    Other,
}

/// The kinds of failure that are a credential out of usage, as Codex
/// names them (`app-server-protocol/src/protocol/v2/shared.rs:76-138`).
/// `usageLimitExceeded` covers a plan's limit, a quota, and a plan
/// that does not include Codex (`protocol/src/error.rs:599-660`).
const USAGE: [&str; 5] = [
    "usageLimitExceeded",
    "apiKeySpendLimitExceeded",
    "projectSpendLimitExceeded",
    "organizationSpendLimitExceeded",
    "gatewaySpendLimitExceeded",
];

/// The kinds of failure that carry the HTTP status the request was
/// answered with.
const WITH_STATUS: [&str; 4] = ["httpConnectionFailed", "responseStreamConnectionFailed", "responseStreamDisconnected", "responseTooManyFailedAttempts"];

/// What a failed turn's failure is, read from the kind Codex gives it
/// and never from its wording. The rules:
///
/// 1. **Usage**: one of [`USAGE`], for either kind of credential.
/// 2. **Authorization**: `unauthorized`, or one of [`WITH_STATUS`]
///    carrying `401` or `403`. An access token's `401` arrives as the
///    status, since Codex does not try to refresh one.
/// 3. **Other**: everything else, a failure with no kind among it.
pub fn judge(error: Option<&TurnError>) -> Failure {
    let Some(error) = error else {
        return Failure::Other;
    };
    let info = error.info();
    // Rule 1.
    if USAGE.iter().any(|name| info.is(name)) {
        return Failure::Usage;
    }
    // Rule 2.
    if info.is("unauthorized") || (WITH_STATUS.iter().any(|name| info.is(name)) && matches!(info.status, Some(401 | 403))) {
        return Failure::Authorization;
    }
    // Rule 3.
    Failure::Other
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// A failure of the kind `info`.
    fn failed(info: Value) -> Failure {
        judge(Some(&TurnError { message: "why".to_owned(), codex_error_info: Some(info), additional_details: None }))
    }

    #[test]
    fn a_failure_is_judged_by_its_kind() {
        for usage in USAGE {
            assert_eq!(failed(json!(usage)), Failure::Usage, "{usage}");
        }
        assert_eq!(failed(json!("unauthorized")), Failure::Authorization);
        assert_eq!(failed(json!({ "httpConnectionFailed": { "httpStatusCode": 401 } })), Failure::Authorization);
        assert_eq!(failed(json!({ "httpConnectionFailed": { "httpStatusCode": 500 } })), Failure::Other);
        assert_eq!(failed(json!("rateLimitExceeded")), Failure::Other);
        assert_eq!(judge(None), Failure::Other);
    }
}
