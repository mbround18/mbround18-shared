//! `/api/uploads` wired over an `FsBlobStore` (spec 014, T039).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use mbr_testkit_http::{request, send_raw};
use serde_json::Value;

#[tokio::test]
async fn an_upload_lands_in_the_blob_store_with_its_crc() {
    let dir = tempfile::tempdir().unwrap();
    let app = example_service::uploads::routes(dir.path()).await.unwrap();
    let bytes = b"hello, resumable".to_vec();
    let crc = mbr_offline::crc32_hex(mbr_offline::crc32(&bytes));

    let start = request("POST", "/api/uploads")
        .header("content-type", "application/json")
        .body(Body::from(format!(
            r#"{{"scope":"event-1","name":"hello.txt","size":{},"modified":1}}"#,
            bytes.len()
        )))
        .unwrap();
    let (status, _, body) = send_raw(&app, start).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let id = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let chunk = request("PUT", &format!("/api/uploads/{id}/chunks/0"))
        .header("x-crc32", &crc)
        .body(Body::from(bytes.clone()))
        .unwrap();
    assert_eq!(send_raw(&app, chunk).await.0, 204);

    let complete = request("POST", &format!("/api/uploads/{id}/complete"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send_raw(&app, complete).await.0, 200);
    let mut state = String::new();
    for _ in 0..100 {
        let get = request("GET", &format!("/api/uploads/{id}"))
            .body(Body::empty())
            .unwrap();
        let (_, _, body) = send_raw(&app, get).await;
        state = serde_json::from_slice::<Value>(&body).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned();
        if state == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(state, "done");

    let check = request("GET", "/api/uploads-crc32?key=event-1/hello.txt")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = send_raw(&app, check).await;
    assert_eq!(status, 200);
    let got: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(got["crc32"], crc);
    assert_eq!(got["size"], bytes.len());
}

#[test]
fn only_chunk_uploads_may_send_binary_bodies_and_all_keep_the_origin_check() {
    use mbr_server_layers::{Decision, OriginContext};
    let policy = example_service::uploads::origin_policy();
    let ctx = OriginContext {
        allowed_origins: Vec::new().into(),
        host: Some("app.test".parse().unwrap()),
    };
    let check = |method: &str, path: &str, origin: &str| {
        let (parts, ()) = http::Request::builder()
            .method(method)
            .uri(path)
            .header("origin", origin)
            .header("content-type", "application/octet-stream")
            .header("content-length", "3")
            .body(())
            .unwrap()
            .into_parts();
        matches!(policy.check(&parts, &ctx), Decision::Allow)
    };
    assert!(check(
        "PUT",
        "/api/uploads/abc/chunks/0",
        "https://app.test"
    ));
    assert!(!check(
        "PUT",
        "/api/uploads/abc/chunks/0",
        "https://evil.test"
    ));
    assert!(!check("POST", "/api/notes", "https://app.test"));
    assert!(!check(
        "POST",
        "/api/uploads/abc/complete",
        "https://app.test"
    ));
}
