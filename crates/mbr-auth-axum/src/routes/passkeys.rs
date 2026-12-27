//! `/passkeys/*`: `WebAuthn` registration and login ceremonies plus credential management.
//!
//! Ceremony state lives in the challenge store; the browser only ever sees the `challengeId`
//! and the `publicKey` options it hands to `navigator.credentials`.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::SET_COOKIE;
use http::request::Parts;
use mbr_auth_core::{
    AuthError, CredentialId, EndReason, PasskeyCredential, RecoveryCode, Session, SessionScope,
    UserDirectory as _,
};
use mbr_auth_passkeys::proto::{PublicKeyCredential, RegisterPublicKeyCredential};
use mbr_auth_passkeys::{Ceremonies, PasskeyError};
use mbr_errors::ApiError;
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::me::{me_json, rfc3339};
use crate::routes::{anonymous_mutation, mutation};
use crate::state::AuthState;

/// A passkey as the management UI sees it: no public key, no sign count.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent WebAuthn credential flags in the contract"
)]
pub(crate) struct PasskeySummary {
    credential_id: String,
    nickname: String,
    created_at: String,
    last_used_at: Option<String>,
    transports: Vec<String>,
    backup_eligible: bool,
    backup_state: bool,
    counter_supported: bool,
    cloned: bool,
    aaguid: Option<uuid::Uuid>,
}

impl From<&PasskeyCredential> for PasskeySummary {
    fn from(c: &PasskeyCredential) -> Self {
        Self {
            credential_id: c.credential_id.to_string(),
            nickname: c.nickname.clone(),
            created_at: rfc3339(c.created_at),
            last_used_at: c.last_used_at.map(rfc3339),
            transports: c.transports.clone(),
            backup_eligible: c.backup_eligible,
            backup_state: c.backup_state,
            counter_supported: c.counter_supported,
            cloned: c.cloned_at.is_some(),
            aaguid: c.aaguid,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChallengeEnvelope<T> {
    challenge_id: String,
    public_key: T,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegisterStartBody {
    #[serde(default)]
    #[allow(
        dead_code,
        reason = "the nickname is bound at finish; accepted here for symmetry"
    )]
    nickname: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RegisterFinishBody {
    challenge_id: String,
    #[serde(default)]
    nickname: String,
    credential: RegisterPublicKeyCredential,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterFinishResponse {
    credential: PasskeySummary,
    recovery_codes: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct LoginStartBody {
    #[serde(default)]
    conditional: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LoginFinishBody {
    challenge_id: String,
    credential: PublicKeyCredential,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListResponse {
    passkeys: Vec<PasskeySummary>,
    recovery_codes_remaining: u32,
}

#[derive(Deserialize)]
pub(super) struct RenameBody {
    nickname: String,
}

pub(crate) fn expose_codes(codes: &[RecoveryCode]) -> Vec<String> {
    codes.iter().map(|c| c.expose().to_owned()).collect()
}

pub(crate) fn reject(e: PasskeyError) -> AuthRejection {
    AuthRejection::from(ApiError::from(e))
}

fn body<T>(json: Result<Json<T>, JsonRejection>) -> Result<T, AuthRejection> {
    json.map(|Json(v)| v)
        .map_err(|e| AuthRejection::from(ApiError::from(e)))
}

/// The ceremonies, which [`crate::routes`] only mounts when they are configured.
pub(crate) fn ceremonies(auth: &AuthState) -> Result<&Arc<Ceremonies>, AuthRejection> {
    auth.passkeys
        .as_ref()
        .ok_or_else(AuthRejection::provider_unavailable)
}

fn parse_credential_id(raw: &str) -> Result<CredentialId, AuthRejection> {
    raw.parse::<CredentialId>()
        .map_err(|_| AuthRejection::from(ApiError::not_found("not_found", "passkey not found")))
}

/// Issue a session for `identity` and render the `/me` body with the cookies set.
///
/// The user is looked up again once the session exists: `AuthState::remove_user` ends sessions
/// last, so either it ends this one or this sees that the user is gone.
pub(crate) async fn issue_session(
    auth: &AuthState,
    identity: mbr_auth_core::Identity,
    provider: &str,
    scope: SessionScope,
    max_age: std::time::Duration,
) -> Result<(Session, Response), AuthRejection> {
    let (token, session) = auth
        .sessions
        .issue_identity(identity, None, provider, scope)
        .await?;
    let user = auth.users.find(&session.user_id).await;
    if !matches!(user, Ok(Some(_))) {
        auth.sessions
            .end(&session.token_hash, EndReason::Revoked)
            .await?;
        user.map_err(AuthError::from)?;
        return Err(AuthError::UnknownUser.into());
    }
    let mut response = Json(me_json(&session, auth.routes.expose_claims)).into_response();
    let headers = response.headers_mut();
    headers.append(SET_COOKIE, auth.cookies.set_session(&token, max_age));
    headers.append(
        SET_COOKIE,
        auth.cookies.set_csrf(&session.csrf_token(), max_age),
    );
    Ok((session, response))
}

pub(super) async fn register_start(
    State(auth): State<AuthState>,
    mut parts: Parts,
    json: Result<Json<RegisterStartBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.register_start",
        auth.provider = "passkey",
        enduser.id = tracing::field::Empty
    );
    async {
        let session = mutation(&auth, &mut parts).await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        let _ = body(json)?;
        let start = ceremonies(&auth)?
            .register_start(&session.identity)
            .await
            .map_err(reject)?;
        Ok(Json(ChallengeEnvelope {
            challenge_id: start.challenge_id,
            public_key: start.public_key.public_key,
        })
        .into_response())
    }
    .instrument(span.clone())
    .await
}

pub(super) async fn register_finish(
    State(auth): State<AuthState>,
    mut parts: Parts,
    json: Result<Json<RegisterFinishBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.register_finish",
        auth.provider = "passkey",
        enduser.id = tracing::field::Empty
    );
    async {
        let session = mutation(&auth, &mut parts).await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        let body = body(json)?;
        let outcome = ceremonies(&auth)?
            .register_finish(
                &session.user_id,
                &body.challenge_id,
                &body.nickname,
                &body.credential,
            )
            .await
            .map_err(reject)?;
        tracing::info!(
            target: "mbr_auth",
            user = %session.user_id,
            credential = %outcome.credential.credential_id,
            "passkey registered"
        );
        Ok((
            StatusCode::CREATED,
            Json(RegisterFinishResponse {
                credential: PasskeySummary::from(&outcome.credential),
                recovery_codes: outcome.recovery_codes.as_deref().map(expose_codes),
            }),
        )
            .into_response())
    }
    .instrument(span.clone())
    .await
}

pub(super) async fn login_start(
    State(auth): State<AuthState>,
    parts: Parts,
    raw: axum::body::Bytes,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!("auth.passkeys.login_start", auth.provider = "passkey");
    async {
        anonymous_mutation(&auth, &parts.headers)?;
        let body: LoginStartBody = if raw.is_empty() {
            LoginStartBody::default()
        } else {
            serde_json::from_slice(&raw).map_err(|e| {
                AuthRejection::from(ApiError::bad_request("invalid_json", e.to_string()))
            })?
        };
        let start = ceremonies(&auth)?
            .login_start(body.conditional)
            .await
            .map_err(reject)?;
        Ok(Json(ChallengeEnvelope {
            challenge_id: start.challenge_id,
            public_key: start.public_key.public_key,
        })
        .into_response())
    }
    .instrument(span)
    .await
}

pub(super) async fn login_finish(
    State(auth): State<AuthState>,
    parts: Parts,
    json: Result<Json<LoginFinishBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.login_finish",
        auth.provider = "passkey",
        enduser.id = tracing::field::Empty
    );
    let result = async {
        anonymous_mutation(&auth, &parts.headers)?;
        let body = body(json)?;
        let outcome = ceremonies(&auth)?
            .login_finish(&body.challenge_id, &body.credential)
            .await
            .map_err(reject)?;
        let max_age = auth.policy().absolute;
        let (session, response) = issue_session(
            &auth,
            outcome.identity,
            "passkey",
            SessionScope::Full,
            max_age,
        )
        .await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        tracing::info!(
            target: "mbr_auth",
            user = %session.user_id,
            credential = %outcome.credential.credential_id,
            "passkey login completed"
        );
        Ok(response)
    }
    .instrument(span.clone())
    .await;
    crate::metrics::login(
        "passkey",
        if result.is_ok() { "success" } else { "failure" },
    );
    result
}

pub(super) async fn list(
    State(auth): State<AuthState>,
    crate::extract::ManagementUser(session): crate::extract::ManagementUser,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.list",
        auth.provider = "passkey",
        enduser.id = %session.user_id
    );
    async {
        let listing = ceremonies(&auth)?
            .list(&session.user_id)
            .await
            .map_err(reject)?;
        Ok(Json(ListResponse {
            passkeys: listing.passkeys.iter().map(PasskeySummary::from).collect(),
            recovery_codes_remaining: listing.recovery_codes_remaining,
        })
        .into_response())
    }
    .instrument(span)
    .await
}

pub(super) async fn rename(
    State(auth): State<AuthState>,
    Path(credential_id): Path<String>,
    mut parts: Parts,
    json: Result<Json<RenameBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.rename",
        auth.provider = "passkey",
        enduser.id = tracing::field::Empty
    );
    async {
        let session = mutation(&auth, &mut parts).await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        let body = body(json)?;
        let id = parse_credential_id(&credential_id)?;
        let credential = ceremonies(&auth)?
            .rename(&session.user_id, &id, &body.nickname)
            .await
            .map_err(reject)?;
        Ok(Json(PasskeySummary::from(&credential)).into_response())
    }
    .instrument(span.clone())
    .await
}

pub(super) async fn delete(
    State(auth): State<AuthState>,
    Path(credential_id): Path<String>,
    mut parts: Parts,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.passkeys.delete",
        auth.provider = "passkey",
        enduser.id = tracing::field::Empty
    );
    async {
        let session = mutation(&auth, &mut parts).await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        let id = parse_credential_id(&credential_id)?;
        ceremonies(&auth)?
            .delete(&session.user_id, &id, !auth.providers.is_empty())
            .await
            .map_err(reject)?;
        tracing::info!(
            target: "mbr_auth",
            user = %session.user_id,
            credential = %id,
            "passkey deleted"
        );
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .instrument(span.clone())
    .await
}
