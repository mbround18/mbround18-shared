//! T013: the network adapters against wiremock (feature `fetch`).
#![cfg(feature = "fetch")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{At, TODAY, fixture};
use mbr_toolchain::{EndOfLifeFeed, Error, GithubReleasesFeed, ReleaseFeed as _, Tool};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

fn clock() -> Arc<At> {
    Arc::new(At(TODAY.midnight().assume_utc()))
}

#[tokio::test]
async fn endoflife_normalises() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/products/nodejs"))
        .and(header(
            "user-agent",
            concat!("mbr-toolchain/", env!("CARGO_PKG_VERSION")),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("eol-nodejs.json")))
        .mount(&server)
        .await;
    let feed = EndOfLifeFeed::with_base_url(server.uri())
        .unwrap()
        .clock(clock());
    let r = feed.releases(Tool::Node).await.unwrap();
    let json: serde_json::Value = serde_json::from_str(&r.to_json().unwrap()).unwrap();
    assert_eq!(json["tool"], "nodejs");
    assert_eq!(json["fetched"], "2026-11-06");
    let first = &json["lines"][0];
    assert_eq!(first["name"], "26");
    assert_eq!(first["lts"], true);
    assert_eq!(first["lts_from"], "2026-10-28");
    assert_eq!(first["active_until"], "2027-10-27");
    assert_eq!(first["eol"], "2029-04-30");
    assert_eq!(first["latest"], "26.13.0");
    assert!(
        json["lines"][1].get("lts").is_none(),
        "false lts is omitted"
    );
}

#[tokio::test]
async fn github_strips_prefix_and_skips_prereleases() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/kubernetes-sigs/kustomize/releases"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("gh-kustomize.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/getsops/sops/releases"))
        .and(header("authorization", "Bearer t0ken"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("gh-sops.json")))
        .mount(&server)
        .await;
    let feed = GithubReleasesFeed::with_base_url(server.uri())
        .unwrap()
        .clock(clock());
    let r = feed.releases(Tool::Kustomize).await.unwrap();
    assert_eq!(r.tool, "kustomize");
    assert_eq!(r.lines[0].name, "5");
    assert_eq!(r.lines[0].latest.unwrap().to_string(), "5.8.3");

    let feed = feed.token(Some("t0ken".into()));
    assert!(
        !format!("{feed:?}").contains("t0ken"),
        "token is never printed"
    );
    let r = feed.releases(Tool::Sops).await.unwrap();
    assert_eq!(
        r.lines[0].latest.unwrap().to_string(),
        "3.13.3",
        "the rc is skipped"
    );
}

#[tokio::test]
async fn http_errors_are_feed_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let err = EndOfLifeFeed::with_base_url(server.uri())
        .unwrap()
        .releases(Tool::Rustc)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Feed { ref reason, .. } if reason.contains("500")),
        "{err:?}"
    );
    let err = GithubReleasesFeed::with_base_url(server.uri())
        .unwrap()
        .releases(Tool::Nats)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Feed { .. }));
}

#[tokio::test]
async fn unparseable_lines_are_skipped() {
    let body = r#"{"result":{"releases":[
        {"name":"next","isLts":false,"latest":{"name":"x"}},
        {"name":"12","isLts":false,"eolFrom":"2028-01-01","latest":{"name":"12.18.0"}}]}}"#;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/products/pnpm"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    let r = EndOfLifeFeed::with_base_url(server.uri())
        .unwrap()
        .releases(Tool::Pnpm)
        .await
        .unwrap();
    assert_eq!(r.lines.len(), 1);
    assert_eq!(r.lines[0].name, "12");
}
