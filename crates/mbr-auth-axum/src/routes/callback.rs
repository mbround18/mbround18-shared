//! `GET /callback?code&state` (or `?error&state`): finish the login and set the cookies.

use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use http::header::SET_COOKIE;
use mbr_auth_core::{
    AuthError, ChallengeKind, ChallengeStore as _, PendingLogin, SessionScope, SharedProvider,
    UserDirectory as _,
};
use mbr_errors::ApiError;
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::{first, query_pairs, see_other};
use crate::state::AuthState;

/// `<prefix>/callback`: the single registered provider.
pub(super) async fn callback(
    State(auth): State<AuthState>,
    RawQuery(query): RawQuery,
) -> Result<Response, AuthRejection> {
    let (id, provider) = super::single_provider(&auth)?;
    run(&auth, id, provider, query.as_deref()).await
}

/// `<prefix>/{id}/callback`.
pub(super) async fn callback_for(
    State(auth): State<AuthState>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Response, AuthRejection> {
    let provider = super::provider_by_id(&auth, &id)?;
    run(&auth, &id, provider, query.as_deref()).await
}

async fn run(
    auth: &AuthState,
    id: &str,
    provider: &SharedProvider,
    query: Option<&str>,
) -> Result<Response, AuthRejection> {
    let span = tracing::info_span!(
        "auth.callback",
        auth.provider = %id,
        enduser.id = tracing::field::Empty
    );
    let result = callback_inner(auth, id, provider, query, &span)
        .instrument(span.clone())
        .await;
    crate::metrics::login(id, if result.is_ok() { "success" } else { "failure" });
    result
}

async fn callback_inner(
    auth: &AuthState,
    id: &str,
    provider: &SharedProvider,
    query: Option<&str>,
    span: &tracing::Span,
) -> Result<Response, AuthRejection> {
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
    // A login started for one provider must finish at that provider's callback. Logins started
    // before 016 carry no id and are accepted only where a single provider is registered.
    let bound = pending.provider.as_deref().map_or_else(
        || auth.providers.single().is_some_and(|(only, _)| only == id),
        |issued_for| issued_for == id,
    );
    if !bound {
        tracing::info!(
            target: "mbr_auth",
            issued_for = pending.provider.as_deref().unwrap_or("-"),
            "callback state was issued for another provider"
        );
        return Err(AuthError::InvalidState.into());
    }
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
