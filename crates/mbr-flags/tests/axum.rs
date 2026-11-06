//! Extractor and layer (feature `axum`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;

use axum::Router;
use axum::extract::{FromRef, State};
use axum::routing::get;
use mbr_flags::axum::{Flags, FlagsLayer, FlagsSnapshot};
use mbr_flags::{FlagStore, MemSource};
use mbr_testkit_http::{get_bytes, oneshot, request};
use support::TestFlags;

#[derive(Clone)]
struct AppState {
    flags: Arc<FlagStore<TestFlags>>,
    mem: MemSource,
}

impl FromRef<AppState> for Arc<FlagStore<TestFlags>> {
    fn from_ref(s: &AppState) -> Self {
        Self::clone(&s.flags)
    }
}

async fn state() -> AppState {
    let mem = MemSource::new();
    mem.set("greeting", "before");
    let flags = FlagStore::<TestFlags>::builder()
        .source(mem.clone())
        .finish()
        .await
        .unwrap();
    AppState { flags, mem }
}

#[tokio::test]
async fn extractor_reads_the_store() {
    let st = state().await;
    let app = Router::new()
        .route(
            "/",
            get(|Flags(f): Flags<TestFlags>| async move { f.greeting.clone() }),
        )
        .with_state(st);
    let (status, _, body) = get_bytes(&app, "/").await;
    assert_eq!(status, 200);
    assert_eq!(&body[..], b"before");
}

/// The layer snapshots at request start; a reload mid-request does not change what the
/// handler (or anything after the layer) sees.
#[tokio::test]
async fn layer_snapshot_is_stable_for_the_request() {
    let st = state().await;
    let app = Router::new()
        .route(
            "/",
            get(
                |State(st): State<AppState>, req: axum::extract::Request| async move {
                    let from_layer = req
                        .extensions()
                        .get::<FlagsSnapshot<TestFlags>>()
                        .unwrap()
                        .clone();
                    st.mem.set("greeting", "after");
                    st.flags.reload().await.unwrap();
                    let (mut parts, _) = req.into_parts();
                    let Flags(f) = <Flags<TestFlags> as axum::extract::FromRequestParts<
                        AppState,
                    >>::from_request_parts(&mut parts, &st)
                    .await
                    .unwrap();
                    assert!(Arc::ptr_eq(&f, &from_layer.0));
                    assert_eq!(st.flags.snapshot().greeting, "after");
                    f.greeting.clone()
                },
            ),
        )
        .layer(FlagsLayer::new(Arc::clone(&st.flags)))
        .with_state(st);
    let (status, _, body) = get_bytes(&app, "/").await;
    assert_eq!(status, 200);
    assert_eq!(&body[..], b"before");
}

#[tokio::test]
async fn snapshot_extractor_without_layer_is_500() {
    let app: Router = Router::new().route(
        "/",
        get(|FlagsSnapshot(f): FlagsSnapshot<TestFlags>| async move { f.greeting.clone() }),
    );
    let res = oneshot(
        &app,
        request("GET", "/").body(axum::body::Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(res.status(), 500);
    assert_eq!(&res.body()[..], b"internal error");
}
