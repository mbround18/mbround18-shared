//! SC-005: the `http-mount` example's router on a real socket via `mbr_server::spawn_with`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

#[path = "../examples/http-mount/app.rs"]
mod app;

use mbr_server::{HealthRoutes, SPAWN_DRAIN_TIMEOUT, ServeOptions};
use secrecy::SecretString;
use serde_json::{Value, json};

const TOKEN: &str = "example-token";

fn response(body: &str) -> Value {
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("result").is_some())
        .unwrap_or_else(|| panic!("no JSON-RPC result in {body}"))
}

#[tokio::test]
async fn example_serves_two_servers_behind_a_bearer() {
    let router = app::mcp_router(SecretString::from(TOKEN)).unwrap();
    let opts = ServeOptions::default()
        .drain_timeout(SPAWN_DRAIN_TIMEOUT)
        .health(HealthRoutes::new(mbr_health::HealthChecks::new()));
    let server = mbr_server::spawn_with(router, opts).await.unwrap();
    let client = reqwest::Client::new();
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "example-test", "version": "0.0.0"}
        }
    });
    let post = |path: &str, bearer: Option<&str>| {
        let mut req = client
            .post(server.url(path))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(init.to_string());
        if let Some(t) = bearer {
            req = req.bearer_auth(t);
        }
        req.send()
    };

    for (path, name) in [("/mcp/a", "minimal-a"), ("/mcp/b", "minimal-b")] {
        let res = post(path, Some(TOKEN)).await.unwrap();
        assert_eq!(res.status(), 200, "{path}");
        let v = response(&res.text().await.unwrap());
        assert_eq!(v["result"]["serverInfo"]["name"], name);
    }

    let res = post("/mcp/a", None).await.unwrap();
    assert_eq!(res.status(), 401);
    assert_eq!(res.headers()["www-authenticate"], r#"Bearer realm="mcp""#);
    assert_eq!(post("/mcp/b", Some("wrong")).await.unwrap().status(), 401);

    let health = client.get(server.url("/healthz")).send().await.unwrap();
    assert_eq!(health.status(), 200);

    server.shutdown().await.unwrap();
}
