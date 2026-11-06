//! `GET /me`: the session as JSON, including the CSRF token for SPAs.

use std::time::SystemTime;

use axum::Json;
use axum::extract::State;
use mbr_auth_core::{Role, Session, SessionScope};
use serde::Serialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::extract::ManagementUser;
use crate::state::AuthState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityBody<'a> {
    subject: &'a str,
    issuer: &'a str,
    email: Option<&'a str>,
    display_name: Option<&'a str>,
    roles: Vec<Role>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claims: Option<&'a serde_json::Map<String, serde_json::Value>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeBody<'a> {
    identity: IdentityBody<'a>,
    user_id: &'a str,
    provider: &'a str,
    scope: SessionScope,
    csrf_token: String,
    created_at: String,
    expires_at: String,
    idle_expires_at: String,
}

pub(crate) fn rfc3339(at: SystemTime) -> String {
    OffsetDateTime::from(at)
        .format(&Rfc3339)
        .unwrap_or_else(|_| String::from("1970-01-01T00:00:00Z"))
}

pub(crate) fn me_json(session: &Session, expose_claims: bool) -> serde_json::Value {
    let body = MeBody {
        identity: IdentityBody {
            subject: &session.identity.subject,
            issuer: &session.identity.issuer,
            email: session.identity.email.as_deref(),
            display_name: session.identity.display_name.as_deref(),
            roles: session.identity.roles.iter().copied().collect(),
            claims: expose_claims.then_some(&session.identity.claims),
        },
        user_id: session.user_id.as_str(),
        provider: &session.provider,
        scope: session.scope,
        csrf_token: session.csrf_token(),
        created_at: rfc3339(session.created_at),
        expires_at: rfc3339(session.expires_at),
        idle_expires_at: rfc3339(session.idle_expires_at),
    };
    serde_json::to_value(body).unwrap_or(serde_json::Value::Null)
}

pub(super) async fn me(
    State(auth): State<AuthState>,
    ManagementUser(session): ManagementUser,
) -> Json<serde_json::Value> {
    let _span = tracing::info_span!(
        "auth.me",
        auth.provider = %session.provider,
        enduser.id = %session.user_id
    )
    .entered();
    Json(me_json(&session, auth.routes.expose_claims))
}
