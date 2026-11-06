//! `/login`, `/callback`, `/logout`, `/me`. Mount with `Router::nest(routes.prefix, routes(state))`.

mod callback;
mod login;
mod logout;
mod me;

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
    Router::new()
        .route("/login", get(login::login))
        .route("/callback", get(callback::callback))
        .route("/logout", post(logout::logout))
        .route("/me", get(me::me))
        .layer(axum::middleware::map_response(apply_no_store))
        .with_state(state)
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
