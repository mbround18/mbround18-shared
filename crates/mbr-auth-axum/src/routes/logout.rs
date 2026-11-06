//! `POST /logout`: end the session, clear the cookies, bounce to the provider's end-session
//! endpoint or the configured landing path.

use axum::extract::State;
use axum::response::Response;
use http::header::SET_COOKIE;
use http::request::Parts;
use mbr_auth_core::csrf::check_mutation;
use mbr_auth_core::{AuthError, EndReason, VerifiedIdentity};
use secrecy::SecretString;
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::extract::require_session;
use crate::layers::request_parts;
use crate::routes::see_other;
use crate::state::AuthState;

pub(super) async fn logout(
    State(auth): State<AuthState>,
    mut parts: Parts,
) -> Result<Response, AuthRejection> {
    let provider_name = auth.provider.as_ref().map_or("none", |p| p.name());
    let span = tracing::info_span!(
        "auth.logout",
        auth.provider = provider_name,
        enduser.id = tracing::field::Empty
    );
    logout_inner(&auth, &mut parts, &span)
        .instrument(span.clone())
        .await
}

async fn logout_inner(
    auth: &AuthState,
    parts: &mut Parts,
    span: &tracing::Span,
) -> Result<Response, AuthRejection> {
    let session = require_session(auth, parts)
        .await
        .map_err(|r| r.clearing(&auth.cookies))?;
    span.record("enduser.id", tracing::field::display(&session.user_id));
    let csrf = session.csrf_token();
    if let Err(reason) = check_mutation(&request_parts(&parts.headers), &csrf, &auth.csrf) {
        return Err(AuthError::CsrfRejected(reason).into());
    }
    auth.sessions
        .end(&session.token_hash, EndReason::Logout)
        .await?;
    let post_logout = auth.post_logout_url();
    let target = auth
        .provider
        .as_ref()
        .filter(|p| p.name() == session.provider)
        .and_then(|p| {
            let verified = VerifiedIdentity {
                identity: session.identity.clone(),
                id_token: None,
                access_token: SecretString::from(String::new()),
                refresh_token: session.refresh_token.clone(),
                expires_at: None,
            };
            p.end_session(&verified, &post_logout)
        })
        .map_or_else(
            || auth.routes.post_logout_redirect.clone(),
            |u| u.to_string(),
        );
    let mut response = see_other(&target);
    let headers = response.headers_mut();
    headers.append(SET_COOKIE, auth.cookies.clear_session());
    headers.append(SET_COOKIE, auth.cookies.clear_csrf());
    tracing::info!(target: "mbr_auth", user = %session.user_id, "logged out");
    Ok(response)
}
