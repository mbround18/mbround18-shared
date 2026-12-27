//! `/invitations/redeem`: use up an invitation for a short credential-management session, in
//! which the person registers a passkey.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::response::Response;
use http::request::Parts;
use mbr_auth_core::{AuthError, SessionScope};
use mbr_errors::ApiError;
use serde::Deserialize;
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::anonymous_mutation;
use crate::routes::passkeys::issue_session;
use crate::state::AuthState;

#[derive(Deserialize)]
pub(super) struct RedeemBody {
    token: String,
}

pub(super) async fn redeem(
    State(auth): State<AuthState>,
    parts: Parts,
    json: Result<Json<RedeemBody>, JsonRejection>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.invitations.redeem",
        auth.provider = "invitation",
        enduser.id = tracing::field::Empty
    );
    async {
        anonymous_mutation(&auth, &parts.headers)?;
        let body = json
            .map(|Json(v)| v)
            .map_err(|e| AuthRejection::from(ApiError::from(e)))?;
        let invitations = auth.invitations.as_ref().ok_or(AuthError::InvitationGone)?;
        let identity = invitations.redeem(&body.token).await?;
        let max_age = auth.policy().recovery_scope_lifetime;
        let (session, response) = issue_session(
            &auth,
            identity,
            "invitation",
            SessionScope::CredentialManagement,
            max_age,
        )
        .await?;
        span.record("enduser.id", tracing::field::display(&session.user_id));
        tracing::info!(target: "mbr_auth", user = %session.user_id, "invitation redeemed");
        Ok(response)
    }
    .instrument(span.clone())
    .await
}
