//! T032: the HTTP contract (contracts/resumable-http.md) through `tower::ServiceExt::oneshot`.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod support;

use axum::Router;
use axum::body::Body;
use http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt as _;
use mbr_errors::ApiError;
use mbr_offline::{crc32, crc32_hex};
use mbr_resumable::{MemStore, RouterOptions, Uploads, router, router_with};
use serde_json::{Value, json};
use support::{MIB, chunk, file_bytes, uploads};
use tower::ServiceExt as _;

struct Reply {
    status: StatusCode,
    content_type: String,
    body: Value,
}

async fn call(app: &Router, req: Request<Body>) -> Reply {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Reply {
        status,
        content_type,
        body,
    }
}

fn start(body: &Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

fn complete(id: &str) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(format!("/{id}/complete"))
        .body(Body::empty())
        .unwrap()
}

fn put(id: &str, n: &str, bytes: Vec<u8>, crc: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method(Method::PUT)
        .uri(format!("/{id}/chunks/{n}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, bytes.len());
    if let Some(crc) = crc {
        b = b.header("x-crc32", crc);
    }
    b.body(Body::from(bytes)).unwrap()
}

fn put_ok(id: &str, n: u32, bytes: &[u8]) -> Request<Body> {
    put(
        id,
        &n.to_string(),
        bytes.to_vec(),
        Some(&crc32_hex(crc32(bytes))),
    )
}

fn assert_problem(r: &Reply, status: StatusCode) {
    assert_eq!(r.status, status, "{:?}", r.body);
    assert_eq!(r.content_type, "application/problem+json");
    assert_eq!(r.body["status"], status.as_u16());
    assert!(
        r.body["code"].is_string() && r.body["detail"].is_string(),
        "{:?}",
        r.body
    );
}

fn new_upload(size: u64) -> Value {
    json!({ "scope": "sema-2026", "name": "IMG_0042.jpg", "size": size, "modified": 1_700_000_000_000_i64 })
}

#[tokio::test]
async fn start_status_chunks_complete_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let u = uploads(dir.path(), store.clone());
    let app = router(u.clone());
    let file = file_bytes(2 * MIB + 3, 1);

    let r = call(&app, start(&new_upload(file.len() as u64))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.content_type.starts_with("application/json"));
    let id = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 24);
    let keys: Vec<&str> = r
        .body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "chunkSize",
            "chunks",
            "error",
            "id",
            "key",
            "received",
            "size",
            "skipped",
            "state",
            "storedKey"
        ]
    );
    assert_eq!(r.body["key"], "sema-2026/IMG_0042.jpg");
    assert_eq!(r.body["storedKey"], "sema-2026/IMG_0042.jpg");
    assert_eq!(r.body["chunkSize"], 1 << 20);
    assert_eq!(r.body["chunks"], 3);
    assert_eq!(r.body["state"], "receiving");
    assert_eq!(r.body["error"], Value::Null);
    assert_eq!(r.body["skipped"], false);
    assert_eq!(r.body["received"], json!([]));

    for n in [2, 0] {
        let r = call(&app, put_ok(&id, n, chunk(&file, MIB, n))).await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }
    // A repeat is a 204 no-op.
    assert_eq!(
        call(&app, put_ok(&id, 2, chunk(&file, MIB, 2)))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let r = call(&app, get(&format!("/{id}"))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["received"], json!([0, 2]));

    let r = call(&app, complete(&id)).await;
    assert_problem(&r, StatusCode::BAD_REQUEST);
    assert_eq!(r.body["detail"], "missing chunks: 1");

    assert_eq!(
        call(&app, put_ok(&id, 1, chunk(&file, MIB, 1)))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let r = call(&app, complete(&id)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body["state"] == "storing" || r.body["state"] == "done",
        "{:?}",
        r.body
    );
    let done = support::settle(&u, &id).await;
    assert_eq!(done.state, mbr_offline::UploadState::Done);
    assert_eq!(store.get("sema-2026/IMG_0042.jpg").unwrap(), file);
    let r = call(&app, get(&format!("/{id}"))).await;
    assert_eq!(r.body["state"], "done");
    assert_eq!(r.body["received"], json!([0, 1, 2]));
}

#[tokio::test]
async fn start_errors() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let app = router(uploads(dir.path(), store.clone()));
    for body in [
        json!({ "scope": "sema-2026", "name": "a/b.jpg", "size": 10, "modified": 1 }),
        json!({ "scope": "../x", "name": "b.jpg", "size": 10, "modified": 1 }),
        json!({ "scope": "sema-2026", "name": "b.jpg", "size": 0, "modified": 1 }),
        json!({ "scope": "sema-2026", "name": "b.jpg", "size": 30_u64 << 30, "modified": 1 }),
        json!({ "scope": "sema-2026", "size": 10 }),
    ] {
        assert_problem(&call(&app, start(&body)).await, StatusCode::BAD_REQUEST);
    }
    let r = call(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/")
            .body(Body::from("{"))
            .unwrap(),
    )
    .await;
    assert!(r.status.is_client_error());
    assert_eq!(r.content_type, "application/problem+json");

    store.fail_sizes(1);
    assert_problem(
        &call(&app, start(&new_upload(10))).await,
        StatusCode::BAD_GATEWAY,
    );
}

#[tokio::test]
async fn unknown_ids_are_404() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(uploads(dir.path(), MemStore::new()));
    let id = "0123456789abcdef01234567";
    assert_problem(
        &call(&app, get(&format!("/{id}"))).await,
        StatusCode::NOT_FOUND,
    );
    assert_problem(&call(&app, get("/not-an-id")).await, StatusCode::NOT_FOUND);
    assert_problem(&call(&app, complete(id)).await, StatusCode::NOT_FOUND);
    assert_problem(
        &call(&app, put_ok(id, 0, b"abc")).await,
        StatusCode::NOT_FOUND,
    );
}

#[tokio::test]
async fn chunk_errors() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(uploads(dir.path(), MemStore::new()));
    let file = file_bytes(MIB + 10, 2);
    let id = call(&app, start(&new_upload(file.len() as u64))).await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c0 = chunk(&file, MIB, 0).to_vec();
    let c1 = chunk(&file, MIB, 1).to_vec();
    let crc0 = crc32_hex(crc32(&c0));

    let cases = [
        put(&id, "2", c1.clone(), Some(&crc32_hex(crc32(&c1)))), // n >= chunks
        put(&id, "1", c0.clone(), Some(&crc0)),                  // wrong length
        put(&id, "0", c0.clone(), Some("00000000")),             // CRC mismatch
        put(&id, "0", c0.clone(), None),                         // missing x-crc32
        put(&id, "0", c0.clone(), Some("xyz")),                  // invalid x-crc32
        put(&id, "0", c0.clone(), Some("1234567")),              // too short
        put(&id, "0", c0.clone(), Some(&format!("{crc0}0"))),    // too long
        put(&id, "-1", c0.clone(), Some(&crc0)),                 // not a chunk number
    ];
    for req in cases {
        assert_problem(&call(&app, req).await, StatusCode::BAD_REQUEST);
    }
    // Upper-case hex is fine.
    let r = call(&app, put(&id, "0", c0.clone(), Some(&crc0.to_uppercase()))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    // Over chunk_size + 64 KiB: 413 before the body is read.
    let big = vec![0u8; (1 << 20) + (64 << 10) + 1];
    let r = call(&app, put(&id, "0", big, Some("00000000"))).await;
    assert_problem(&r, StatusCode::PAYLOAD_TOO_LARGE);
    // At the limit, it is read and refused for its length instead.
    let edge = vec![0u8; (1 << 20) + (64 << 10)];
    let r = call(
        &app,
        put(&id, "0", edge.clone(), Some(&crc32_hex(crc32(&edge)))),
    )
    .await;
    assert_problem(&r, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_body_limit_follows_the_uploads_own_chunk_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let old = Uploads::builder(dir.path(), store.clone())
        .chunk_size(2 << 20)
        .build()
        .unwrap();
    let file = file_bytes(3 * MIB, 6);
    let s = old.start(support::req("v.mp4", 3 * MIB)).await.unwrap();
    // The server now runs at 1 MiB; the 2 MiB upload resumes at its own size.
    let app = router(uploads(dir.path(), store));
    let c0 = chunk(&file, 2 * MIB, 0);
    assert_eq!(
        call(&app, put_ok(&s.id, 0, c0)).await.status,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn authorize_sees_the_scope_and_can_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    let file = file_bytes(10, 1);
    let open = router(u.clone());
    let id = call(&open, start(&new_upload(10))).await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let app = router_with(
        u.clone(),
        RouterOptions::default().authorize(|parts: &http::request::Parts, scope: &str| {
            if scope == "sema-2026" && parts.headers.contains_key("x-allowed") {
                Ok(())
            } else {
                Err(ApiError::forbidden(
                    "upload_scope_forbidden",
                    "not your event",
                ))
            }
        }),
    );
    assert_problem(
        &call(&app, start(&new_upload(10))).await,
        StatusCode::FORBIDDEN,
    );
    assert_problem(
        &call(&app, get(&format!("/{id}"))).await,
        StatusCode::FORBIDDEN,
    );
    assert_problem(
        &call(&app, put_ok(&id, 0, &file)).await,
        StatusCode::FORBIDDEN,
    );
    assert_problem(&call(&app, complete(&id)).await, StatusCode::FORBIDDEN);
    assert_eq!(u.status(&id).await.unwrap().received, Vec::<u32>::new());

    let mut req = start(&new_upload(10));
    req.headers_mut().insert("x-allowed", "1".parse().unwrap());
    assert_eq!(call(&app, req).await.status, StatusCode::OK);
}
