//! `GET <path>` without an upgrade: `GraphiQL`, when enabled.

use async_graphql::http::GraphiQLSource;
use axum::response::Html;
use http::header;
use http::request::Parts;

/// `GraphiQL` wired to `path` and to `ws(s)://<Host><path>` for subscriptions.
pub(crate) fn page(path: &str, parts: &Parts) -> Html<String> {
    let host = parts
        .headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| parts.uri.authority().map(http::uri::Authority::as_str))
        .unwrap_or("localhost");
    let secure = parts.uri.scheme_str() == Some("https")
        || parts
            .headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("https"));
    let scheme = if secure { "wss" } else { "ws" };
    let ws = format!("{scheme}://{host}{path}");
    Html(
        GraphiQLSource::build()
            .endpoint(path)
            .subscription_endpoint(&ws)
            .finish(),
    )
}
