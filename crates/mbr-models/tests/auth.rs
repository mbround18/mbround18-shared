//! Tokens: only to the endpoint's host, never in errors or debug output.
#![cfg(feature = "download")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;

use common::hub::FakeHub;
use common::{Fixture, REV, content, hf};
use mbr_models::Fetch;
use secrecy::SecretString;
use wiremock::matchers::path;
use wiremock::{Mock, ResponseTemplate};

const TOKEN: &str = "hf_secret_value_123";

#[tokio::test]
async fn the_token_stops_at_the_redirect() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(100, 1);
    hub.serve("org/gated", REV, "w.bin", &body, true).await;
    let m = hf("gated", "org/gated", &[("w.bin", &body)]);
    let store = fx
        .builder()
        .endpoint(hub.endpoint())
        .token(SecretString::from(TOKEN))
        .finish()
        .unwrap();
    store.ensure(&m, &Fetch::default()).await.unwrap();
    let api = hub.api.received_requests().await.unwrap();
    assert_eq!(
        api[0].headers.get("authorization").unwrap(),
        &format!("Bearer {TOKEN}")
    );
    for r in hub.cdn.received_requests().await.unwrap() {
        assert!(
            r.headers.get("authorization").is_none(),
            "token leaked to the CDN"
        );
    }
    assert!(!format!("{store:?}").contains(TOKEN));
}

#[tokio::test]
async fn refused_access_and_insecure_redirects() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let a = content(10, 1);
    Mock::given(path(format!("/org/gated/resolve/{REV}/a")))
        .respond_with(ResponseTemplate::new(401))
        .mount(&hub.api)
        .await;
    Mock::given(path(format!("/org/plain/resolve/{REV}/a")))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "http://example.com/a"))
        .mount(&hub.api)
        .await;
    let store = fx
        .builder()
        .endpoint(hub.endpoint())
        .token(SecretString::from(TOKEN))
        .finish()
        .unwrap();
    let e = store
        .ensure(&hf("gated", "org/gated", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "forbidden");
    assert!(!format!("{e} {e:?}").contains(TOKEN));
    let e = store
        .ensure(&hf("plain", "org/plain", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap_err();
    assert_eq!(e.code(), "unreachable");
    assert!(e.to_string().contains("plain http"));
    assert!(!e.to_string().contains("example.com"), "no URLs in errors");

    let e = fx
        .builder()
        .endpoint("http://example.com")
        .finish()
        .unwrap_err();
    assert_eq!(e.code(), "unreachable");
}

async fn token_sent(env: HashMap<String, String>, fx: &Fixture) -> Option<String> {
    let hub = FakeHub::start().await;
    let a = content(10, 1);
    hub.serve("org/t", REV, "a", &a, true).await;
    let store = fx
        .builder()
        .env(env)
        .endpoint(hub.endpoint())
        .finish()
        .unwrap();
    store
        .ensure(&hf("t", "org/t", &[("a", &a)]), &Fetch::default())
        .await
        .unwrap();
    let reqs = hub.api.received_requests().await.unwrap();
    reqs[0]
        .headers
        .get("authorization")
        .map(|v| v.to_str().unwrap().trim_start_matches("Bearer ").to_owned())
}

#[tokio::test]
async fn token_resolution_order() {
    let fx = Fixture::new();
    let home = fx.dir.path().join("hfhome");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("token"), "from-file\n").unwrap();
    std::fs::write(fx.dir.path().join("other"), "from-path").unwrap();
    let env = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        let mut m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        m.insert("HF_HOME".into(), home.display().to_string());
        m
    };
    let path = fx.dir.path().join("other").display().to_string();
    assert_eq!(
        token_sent(env(&[("HUGGING_FACE_HUB_TOKEN", "old")]), &Fixture::new())
            .await
            .as_deref(),
        Some("from-file")
    );
    assert_eq!(
        token_sent(env(&[("HF_TOKEN_PATH", &path)]), &Fixture::new())
            .await
            .as_deref(),
        Some("from-path")
    );
    assert_eq!(
        token_sent(
            env(&[("HF_TOKEN", "from-env"), ("HF_TOKEN_PATH", &path)]),
            &Fixture::new()
        )
        .await
        .as_deref(),
        Some("from-env")
    );
    std::fs::remove_file(home.join("token")).unwrap();
    assert_eq!(
        token_sent(env(&[("HUGGING_FACE_HUB_TOKEN", "old")]), &Fixture::new())
            .await
            .as_deref(),
        Some("old")
    );
    assert_eq!(token_sent(env(&[]), &Fixture::new()).await, None);
}
