//! HTTP routes. Yours to edit: `mbr sync` never touches this file.

use axum::extract::Query;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;

/// Query string for `GET /api/hello`.
#[derive(Deserialize)]
pub(crate) struct HelloQuery {
    name: Option<String>,
}

/// The API routes, before hardening layers and the health probes are added.
pub(crate) fn api() -> Router {
    Router::new().route("/api/hello", get(hello))
}

#[allow(clippy::unused_async, reason = "axum handlers are async")]
async fn hello(Query(q): Query<HelloQuery>) -> Json<serde_json::Value> {
    let name = q.name.unwrap_or_else(|| "world".to_owned());
    let message = roanoke_core::greet(&name).unwrap_or_else(|e| e.to_string());
    Json(serde_json::json!({ "message": message }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    #[tokio::test]
    async fn hello_answers() {
        let res = super::hello(axum::extract::Query(super::HelloQuery {
            name: Some("test".to_owned()),
        }))
        .await;
        assert_eq!(res.0["message"], "hello, test");
    }
}
