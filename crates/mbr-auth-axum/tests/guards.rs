//! 016 T027: route requirements through `Guard<R>`, `RequireLayer` and the `require_*` macros.
//! Denials are 401/403 with stable codes and never name a role or group; the handler does not
//! run on denial.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::Body;
use axum::routing::get;
use http::StatusCode;
use http::header::{AUTHORIZATION, LOCATION};
use mbr_auth_axum::{
    ApiKeyId, ApiKeyResolver, AuthState, Guard, RequireLayer, RequirementMarker, routes,
};
use mbr_auth_core::{AuthError, ClaimsConfig, GroupPath, Requirement};
use mbr_auth_testkit::{ClaimsBuilder, Clock, FakeClock, FakeProvider, SessionJar};
use mbr_testkit_http::oneshot;
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::Value;
use url::Url;

const ORIGIN: &str = "https://app.example";

static RAN: AtomicUsize = AtomicUsize::new(0);

struct NeedsAdmin;
impl RequirementMarker for NeedsAdmin {
    fn requirement() -> &'static Requirement {
        static R: LazyLock<Requirement> = LazyLock::new(|| Requirement::role("admin"));
        &R
    }
}

struct NeedsDev;
impl RequirementMarker for NeedsDev {
    fn requirement() -> &'static Requirement {
        static R: LazyLock<Requirement> =
            LazyLock::new(|| Requirement::group(GroupPath::parse("/dev").unwrap()));
        &R
    }
}

async fn admin_only(_: Guard<NeedsAdmin>) -> &'static str {
    RAN.fetch_add(1, Ordering::SeqCst);
    "ok"
}

async fn dev_only(_: Guard<NeedsDev>) -> &'static str {
    "ok"
}

async fn open() -> &'static str {
    "ok"
}

struct Keys;
impl ApiKeyResolver for Keys {
    async fn resolve(&self, key: &SecretString) -> Result<Option<ApiKeyId>, AuthError> {
        Ok((key.expose_secret() == "k-1").then(|| ApiKeyId("k-1".into())))
    }
}

#[cfg(feature = "macros")]
mod macro_handlers {
    use mbr_auth_axum::{require_all, require_any, require_group, require_role};

    #[require_role("admin")]
    pub(crate) async fn role_plain() -> &'static str {
        "ok"
    }

    #[require_role(client = "keel", role = "deploy")]
    pub(crate) async fn role_client() -> &'static str {
        "ok"
    }

    #[require_group("/ops")]
    pub(crate) async fn group_inherit() -> &'static str {
        "ok"
    }

    #[require_group("/ops", exact)]
    pub(crate) async fn group_exact() -> &'static str {
        "ok"
    }

    #[require_any(role("nope"), group("/ops"))]
    pub(crate) async fn any() -> &'static str {
        "ok"
    }

    #[require_all(
        role("admin"),
        any(group("/dev"), role(client = "keel", role = "deploy"))
    )]
    pub(crate) async fn all() -> &'static str {
        "ok"
    }

    #[require_role(realm = "admin")]
    #[require_group("/dev")]
    pub(crate) async fn stacked() -> &'static str {
        "ok"
    }
}

struct Fx {
    app: Router,
    fake: FakeProvider,
}

fn fixture() -> Fx {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = FakeProvider::new(
        Url::parse("https://idp.test/realms/keel").unwrap(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .with_claims_config(ClaimsConfig::keycloak());
    let auth = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(fake.clone())
        .in_memory()
        .api_keys(Keys)
        .clock(clock as Arc<dyn Clock>)
        .finish()
        .expect("auth state");
    let layered = Router::new()
        .route("/layered", get(open))
        .route_layer(RequireLayer::new(auth.clone(), Requirement::role("admin")).named("/layered"));
    let app = Router::new()
        .route("/admin", get(admin_only))
        .route("/dev", get(dev_only))
        .merge(layered);
    #[cfg(feature = "macros")]
    let app = {
        use macro_handlers as m;
        app.route("/m/role", get(m::role_plain))
            .route("/m/client", get(m::role_client))
            .route("/m/group", get(m::group_inherit))
            .route("/m/exact", get(m::group_exact))
            .route("/m/any", get(m::any))
            .route("/m/all", get(m::all))
            .route("/m/stacked", get(m::stacked))
    };
    let app = app.nest("/auth", routes(auth.clone())).with_state(auth);
    Fx { app, fake }
}

/// Alice: realm `admin`, `keel:deploy`, group `/ops/oncall`. Not in `/dev`.
async fn alice(fx: &Fx) -> SessionJar {
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/login").await;
    let authorize = started.headers().get(LOCATION).unwrap().to_str().unwrap();
    let state = Url::parse(authorize)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    fx.fake.stage_code(
        "c",
        ClaimsBuilder::new("alice")
            .keycloak(&["admin"], &[("keel", &["deploy"])], &["/ops/oncall"])
            .build(),
    );
    let back = jar
        .get(&fx.app, &format!("/auth/callback?code=c&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    jar
}

fn body(res: &http::Response<bytes::Bytes>) -> Value {
    serde_json::from_slice(res.body()).unwrap_or(Value::Null)
}

fn assert_denied(res: &http::Response<bytes::Bytes>, status: StatusCode, code: &str) {
    assert_eq!(res.status(), status, "{:?}", res.body());
    assert_eq!(body(res)["code"], code);
    let text = String::from_utf8_lossy(res.body());
    for secret in ["admin", "deploy", "keel", "/ops", "/dev", "oncall"] {
        assert!(!text.contains(secret), "{text} leaks {secret}");
    }
}

#[tokio::test]
async fn anonymous_is_401_with_login_url_and_the_handler_does_not_run() {
    let fx = fixture();
    let before = RAN.load(Ordering::SeqCst);
    let mut jar = SessionJar::new();
    let res = jar.get(&fx.app, "/admin").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(&res)["code"], "unauthenticated");
    assert!(body(&res)["loginUrl"].is_string());
    assert_eq!(RAN.load(Ordering::SeqCst), before);
}

#[tokio::test]
async fn role_and_group_markers_allow_and_deny() {
    let fx = fixture();
    let mut jar = alice(&fx).await;
    assert_eq!(jar.get(&fx.app, "/admin").await.status(), StatusCode::OK);
    assert_denied(
        &jar.get(&fx.app, "/dev").await,
        StatusCode::FORBIDDEN,
        "insufficient_group",
    );
}

#[tokio::test]
async fn require_layer_guards_a_route_group() {
    let fx = fixture();
    let mut anon = SessionJar::new();
    assert_eq!(
        anon.get(&fx.app, "/layered").await.status(),
        StatusCode::UNAUTHORIZED
    );
    let mut jar = alice(&fx).await;
    assert_eq!(jar.get(&fx.app, "/layered").await.status(), StatusCode::OK);
}

#[tokio::test]
async fn an_api_key_has_no_memberships_so_it_is_403() {
    let fx = fixture();
    let req = http::Request::get("/admin")
        .header(AUTHORIZATION, "Bearer k-1")
        .body(Body::empty())
        .unwrap();
    assert_denied(
        &oneshot(&fx.app, req).await,
        StatusCode::FORBIDDEN,
        "insufficient_role",
    );
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn macros_cover_roles_groups_any_all_and_stacking() {
    let fx = fixture();
    let mut jar = alice(&fx).await;
    for (path, want) in [
        ("/m/role", Ok(())),
        ("/m/client", Ok(())),
        ("/m/group", Ok(())),
        ("/m/exact", Err("insufficient_group")),
        ("/m/any", Ok(())),
        ("/m/all", Ok(())),
        ("/m/stacked", Err("insufficient_group")),
    ] {
        let res = jar.get(&fx.app, path).await;
        match want {
            Ok(()) => assert_eq!(res.status(), StatusCode::OK, "{path}: {:?}", res.body()),
            Err(code) => assert_denied(&res, StatusCode::FORBIDDEN, code),
        }
    }
}
