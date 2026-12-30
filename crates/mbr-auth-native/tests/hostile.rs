#![allow(clippy::unwrap_used, clippy::expect_used)]
//! What a real host never does, addresses that aren't safe, and what must never be shown.

use std::io::Write;
use std::sync::{Arc, Mutex};

use mbr_auth_native::{NativeAuth, NativeAuthError, SignIn};
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SECRET: &str = "s3cr3t-token-value";

fn program(origin: &str, folder: &std::path::Path) -> Result<NativeAuth, NativeAuthError> {
    let origin = Url::parse(origin).unwrap();
    let resource = origin.join("/api").unwrap();
    NativeAuth::new(&origin, resource, ["things:read"], "Test program", folder)
}

/// A host whose metadata is `change`d, and whose token endpoint answers with `tokens`.
async fn host(change: impl FnOnce(&mut Value, &str), tokens: Value) -> MockServer {
    let server = MockServer::start().await;
    let origin = server.uri();
    let mut metadata = json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "registration_endpoint": format!("{origin}/oauth/register"),
    });
    change(&mut metadata, &origin);
    let answer = |status, body: &Value| ResponseTemplate::new(status).set_body_json(body);
    Mock::given(path("/.well-known/oauth-authorization-server"))
        .respond_with(answer(200, &metadata))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/register"))
        .respond_with(answer(201, &json!({ "client_id": "c1" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(answer(200, &tokens))
        .mount(&server)
        .await;
    server
}

async fn finish(sign_in: SignIn, issuer: &str) -> Result<(), NativeAuthError> {
    let of = |key: &str| {
        let mut pairs = sign_in.url().query_pairs();
        pairs.find(|(k, _)| k == key).unwrap().1.into_owned()
    };
    let mut back = Url::parse(&of("redirect_uri")).unwrap();
    back.query_pairs_mut()
        .append_pair("state", &of("state"))
        .append_pair("iss", issuer)
        .append_pair("code", SECRET);
    let web = reqwest::Client::builder().no_proxy().build().unwrap();
    let (done, _) = tokio::join!(sign_in.finish(), web.get(back).send());
    done
}

#[test]
fn only_private_origins_are_accepted() {
    let folder = std::path::Path::new("unused");
    for refused in [
        "http://assets.example.org",
        "http://127.0.0.1.example.org",
        "http://192.168.1.10:8080",
        "ftp://127.0.0.1",
    ] {
        let outcome = program(refused, folder);
        assert!(
            matches!(outcome, Err(NativeAuthError::InsecureOrigin)),
            "{refused}"
        );
    }
    for fine in [
        "https://assets.example.org",
        "http://127.0.0.1:8080",
        "http://[::1]:1",
        "http://localhost",
    ] {
        assert!(program(fine, folder).is_ok(), "{fine}");
    }
}

#[tokio::test]
async fn endpoints_on_another_origin_are_refused() {
    for name in [
        "issuer",
        "authorization_endpoint",
        "token_endpoint",
        "registration_endpoint",
    ] {
        let host = host(
            |m, _| m[name] = json!("https://elsewhere.test/x"),
            json!({}),
        )
        .await;
        let folder = tempfile::tempdir().unwrap();
        let outcome = program(&host.uri(), folder.path()).unwrap().sign_in().await;
        assert!(
            matches!(outcome, Err(NativeAuthError::ForeignEndpoint)),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_host_without_registration_is_named_as_such() {
    let remove = |m: &mut Value, _: &str| {
        m.as_object_mut().unwrap().remove("registration_endpoint");
    };
    let host = host(remove, json!({})).await;
    let folder = tempfile::tempdir().unwrap();
    let outcome = program(&host.uri(), folder.path()).unwrap().sign_in().await;
    assert!(matches!(outcome, Err(NativeAuthError::RegistrationClosed)));
}

#[tokio::test]
async fn a_host_that_is_not_there_is_unreachable() {
    let gone = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let outcome = program(&format!("http://{gone}"), folder.path())
        .unwrap()
        .sign_in()
        .await;
    assert!(matches!(outcome, Err(NativeAuthError::Unreachable(_))));
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(text);
        Ok(text.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn nothing_secret_is_shown() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::FULL)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let mut shown = Vec::new();
    let mut hidden = vec![SECRET.to_owned()];

    // The JSON error for the first of these quotes the token.
    let good = json!({ "access_token": SECRET, "refresh_token": SECRET, "expires_in": 10 });
    let bad = json!({ "access_token": SECRET, "refresh_token": SECRET, "expires_in": SECRET });
    for (tokens, works) in [(bad, false), (good, true)] {
        let host = host(|_, _| {}, tokens).await;
        let folder = tempfile::tempdir().unwrap();
        let program = program(&host.uri(), folder.path()).unwrap();
        let sign_in = program.sign_in().await.unwrap();
        for (key, value) in sign_in.url().query_pairs() {
            if key == "state" {
                hidden.push(value.into_owned());
            }
        }
        shown.push(format!("{sign_in:?} {program:?}"));
        let outcome = finish(sign_in, &host.uri()).await;
        assert_eq!(outcome.is_ok(), works, "{outcome:?}");
        shown.push(format!("{outcome:?}"));
        if let Err(e) = outcome {
            shown.push(e.to_string());
        }
        shown.push(format!("{:?} {program:?}", program.token().await));
        for request in host.received_requests().await.unwrap() {
            let form = url::form_urlencoded::parse(&request.body).into_owned();
            hidden.extend(form.filter(|(k, _)| k == "code_verifier").map(|(_, v)| v));
        }
    }
    let shown = shown.concat();
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(
        logged.contains("mbr_auth_native"),
        "the log was captured: {logged}"
    );
    assert_eq!(hidden.len(), 5);
    for secret in hidden {
        assert!(!shown.contains(&secret), "{shown}");
        assert!(!logged.contains(&secret), "{logged}");
    }
}
