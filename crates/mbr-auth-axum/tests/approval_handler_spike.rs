//! 016 T037 spike: the `Handler` impl `#[require_approval]` generates, written by hand, to pin
//! the expansion shape against axum 0.8 (research R13). The wrapper runs a check before the
//! inner handler's extractors, and still routes with a plain `post(name)`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::pin::Pin;

use axum::Json;
use axum::Router;
use axum::extract::{FromRef, FromRequest, FromRequestParts, Request, State};
use axum::handler::Handler;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use http::StatusCode;
use mbr_testkit_http::oneshot;
use serde_json::{Value, json};

#[derive(Clone)]
struct Gate(&'static str);

#[derive(Clone)]
struct AppState {
    gate: Gate,
    name: &'static str,
}

impl FromRef<AppState> for Gate {
    fn from_ref(s: &AppState) -> Self {
        s.gate.clone()
    }
}

// What the user wrote, renamed by the macro.
async fn __mbr_approval_deploy(State(s): State<AppState>, Json(body): Json<Value>) -> Json<Value> {
    Json(json!({"by": s.name, "got": body}))
}

// What the macro emits in its place.
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
struct deploy;

impl<__M, __S> Handler<(__M, State<AppState>, Json<Value>), __S> for deploy
where
    State<AppState>: FromRequestParts<__S> + Send,
    Json<Value>: FromRequest<__S, __M> + Send,
    Gate: FromRef<__S>,
    __S: Clone + Send + Sync + 'static,
    __M: Send + 'static,
{
    type Future = Pin<Box<dyn Future<Output = Response> + Send>>;

    fn call(self, req: Request, state: __S) -> Self::Future {
        Box::pin(async move {
            let gate = Gate::from_ref(&state);
            if req.headers().get(gate.0).is_none() {
                return (StatusCode::FORBIDDEN, "approval_required").into_response();
            }
            Handler::<(__M, State<AppState>, Json<Value>), __S>::call(
                __mbr_approval_deploy,
                req,
                state,
            )
            .await
        })
    }
}

// Zero-argument handlers use `((),)`.
async fn __mbr_approval_ping() -> &'static str {
    "pong"
}

#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
struct ping;

impl<__S> Handler<((),), __S> for ping
where
    Gate: FromRef<__S>,
    __S: Clone + Send + Sync + 'static,
{
    type Future = Pin<Box<dyn Future<Output = Response> + Send>>;

    fn call(self, req: Request, state: __S) -> Self::Future {
        Box::pin(async move {
            let gate = Gate::from_ref(&state);
            if req.headers().get(gate.0).is_none() {
                return StatusCode::FORBIDDEN.into_response();
            }
            Handler::<((),), __S>::call(__mbr_approval_ping, req, state).await
        })
    }
}

fn app() -> Router {
    Router::new()
        .route("/deploy", post(deploy))
        .route("/ping", post(ping))
        .with_state(AppState {
            gate: Gate("x-auth-approval"),
            name: "svc",
        })
}

fn req(path: &str, approved: bool) -> Request {
    let mut b = http::Request::post(path).header("content-type", "application/json");
    if approved {
        b = b.header("x-auth-approval", "ok");
    }
    b.body(axum::body::Body::from(r#"{"v":1}"#)).unwrap()
}

#[tokio::test]
async fn wrapper_checks_first_then_delegates_with_the_body_intact() {
    let denied = oneshot(&app(), req("/deploy", false)).await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let ok = oneshot(&app(), req("/deploy", true)).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(ok.body()).unwrap();
    assert_eq!(body, json!({"by": "svc", "got": {"v": 1}}));

    assert_eq!(
        oneshot(&app(), req("/ping", false)).await.status(),
        StatusCode::FORBIDDEN
    );
    let pong = oneshot(&app(), req("/ping", true)).await;
    assert_eq!(pong.body().as_ref(), b"pong");
}
