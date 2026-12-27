//! `/login`, `/callback`, `/logout`, `/me` and, with the `passkeys` feature, `/passkeys/*` and
//! `/recovery*`, plus `/invitations/redeem` with invitations. Mount with `Router::nest(routes.prefix, routes(state))`.

mod callback;
#[cfg(feature = "passkeys")]
mod invitations;
mod login;
mod logout;
mod me;
#[cfg(feature = "passkeys")]
mod passkeys;
mod providers;
#[cfg(feature = "passkeys")]
mod recovery;

use axum::Router;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use http::header::LOCATION;
use http::{HeaderValue, StatusCode};

use crate::error::no_store;
use crate::state::AuthState;

/// The browser login routes, relative to the prefix they are nested under.
///
/// Every response carries `Cache-Control: no-store`.
pub fn routes<S>(state: AuthState) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    crate::audit::log_registered();
    let router = Router::new()
        .route("/login", get(login::login))
        .route("/callback", get(callback::callback))
        .route("/providers", get(providers::list))
        .route("/{provider}/login", get(login::login_for))
        .route("/{provider}/callback", get(callback::callback_for))
        .route("/logout", post(logout::logout))
        .route("/me", get(me::me));
    #[cfg(feature = "passkeys")]
    let router = if state.passkeys.is_some() {
        router
            .route("/passkeys/register/start", post(passkeys::register_start))
            .route("/passkeys/register/finish", post(passkeys::register_finish))
            .route("/passkeys/login/start", post(passkeys::login_start))
            .route("/passkeys/login/finish", post(passkeys::login_finish))
            .route("/passkeys", get(passkeys::list))
            .route(
                "/passkeys/{credential_id}",
                axum::routing::patch(passkeys::rename).delete(passkeys::delete),
            )
            .route("/recovery", post(recovery::recover))
            .route("/recovery/regenerate", post(recovery::regenerate))
    } else {
        router
    };
    #[cfg(feature = "passkeys")]
    let router = if state.invitations.is_some() {
        router.route("/invitations/redeem", post(invitations::redeem))
    } else {
        router
    };
    router
        .layer(axum::middleware::map_response(apply_no_store))
        .with_state(state)
}

/// The provider behind the legacy `<prefix>/login` and `<prefix>/callback` routes.
fn single_provider(
    auth: &AuthState,
) -> Result<(&str, &mbr_auth_core::SharedProvider), crate::error::AuthRejection> {
    if let Some(only) = auth.providers.single() {
        return Ok(only);
    }
    if auth.providers.is_empty() {
        return Err(crate::error::AuthRejection::provider_unavailable());
    }
    Err(mbr_errors::ApiError::bad_request(
        "provider_required",
        "several providers are configured: use <prefix>/<provider>/login",
    )
    .into())
}

/// The provider registered as `id`, or 404.
fn provider_by_id<'a>(
    auth: &'a AuthState,
    id: &str,
) -> Result<&'a mbr_auth_core::SharedProvider, crate::error::AuthRejection> {
    auth.providers.get(id).ok_or_else(|| {
        mbr_errors::ApiError::not_found("provider_not_found", "no such login provider").into()
    })
}

/// Resolve the session and run the CSRF decision: the preamble of every in-session mutation.
#[cfg(feature = "passkeys")]
pub(crate) async fn mutation(
    auth: &AuthState,
    parts: &mut http::request::Parts,
) -> Result<std::sync::Arc<mbr_auth_core::Session>, crate::error::AuthRejection> {
    let session = crate::extract::require_session(auth, parts).await?;
    let csrf = session.csrf_token();
    if let Err(reason) = mbr_auth_core::csrf::check_mutation(
        &crate::layers::request_parts(&parts.headers),
        &csrf,
        &auth.csrf,
    ) {
        tracing::debug!(
            target: "mbr_auth",
            user = %session.user_id,
            reason = %reason,
            "mutation rejected by cross-site protection"
        );
        return Err(mbr_auth_core::AuthError::CsrfRejected(reason).into());
    }
    Ok(session)
}

/// The origin-only CSRF decision for mutations that create a session.
#[cfg(feature = "passkeys")]
pub(crate) fn anonymous_mutation(
    auth: &AuthState,
    headers: &http::HeaderMap,
) -> Result<(), crate::error::AuthRejection> {
    mbr_auth_core::csrf::check_anonymous_mutation(
        &crate::layers::request_parts(headers),
        &auth.csrf,
    )
    .map_err(|reason| mbr_auth_core::AuthError::CsrfRejected(reason).into())
}

async fn apply_no_store(response: Response) -> Response {
    no_store(response)
}

/// `303 See Other` to `location`, which is used verbatim (callers pass a sanitised path or a
/// provider URL).
pub(crate) fn see_other(location: &str) -> Response {
    HeaderValue::from_str(location).map_or_else(
        |_| {
            tracing::warn!(target: "mbr_auth", "redirect target is not a valid header value; sending the browser to /");
            Redirect::to("/").into_response()
        },
        |value| (StatusCode::SEE_OTHER, [(LOCATION, value)]).into_response(),
    )
}

/// Decode a query string into `(key, value)` pairs.
pub(crate) fn query_pairs(query: Option<&str>) -> Vec<(String, String)> {
    url::form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}

/// First value of `key` in `pairs`.
pub(crate) fn first<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}
