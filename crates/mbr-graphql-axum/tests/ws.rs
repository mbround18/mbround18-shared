//! WebSocket subscriptions: protocol negotiation, `connection_init` hook, 4403 (US2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use async_graphql::Data;
use futures::{SinkExt as _, StreamExt as _};
use mbr_graphql_axum::{ConnectionInitError, GraphqlApp};
use mbr_testkit_http::{ServerHandle, spawn};
use serde_json::{Value, json};
use support::{PrincipalContext, TestPrincipal, inject, schema};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn hook(payload: Value) -> Result<Data, ConnectionInitError> {
    match payload.get("token").and_then(Value::as_str) {
        Some("good") => {
            let mut data = Data::default();
            data.insert(TestPrincipal("hook-user".to_owned()));
            Ok(data)
        }
        Some("plain") | None => Ok(Data::default()),
        _ => Err(ConnectionInitError::forbidden("bad token")),
    }
}

async fn server() -> ServerHandle {
    let router = GraphqlApp::builder(schema())
        .request_context(PrincipalContext)
        .on_connection_init(hook)
        .finish()
        .unwrap()
        .router();
    spawn(inject(router, Some("ws-req"), Some("alice"))).await
}

async fn connect(srv: &ServerHandle, protocol: &str) -> (Ws, Option<String>) {
    let url = srv.url("/graphql").replacen("http", "ws", 1);
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert("sec-websocket-protocol", protocol.parse().unwrap());
    let (ws, resp) = tokio_tungstenite::connect_async(req).await.unwrap();
    let echoed = resp
        .headers()
        .get("sec-websocket-protocol")
        .map(|v| v.to_str().unwrap().to_owned());
    (ws, echoed)
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn next(ws: &mut Ws) -> Message {
    tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("timed out")
        .expect("stream ended")
        .unwrap()
}

async fn next_json(ws: &mut Ws) -> Value {
    loop {
        match next(ws).await {
            Message::Text(t) => return serde_json::from_str(&t).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("expected text, got {other:?}"),
        }
    }
}

/// Read until a close frame; returns its code and reason.
async fn close_frame(ws: &mut Ws) -> (u16, String) {
    loop {
        match next(ws).await {
            Message::Close(Some(f)) => return (f.code.into(), f.reason.to_string()),
            Message::Close(None) => panic!("close without frame"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn transport_ws_streams_a_subscription() {
    let srv = server().await;
    let (mut ws, echoed) = connect(&srv, "graphql-transport-ws").await;
    assert_eq!(echoed.as_deref(), Some("graphql-transport-ws"));
    send(
        &mut ws,
        json!({"type": "connection_init", "payload": {"token": "plain"}}),
    )
    .await;
    assert_eq!(next_json(&mut ws).await["type"], "connection_ack");
    send(&mut ws, json!({"id": "1", "type": "subscribe", "payload": {"query": "subscription { ticks(n: 3) }"}})).await;
    for i in 1..=3 {
        let m = next_json(&mut ws).await;
        assert_eq!(m["type"], "next", "{m}");
        assert_eq!(m["payload"]["data"]["ticks"], i);
    }
    assert_eq!(next_json(&mut ws).await["type"], "complete");
    srv.shutdown().await;
}

#[tokio::test]
async fn legacy_graphql_ws_streams_a_subscription() {
    let srv = server().await;
    let (mut ws, echoed) = connect(&srv, "graphql-ws").await;
    assert_eq!(echoed.as_deref(), Some("graphql-ws"));
    send(&mut ws, json!({"type": "connection_init", "payload": {}})).await;
    assert_eq!(next_json(&mut ws).await["type"], "connection_ack");
    send(
        &mut ws,
        json!({"id": "1", "type": "start", "payload": {"query": "subscription { ticks(n: 2) }"}}),
    )
    .await;
    for i in 1..=2 {
        let m = next_json(&mut ws).await;
        assert_eq!(m["type"], "data", "{m}");
        assert_eq!(m["payload"]["data"]["ticks"], i);
    }
    assert_eq!(next_json(&mut ws).await["type"], "complete");
    srv.shutdown().await;
}

#[tokio::test]
async fn missing_or_unknown_protocol_is_400() {
    let srv = server().await;
    for proto in [None, Some("chat")] {
        let url = srv.url("/graphql").replacen("http", "ws", 1);
        let mut req = url.into_client_request().unwrap();
        if let Some(p) = proto {
            req.headers_mut()
                .insert("sec-websocket-protocol", p.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(req).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                assert_eq!(resp.status(), 400);
            }
            other => panic!("expected 400, got {:?}", other.map(|(_, r)| r.status())),
        }
    }
    srv.shutdown().await;
}

#[tokio::test]
async fn rejected_init_closes_with_4403() {
    let srv = server().await;
    for proto in ["graphql-transport-ws", "graphql-ws"] {
        let (mut ws, _) = connect(&srv, proto).await;
        send(
            &mut ws,
            json!({"type": "connection_init", "payload": {"token": "bad"}}),
        )
        .await;
        assert_eq!(
            close_frame(&mut ws).await,
            (4403, "bad token".to_owned()),
            "{proto}"
        );
    }
    srv.shutdown().await;
}

#[tokio::test]
async fn hook_data_wins_over_request_context() {
    let srv = server().await;
    for (token, expected) in [
        ("good", "hook-user cache=true"),
        ("plain", "alice cache=true"),
    ] {
        let (mut ws, _) = connect(&srv, "graphql-transport-ws").await;
        send(
            &mut ws,
            json!({"type": "connection_init", "payload": {"token": token}}),
        )
        .await;
        assert_eq!(next_json(&mut ws).await["type"], "connection_ack");
        send(&mut ws, json!({"id": "1", "type": "subscribe", "payload": {"query": "subscription { whoami }"}})).await;
        let m = next_json(&mut ws).await;
        assert_eq!(m["payload"]["data"]["whoami"], expected, "{m}");
    }
    srv.shutdown().await;
}

#[tokio::test]
async fn subscription_errors_are_classified() {
    let srv = server().await;
    let (mut ws, _) = connect(&srv, "graphql-transport-ws").await;
    send(&mut ws, json!({"type": "connection_init"})).await;
    assert_eq!(next_json(&mut ws).await["type"], "connection_ack");
    send(
        &mut ws,
        json!({"id": "1", "type": "subscribe", "payload": {"query": "subscription { nope }"}}),
    )
    .await;
    let m = next_json(&mut ws).await;
    let code = m["payload"]["errors"][0]["extensions"]["code"]
        .as_str()
        .or_else(|| m["payload"][0]["extensions"]["code"].as_str());
    assert_eq!(code, Some("BAD_REQUEST"), "{m}");
    srv.shutdown().await;
}
