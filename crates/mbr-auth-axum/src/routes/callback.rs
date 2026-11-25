//! `GET /callback?code&state` (or `?error&state`): finish the login and set the cookies.

use axum::extract::{RawQuery, State};
use axum::response::Response;
use http::header::SET_COOKIE;
use mbr_auth_core::{
    AuthError, ChallengeKind, ChallengeStore as _, PendingLogin, SessionScope, UserDirectory as _,
};
use mbr_errors::ApiError;
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::{first, query_pairs, see_other};
use crate::state::AuthState;

pub(super) async fn callback(
    State(auth): State<AuthState>,
    RawQuery(query): RawQuery,
) -> Result<Response, AuthRejection> {
    let provider_name = auth.providers.single().map_or("none", |(id, _)| id);
    let span = tracing::info_span!(
        "auth.callback",
        auth.provider = provider_name,
        enduser.id = tracing::field::Empty
    );
    callback_inner(&auth, query.as_deref(), &span)
        .instrument(span.clone())
        .await
}

async fn callback_inner(
    auth: &AuthState,
    query: Option<&str>,
    span: &tracing::Span,
) -> Result<Response, AuthRejection> {
    let Some((id, provider)) = auth.providers.single() else {
        return Err(AuthRejection::provider_unavailable());
    };
    let pairs = query_pairs(query);
    let Some(state) = first(&pairs, "state") else {
        return Err(AuthError::InvalidState.into());
    };
    let now = auth.clock.now();
    let challenge = auth
        .challenges
        .take(state, ChallengeKind::OidcLogin, now)
        .await
        .map_err(AuthError::from)?;
    let Some(challenge) = challenge else {
        return Err(AuthError::InvalidState.into());
    };
    if let Some(error) = first(&pairs, "error") {
        tracing::info!(
            target: "mbr_auth",
            error = %error,
            description = first(&pairs, "error_description").unwrap_or(""),
            "identity provider denied the login"
        );
        return Err(ApiError::bad_request("login_denied", error.to_owned()).into());
    }
    let pending: PendingLogin = serde_json::from_value(challenge.payload)
        .map_err(|_| AuthRejection::from(AuthError::InvalidState))?;
    let Some(code) = first(&pairs, "code") else {
        return Err(AuthError::InvalidState.into());
    };
    let verified = provider.exchange(code, &pending).await?;
    span.record(
        "enduser.id",
        tracing::field::display(verified.identity.user_id()),
    );
    auth.users
        .upsert(&verified.identity)
        .await
        .map_err(AuthError::from)?;
    let (token, session) = auth
        .sessions
        .issue(verified, id, SessionScope::Full)
        .await?;
    let max_age = auth.policy().absolute;
    let mut response = see_other(&pending.return_to);
    let headers = response.headers_mut();
    headers.append(SET_COOKIE, auth.cookies.set_session(&token, max_age));
    headers.append(
        SET_COOKIE,
        auth.cookies.set_csrf(&session.csrf_token(), max_age),
    );
    tracing::info!(target: "mbr_auth", user = %session.user_id, "login completed");
    Ok(response)
}
