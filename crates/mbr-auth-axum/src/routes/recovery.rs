//! `/recovery`: sign in with a one-time recovery code into a short credential-management
//! session; `/recovery/regenerate`: mint a fresh set.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::response::{IntoResponse, Response};
use http::request::Parts;
use mbr_auth_core::SessionScope;
use mbr_errors::ApiError;
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::passkeys::{ceremonies, expose_codes, issue_session, reject};
use crate::routes::{anonymous_mutation, mutation};
use crate::state::AuthState;

#[derive(Deserialize)]
pub(super) struct RecoverBody {
    code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegenerateResponse {
    recovery_codes: Vec<String>,
}

pub(super) async fn recover(
    State(auth): State<AuthState>,
    parts: Parts,
    json: Result<Json<RecoverBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.recovery",
        auth.provider = "recovery",
        enduser.id = tracing::field::Empty
    );
    async {
        anonymous_mutation(&auth, &parts.headers)?;
        let body = json
            .map(|Json(v)| v)
            .map_err(|e| AuthRejection::from(ApiError::from(e)))?;
        let identity = ceremonies(&auth)?
            .consume_recovery_code(&body.code)
            .await
            .map_err(reject)?;
        let max_age = auth.policy().recovery_scope_lifetime;
        let (session, response) = issue_session(
            &auth,
            identity,
            "recovery",
            SessionScope::CredentialManagement,
            max_age,
        )
        .await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        tracing::info!(target: "mbr_auth", user = %session.user_id, "recovery-code sign-in");
        Ok(response)
    }
    .instrument(span.clone())
    .await
}

pub(super) async fn regenerate(
    State(auth): State<AuthState>,
    mut parts: Parts,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.recovery.regenerate",
        auth.provider = "recovery",
        enduser.id = tracing::field::Empty
    );
    async {
        let session = mutation(&auth, &mut parts).await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        let codes = ceremonies(&auth)?
            .regenerate_recovery_codes(&session.user_id)
            .await
            .map_err(reject)?;
        tracing::info!(target: "mbr_auth", user = %session.user_id, "recovery codes regenerated");
        Ok(Json(RegenerateResponse {
            recovery_codes: expose_codes(&codes),
        })
        .into_response())
    }
    .instrument(span.clone())
    .await
}
