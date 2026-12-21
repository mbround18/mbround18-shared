#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The OAuth router and the bearer, optional-bearer and scope layers over HTTP.

mod common;

use axum::Router;
use axum::body::Body;
use axum::routing::get;
use common::*;
use mbr_auth_core::pkce::Verifier;
use mbr_auth_server::{AuthorizationServer, Decision, GrantIdentity};
use mbr_testkit::FakeRandom;
use mbr_testkit_http::{request, send_raw};
use serde_json::Value;

fn app(authz: &AuthorizationServer) -> Router {
    let api = Router::new()
        .route(
            "/mcp/write",
            get(|who: GrantIdentity| async move { who.subject }),
        )
        .route_layer(authz.require_scope("lore:write"))
        .route(
            "/mcp/me",
            get(|who: GrantIdentity| async move { format!("{} {}", who.subject, who.scopes) }),
        )
        .layer(authz.bearer(&resource()));
    let open = Router::new()
        .route(
            "/mcp/maybe",
            get(|who: Option<GrantIdentity>| async move {
                who.map_or_else(|| "anon".to_owned(), |w| w.subject)
            }),
        )
        .layer(authz.optional_bearer(&resource()));
    authz.router().merge(api).merge(open)
}

fn form(path: &str, body: &str) -> axum::http::Request<Body> {
    request("POST", path)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

fn get_req(path: &str, bearer: Option<&str>) -> axum::http::Request<Body> {
    let mut b = request("GET", path);
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    b.body(Body::empty()).unwrap()
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Register, authorize, approve and exchange over HTTP; returns the token JSON.
async fn login(authz: &AuthorizationServer, app: &Router, scope: &str) -> Value {
    let reg = request("POST", "/oauth/register")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({ "redirect_uris": [REDIRECT], "client_name": "HTTP client" })
                .to_string(),
        ))
        .unwrap();
    let (status, headers, body) = send_raw(app, reg).await;
    assert_eq!(status, 201);
    assert_eq!(headers["cache-control"], "no-store");
    let client: Value = serde_json::from_slice(&body).unwrap();
    let client_id = client["client_id"].as_str().unwrap().to_owned();
    assert_eq!(client["token_endpoint_auth_method"], "none");

    let verifier = Verifier::new(&FakeRandom::from_seed(9));
    let path = format!(
        "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri={}&scope={}&state=s1&code_challenge={}&code_challenge_method=S256&resource={}",
        enc(REDIRECT),
        enc(scope),
        verifier.challenge().as_str(),
        enc(RESOURCE)
    );
    let (status, headers, _) = send_raw(app, get_req(&path, None)).await;
    assert_eq!(status, 303);
    let consent = url::Url::parse(headers["location"].to_str().unwrap()).unwrap();
    let req = query(&consent, "req").unwrap();
    let back = authz
        .decide(&req, Decision::approve("alice"))
        .await
        .unwrap();
    let code = query(&back, "code").unwrap();

    let body = format!(
        "grant_type=authorization_code&client_id={client_id}&code={}&redirect_uri={}&code_verifier={}&resource={}",
        enc(&code),
        enc(REDIRECT),
        verifier.expose(),
        enc(RESOURCE)
    );
    let (status, headers, body) = send_raw(app, form("/oauth/token", &body)).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["access-control-allow-origin"], "*");
    let mut tokens: Value = serde_json::from_slice(&body).unwrap();
    tokens["client_id"] = client_id.into();
    tokens
}

#[tokio::test]
async fn full_flow_over_http() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let tokens = login(&authz, &app, "lore:read").await;
    assert_eq!(tokens["token_type"], "Bearer");
    let access = tokens["access_token"].as_str().unwrap();

    let (status, _, body) = send_raw(&app, get_req("/mcp/me", Some(access))).await;
    assert_eq!(status, 200);
    assert_eq!(body, "alice lore:read");

    let refresh = format!(
        "grant_type=refresh_token&client_id={}&refresh_token={}",
        tokens["client_id"].as_str().unwrap(),
        tokens["refresh_token"].as_str().unwrap()
    );
    let (status, _, _) = send_raw(&app, form("/oauth/token", &refresh)).await;
    assert_eq!(status, 200);
    let (status, _, body) = send_raw(&app, form("/oauth/token", &refresh)).await;
    assert_eq!(status, 400, "reuse");
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["error"],
        "invalid_grant"
    );
}

#[tokio::test]
async fn bearer_challenges() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let (status, headers, _) = send_raw(&app, get_req("/mcp/me", None)).await;
    assert_eq!(status, 401);
    assert_eq!(
        headers["www-authenticate"],
        "Bearer scope=\"lore:read\", resource_metadata=\"https://svc.test/.well-known/oauth-protected-resource/mcp\""
    );
    let (status, headers, _) = send_raw(&app, get_req("/mcp/me", Some("mat_bogus"))).await;
    assert_eq!(status, 401);
    assert!(
        headers["www-authenticate"]
            .to_str()
            .unwrap()
            .starts_with("Bearer error=\"invalid_token\"")
    );
    let (status, _, _) = send_raw(&app, get_req("/mcp/me?access_token=mat_x", None)).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn scope_layer_and_optional_bearer() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let tokens = login(&authz, &app, "lore:read").await;
    let access = tokens["access_token"].as_str().unwrap();
    let (status, headers, _) = send_raw(&app, get_req("/mcp/write", Some(access))).await;
    assert_eq!(status, 403);
    assert_eq!(
        headers["www-authenticate"],
        "Bearer error=\"insufficient_scope\", scope=\"lore:read lore:write\", resource_metadata=\"https://svc.test/.well-known/oauth-protected-resource/mcp\""
    );
    let (_, _, body) = send_raw(&app, get_req("/mcp/maybe", None)).await;
    assert_eq!(body, "anon");
    let (_, _, body) = send_raw(&app, get_req("/mcp/maybe", Some(access))).await;
    assert_eq!(body, "alice");
    let (status, _, _) = send_raw(&app, get_req("/mcp/maybe", Some("mat_bogus"))).await;
    assert_eq!(status, 401, "a sent token must be valid");

    let admin = login(&authz, &app, "admin").await;
    let (status, _, body) = send_raw(
        &app,
        get_req("/mcp/write", Some(admin["access_token"].as_str().unwrap())),
    )
    .await;
    assert_eq!(
        (status.as_u16(), &body[..]),
        (200, &b"alice"[..]),
        "admin includes lore:write"
    );
}

#[tokio::test]
async fn metadata_routes_and_cors() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    for path in [
        "/.well-known/oauth-authorization-server",
        "/.well-known/openid-configuration",
    ] {
        let (status, headers, body) = send_raw(&app, get_req(path, None)).await;
        assert_eq!(status, 200, "{path}");
        assert_eq!(headers["access-control-allow-origin"], "*");
        let doc: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(doc["token_endpoint"], "https://svc.test/oauth/token");
    }
    let (status, _, body) = send_raw(
        &app,
        get_req("/.well-known/oauth-protected-resource/mcp", None),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["resource"],
        RESOURCE
    );
    let (status, _, _) = send_raw(
        &app,
        get_req("/.well-known/oauth-protected-resource/nope", None),
    )
    .await;
    assert_eq!(status, 404);
    let pre = request("OPTIONS", "/oauth/token")
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = send_raw(&app, pre).await;
    assert_eq!(status, 204);
    assert!(
        headers["access-control-allow-headers"]
            .to_str()
            .unwrap()
            .contains("authorization")
    );
}

#[tokio::test]
async fn token_and_revoke_errors() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let (status, _, body) = send_raw(
        &app,
        form("/oauth/token", "grant_type=password&client_id=x"),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["error"],
        "unsupported_grant_type"
    );
    let (status, _, body) = send_raw(
        &app,
        form("/oauth/token", "grant_type=refresh_token&grant_type=x"),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["error"],
        "invalid_request"
    );
    let (status, _, _) = send_raw(&app, form("/oauth/revoke", "token=mat_unknown")).await;
    assert_eq!(status, 200, "unknown tokens get the same answer");
    let (status, _, _) = send_raw(&app, form("/oauth/revoke", "")).await;
    assert_eq!(status, 400);

    let tokens = login(&authz, &app, "lore:read").await;
    let access = tokens["access_token"].as_str().unwrap();
    let (status, _, _) = send_raw(&app, form("/oauth/revoke", &format!("token={access}"))).await;
    assert_eq!(status, 200);
    let (status, _, _) = send_raw(&app, get_req("/mcp/me", Some(access))).await;
    assert_eq!(status, 401, "revoked at once");
}

#[tokio::test]
async fn untrusted_authorize_is_a_plain_400() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let (status, headers, body) = send_raw(
        &app,
        get_req(
            "/oauth/authorize?client_id=nobody&redirect_uri=https%3A%2F%2Fevil.test%2F",
            None,
        ),
    )
    .await;
    assert_eq!(status, 400);
    assert!(headers.get("location").is_none());
    assert!(String::from_utf8_lossy(&body).contains("can't be completed"));
}
