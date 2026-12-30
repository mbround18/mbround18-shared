//! A real `mbr-auth-server` on a loopback port, with a layer in front that counts refreshes and
//! can hold them or answer in the host's place.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use mbr_auth_native::{NativeAuth, SignIn};
use mbr_auth_server::{
    AuthorizationServer, Consent, ConsentRequest, Decision, GrantIdentity, MemGrantStore,
};
use mbr_testkit::{Clock, FakeClock};
use secrecy::{ExposeSecret as _, SecretString};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use url::Url;

pub(crate) const PERSON: &str = "person-1";

struct Page(Url);

impl Consent for Page {
    fn start(&self, request: &ConsentRequest) -> Url {
        let mut url = self.0.join("/consent").unwrap();
        url.query_pairs_mut().append_pair("req", &request.id);
        url
    }
}

/// What the layer in front of the token endpoint does.
pub(crate) struct Front {
    /// How many refreshes reached the host.
    refreshes: AtomicUsize,
    /// Answer refreshes with this status instead of passing them on. 0 passes them on.
    status: AtomicU16,
    /// One permit per refresh that arrived.
    pub arrived: Semaphore,
    /// Refreshes wait here while the host is held.
    gate: Semaphore,
    held: Mutex<bool>,
}

#[derive(Clone)]
pub(crate) struct Host {
    pub origin: Url,
    pub authz: AuthorizationServer,
    pub clock: FakeClock,
    pub front: Arc<Front>,
    pub web: reqwest::Client,
}

async fn front(State(front): State<Arc<Front>>, request: Request, next: Next) -> Response {
    if !request.uri().path().ends_with("/token") {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, 65_536).await.unwrap();
    if String::from_utf8_lossy(&body).contains("grant_type=refresh_token") {
        front.refreshes.fetch_add(1, Ordering::SeqCst);
        front.arrived.add_permits(1);
        let held = *front.held.lock().unwrap();
        if held {
            drop(front.gate.acquire().await.unwrap());
        }
        let status = front.status.load(Ordering::SeqCst);
        if status != 0 {
            return StatusCode::from_u16(status).unwrap().into_response();
        }
    }
    next.run(Request::from_parts(parts, Body::from(body))).await
}

impl Host {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let clock = FakeClock::new(UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let (api, other) = (origin.join("/api").unwrap(), origin.join("/other").unwrap());
        let authz = AuthorizationServer::builder(origin.clone(), api.clone())
            .resource(other.clone())
            .default_scope("things:read", "Read your things")
            .scope("things:write", "Change your things")
            .consent(Page(origin.clone()))
            .store(MemGrantStore::new())
            .clock(clock.clone())
            .finish()
            .unwrap();
        let who =
            || get(|who: GrantIdentity| async move { format!("{} {}", who.subject, who.scopes) });
        let state = Arc::new(Front {
            refreshes: AtomicUsize::new(0),
            status: AtomicU16::new(0),
            arrived: Semaphore::new(0),
            gate: Semaphore::new(0),
            held: Mutex::new(false),
        });
        let app = authz
            .router()
            .layer(axum::middleware::from_fn_with_state(state.clone(), front))
            .merge(Router::new().route("/api", who()).layer(authz.bearer(&api)))
            .merge(
                Router::new()
                    .route("/other", who())
                    .layer(authz.bearer(&other)),
            );
        tokio::spawn(async move { axum::serve(listener, app).await });
        let web = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .unwrap();
        Self {
            origin,
            authz,
            clock,
            front: state,
            web,
        }
    }

    /// A program, using this host's clock.
    pub(crate) fn program(&self, folder: &Path) -> NativeAuth {
        self.program_for("/api", folder)
    }

    pub(crate) fn program_for(&self, resource: &str, folder: &Path) -> NativeAuth {
        self.program_with(resource, folder, self.clock.clone())
    }

    pub(crate) fn program_with(
        &self,
        resource: &str,
        folder: &Path,
        clock: impl Clock + 'static,
    ) -> NativeAuth {
        NativeAuth::new(
            &self.origin,
            self.origin.join(resource).unwrap(),
            ["things:read", "things:write"],
            "Test program",
            folder,
        )
        .unwrap()
        .with_clock(clock)
    }

    /// Opens the sign-in address as the person's browser does, decides, and returns the address
    /// the host sends the browser back to.
    pub(crate) async fn decide(&self, sign_in: &SignIn, decision: Decision) -> Url {
        let answer = self.web.get(sign_in.url().clone()).send().await.unwrap();
        let to = Url::parse(answer.headers()["location"].to_str().unwrap()).unwrap();
        assert_eq!(to.path(), "/consent", "{to}");
        self.authz
            .decide(&query(&to, "req").unwrap(), decision)
            .await
            .unwrap()
    }

    /// Signs in from start to end.
    pub(crate) async fn sign_in(&self, program: &NativeAuth) {
        let sign_in = program.sign_in().await.unwrap();
        let back = self.decide(&sign_in, Decision::approve(PERSON)).await;
        let (done, page) = tokio::join!(sign_in.finish(), self.visit(back));
        done.unwrap();
        assert_eq!(page.0, 200);
        assert!(page.1.contains("signed in"), "{}", page.1);
    }

    pub(crate) async fn visit(&self, url: Url) -> (u16, String) {
        let answer = self.web.get(url).send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    /// The status the API at `path` answers with for `token`.
    pub(crate) async fn call(&self, path: &str, token: &SecretString) -> u16 {
        let url = self.origin.join(path).unwrap();
        let request = self.web.get(url).bearer_auth(token.expose_secret());
        request.send().await.unwrap().status().as_u16()
    }

    /// Lets the access tokens run out, for the host and for programs on its clock.
    pub(crate) fn an_hour_later(&self) {
        self.clock.advance(Duration::from_secs(3601));
    }

    pub(crate) async fn revoke_all(&self) {
        for grant in self.authz.grants_for(PERSON).await.unwrap() {
            self.authz.revoke_grant(&grant.grant_id).await.unwrap();
        }
        // The host caches a verification for 2 seconds.
        self.clock.advance(Duration::from_secs(3));
    }

    pub(crate) fn refreshes(&self) -> usize {
        self.front.refreshes.load(Ordering::SeqCst)
    }

    pub(crate) fn answer_refreshes_with(&self, status: u16) {
        self.front.status.store(status, Ordering::SeqCst);
    }

    pub(crate) fn hold(&self) {
        *self.front.held.lock().unwrap() = true;
    }

    pub(crate) fn let_go(&self) {
        *self.front.held.lock().unwrap() = false;
        self.front.gate.add_permits(1000);
    }

    /// Waits until a refresh has arrived at the host.
    pub(crate) async fn a_refresh_arrives(&self) {
        self.front.arrived.acquire().await.unwrap().forget();
    }
}

pub(crate) fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

pub(crate) fn with_query(url: &Url, key: &str, value: Option<&str>) -> Url {
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != key)
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let mut url = url.clone();
    url.query_pairs_mut().clear().extend_pairs(pairs);
    if let Some(value) = value {
        url.query_pairs_mut().append_pair(key, value);
    }
    url
}

pub(crate) fn token_files(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "json"))
        .collect()
}

/// Calls `first` the first time a program looks at the time, which it does to see whether its
/// saved token has run out.
pub(crate) struct Watched<C, F> {
    clock: C,
    first: Mutex<Option<F>>,
}

impl<C, F> Watched<C, F> {
    pub(crate) const fn new(clock: C, first: F) -> Self {
        Self {
            clock,
            first: Mutex::new(Some(first)),
        }
    }
}

impl<C: Clock, F: FnOnce() + Send> Clock for Watched<C, F> {
    fn now(&self) -> SystemTime {
        let now = self.clock.now();
        let first = self.first.lock().unwrap().take();
        if let Some(first) = first {
            first();
        }
        now
    }
    fn instant(&self) -> Instant {
        self.clock.instant()
    }
}
