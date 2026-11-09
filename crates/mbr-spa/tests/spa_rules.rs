//! Both tables in `specs/005-server/contracts/spa-semantics.md` against the two fixtures.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use http::header::{ACCEPT_ENCODING, ALLOW, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, VARY};
use http::{HeaderMap, Method, StatusCode};
use mbr_spa::{SiteError, StaticSite};
use mbr_testkit_http::{get_bytes, oneshot, request};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn site(name: &str) -> StaticSite {
    StaticSite::new(fixture(name)).expect("fixture is a valid site")
}

fn app(name: &str) -> Router {
    Router::new().fallback_service(site(name).into_service())
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("missing header {name}: {headers:?}"))
        .to_str()
        .unwrap()
}

fn code(body: &[u8]) -> String {
    let json: serde_json::Value = serde_json::from_slice(body).expect("JSON body");
    json["code"].as_str().unwrap().to_owned()
}

fn is_json(headers: &HeaderMap) -> bool {
    let ct = header(headers, "content-type");
    ct.starts_with("application/") && ct.ends_with("json")
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    accept_encoding: Option<&str>,
) -> http::Response<bytes::Bytes> {
    let mut req = request(method, path);
    if let Some(enc) = accept_encoding {
        req = req.header(ACCEPT_ENCODING, enc);
    }
    oneshot(app, req.body(Body::empty()).unwrap()).await
}

// ---- decision table -------------------------------------------------------------------------

#[tokio::test]
async fn row1_method_not_allowed() {
    let app = app("dist");
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
        let res = send(&app, method.clone(), "/", None).await;
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert_eq!(header(res.headers(), ALLOW.as_str()), "GET, HEAD");
        assert_eq!(header(res.headers(), CACHE_CONTROL.as_str()), "no-store");
        assert!(res.body().is_empty());
    }
}

#[tokio::test]
async fn row2_hidden_and_traversal_are_problem_404() {
    let app = app("dist");
    for path in [
        "/.hidden",
        "/.env",
        "/.git/config",
        "/a/../b",
        "/assets/../index.html",
        "/%2e%2e/index.html",
        "/assets/%2e%2e/index.html",
    ] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(is_json(&headers), "{path}: {headers:?}");
        assert_eq!(code(&body), "not_found", "{path}");
        assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-store");
    }
}

#[tokio::test]
async fn row3_api_prefixes_never_serve_html() {
    let app = app("dist");
    for path in [
        "/api",
        "/api/",
        "/api/x",
        "/graphql",
        "/healthz/",
        "/metrics",
    ] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(is_json(&headers), "{path}: {headers:?}");
        assert_eq!(code(&body), "route_not_found", "{path}");
        assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-store");
    }
    // Segment boundary: `/apix` is an SPA route.
    let (status, headers, body) = get_bytes(&app, "/apix").await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "404.html for an unknown extensionless route"
    );
    assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/html"));
    assert_eq!(
        body.as_ref(),
        b"<!doctype html><html><body>custom not found</body></html>\n"
    );
}

#[tokio::test]
async fn row4_files_are_served_with_cache_class() {
    let app = app("dist");

    let (status, headers, body) = get_bytes(&app, "/assets/style.css").await;
    assert_eq!(status, StatusCode::OK);
    assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/css"));
    assert_eq!(
        header(&headers, CACHE_CONTROL.as_str()),
        "public, max-age=31536000, immutable"
    );
    assert!(headers.contains_key("last-modified"), "{headers:?}");
    assert!(!body.is_empty());

    for path in ["/favicon.ico", "/robots.txt"] {
        let (status, headers, _) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            header(&headers, CACHE_CONTROL.as_str()),
            "public, max-age=3600"
        );
    }

    // A plain `.html` file is HTML class.
    let (status, headers, _) = get_bytes(&app, "/about.html").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-cache");
}

#[tokio::test]
async fn service_workers_always_revalidate() {
    // A cached service worker keeps an old app shell alive, so it is never served stale.
    let app = app("dist");
    for path in ["/sw.js", "/app/service-worker.js"] {
        let (status, headers, _) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            header(&headers, CACHE_CONTROL.as_str()),
            "no-cache",
            "{path}"
        );
    }
}

#[tokio::test]
async fn row4_precompressed_siblings() {
    let app = app("dist");
    let plain = std::fs::read(fixture("dist/assets/app-abc123.js")).unwrap();

    let res = send(&app, Method::GET, "/assets/app-abc123.js", Some("br")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), CONTENT_ENCODING.as_str()), "br");
    assert_eq!(header(res.headers(), VARY.as_str()), "accept-encoding");
    assert!(header(res.headers(), CONTENT_TYPE.as_str()).contains("javascript"));
    assert_eq!(res.body().len(), 51, "the .br sibling, not the plain file");

    let res = send(&app, Method::GET, "/assets/app-abc123.js", Some("gzip")).await;
    assert_eq!(header(res.headers(), CONTENT_ENCODING.as_str()), "gzip");
    assert_eq!(res.body().len(), 70);

    let res = send(&app, Method::GET, "/assets/app-abc123.js", None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers().get(CONTENT_ENCODING).is_none(),
        "{:?}",
        res.headers()
    );
    assert_eq!(res.body().as_ref(), plain.as_slice());

    // No sibling → plain, even with Accept-Encoding.
    let res = send(&app, Method::GET, "/assets/style.css", Some("br, gzip")).await;
    assert!(res.headers().get(CONTENT_ENCODING).is_none());
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let app = app("dist");
    let res = send(&app, Method::HEAD, "/assets/style.css", None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(header(res.headers(), CONTENT_TYPE.as_str()).starts_with("text/css"));
    assert_eq!(
        header(res.headers(), CACHE_CONTROL.as_str()),
        "public, max-age=31536000, immutable"
    );
    assert!(res.body().is_empty());

    let res = send(&app, Method::HEAD, "/about", None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(header(res.headers(), CONTENT_TYPE.as_str()).starts_with("text/html"));
    assert!(res.body().is_empty());
}

#[tokio::test]
async fn row5_missing_file_with_extension_is_problem_404() {
    let app = app("dist");
    for path in [
        "/missing.js",
        "/img/x.png",
        "/assets/nope.css",
        "/about.htm",
    ] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(is_json(&headers), "{path}: {headers:?}");
        assert_eq!(code(&body), "not_found");
        assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-store");
    }
}

#[tokio::test]
async fn row6_extensionless_html_siblings_and_root() {
    let app = app("dist");

    let (status, headers, body) = get_bytes(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/html"));
    assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-cache");
    assert!(body.starts_with(b"<!doctype html><html><head><title>fixture</title>"));

    let (status, headers, body) = get_bytes(&app, "/about").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-cache");
    assert_eq!(
        body.as_ref(),
        b"<!doctype html><html><body>about</body></html>\n"
    );

    let (status, _, body) = get_bytes(&app, "/docs/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.as_ref(),
        b"<!doctype html><html><body>docs index</body></html>\n"
    );
}

#[tokio::test]
async fn row7_404_html_for_unknown_routes() {
    let app = app("dist");
    for path in ["/nope", "/deep/client/route", "/apix", "/docs/missing"] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/html"));
        assert_eq!(
            header(&headers, CACHE_CONTROL.as_str()),
            "no-cache",
            "{path}"
        );
        assert_eq!(
            body.as_ref(),
            b"<!doctype html><html><body>custom not found</body></html>\n"
        );
    }
}

#[tokio::test]
async fn row8_spa_fallback_without_404_html() {
    let app = app("dist-no-404");
    let index = std::fs::read(fixture("dist-no-404/index.html")).unwrap();
    for path in ["/", "/nope", "/deep/client/route", "/apix"] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/html"));
        assert_eq!(header(&headers, CACHE_CONTROL.as_str()), "no-cache");
        assert_eq!(body.as_ref(), index.as_slice(), "{path}");
    }
    // Rows 2, 3 and 5 are unaffected by the missing 404.html.
    assert_eq!(
        get_bytes(&app, "/missing.js").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get_bytes(&app, "/api/x").await.0, StatusCode::NOT_FOUND);
    assert_eq!(get_bytes(&app, "/.env").await.0, StatusCode::NOT_FOUND);
}

// ---- builders -------------------------------------------------------------------------------

#[tokio::test]
async fn builders_override_prefixes_and_max_age() {
    let site = site("dist")
        .api_prefixes(["/v1"])
        .unwrap()
        .immutable_prefixes(["/assets/", "/favicon.ico"])
        .unwrap()
        .other_max_age(Duration::from_secs(60));
    let app = Router::new().fallback_service(site.into_service());

    let (status, _, body) = get_bytes(&app, "/v1/users").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(code(&body), "route_not_found");

    // `/api` is no longer an API prefix → SPA 404.html.
    let (_, headers, _) = get_bytes(&app, "/api/x").await;
    assert!(header(&headers, CONTENT_TYPE.as_str()).starts_with("text/html"));

    let (_, headers, _) = get_bytes(&app, "/favicon.ico").await;
    assert_eq!(
        header(&headers, CACHE_CONTROL.as_str()),
        "public, max-age=31536000, immutable"
    );
    let (_, headers, _) = get_bytes(&app, "/robots.txt").await;
    assert_eq!(
        header(&headers, CACHE_CONTROL.as_str()),
        "public, max-age=60"
    );
}

#[test]
fn invalid_prefix_is_rejected() {
    let err = site("dist").api_prefixes(["api"]).unwrap_err();
    assert!(
        matches!(&err, SiteError::InvalidPrefix { value } if value == "api"),
        "{err}"
    );
    let err = site("dist").immutable_prefixes(["assets/"]).unwrap_err();
    assert!(matches!(err, SiteError::InvalidPrefix { .. }));
}

// ---- startup --------------------------------------------------------------------------------

#[test]
fn startup_errors() {
    let tmp = tempfile::tempdir().unwrap();

    let err = StaticSite::new(tmp.path().join("missing")).unwrap_err();
    assert!(matches!(err, SiteError::NotADirectory { .. }), "{err}");
    assert_eq!(err.code(), "static_dir_not_a_directory");

    let file = tmp.path().join("file");
    std::fs::write(&file, "x").unwrap();
    let err = StaticSite::new(&file).unwrap_err();
    assert!(matches!(err, SiteError::NotADirectory { .. }), "{err}");

    let empty = tmp.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let err = StaticSite::new(&empty).unwrap_err();
    assert!(matches!(err, SiteError::MissingIndex { .. }), "{err}");
    assert_eq!(mbr_config::StartError::from(err).exit_code(), 2);

    std::fs::write(empty.join("index.html"), "<html></html>").unwrap();
    let site = StaticSite::new(&empty).unwrap();
    assert_eq!(site.dir(), empty.canonicalize().unwrap());
}

#[test]
fn from_config() {
    let cfg = mbr_config::types::StaticDirConfig {
        dir: fixture("dist"),
    };
    let site = StaticSite::from_config(&cfg).unwrap();
    assert_eq!(site.dir(), fixture("dist").canonicalize().unwrap());
}

#[cfg(feature = "clap")]
mod clap_args {
    use super::*;
    use mbr_config::args::StaticDirArgs;

    #[test]
    fn explicit_dir_is_required_to_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let args = StaticDirArgs {
            static_dir: Some(tmp.path().join("nope")),
        };
        assert!(matches!(
            StaticSite::try_from_args(&args),
            Err(SiteError::NotADirectory { .. })
        ));
        assert!(matches!(
            StaticSite::from_args(&args),
            Err(SiteError::NotADirectory { .. })
        ));

        let args = StaticDirArgs {
            static_dir: Some(fixture("dist")),
        };
        assert!(StaticSite::try_from_args(&args).unwrap().is_some());
        assert!(StaticSite::from_args(&args).is_ok());
    }

    #[test]
    fn default_dir_absent_is_none() {
        // The one test that changes the process cwd: a fresh temp dir with no `./dist`.
        let tmp = tempfile::tempdir().unwrap();
        let previous = std::env::current_dir().unwrap();
        std::env::set_current_dir(tmp.path()).unwrap();
        let none = StaticSite::try_from_args(&StaticDirArgs::default());
        let strict = StaticSite::from_args(&StaticDirArgs::default());
        std::env::set_current_dir(previous).unwrap();

        assert!(none.unwrap().is_none());
        assert!(matches!(strict, Err(SiteError::NotADirectory { .. })));
    }
}
