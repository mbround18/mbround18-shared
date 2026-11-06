//! Offline Kubernetes API for tests: [`mock_client`] over a request handler, and
//! [`MockApiServer`], a scripted list/watch/patch server.
//!
//! ```
//! # tokio_test_block(async {
//! use k8s_openapi::api::core::v1::Pod;
//! use kube::{Api, api::ListParams};
//! use mbr_kube::testkit::MockApiServer;
//!
//! let mut pod = Pod::default();
//! pod.metadata.name = Some("web-0".into());
//! let (client, _patches) = MockApiServer::new().list(vec![pod]).client();
//! let pods = Api::<Pod>::namespaced(client, "default").list(&ListParams::default()).await.unwrap();
//! assert_eq!(pods.items.len(), 1);
//! # });
//! # fn tokio_test_block(f: impl std::future::Future<Output = ()>) {
//! #     tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
//! # }
//! ```

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use http::{Method, Request, Response, StatusCode};
use http_body_util::BodyExt as _;
use kube::client::Body;
use kube::core::WatchEvent;
use serde::Serialize;
use serde_json::{Value, json};

/// A `kube::Client` whose every request is answered by `handler`.
///
/// The handler runs on the calling task, so assertions inside it fail the test.
/// Needs a Tokio runtime (the client buffers requests through a spawned worker).
pub fn mock_client<H, Fut>(handler: H) -> kube::Client
where
    H: FnMut(Request<Body>) -> Fut + Send + 'static,
    Fut: Future<Output = Response<Body>> + Send + 'static,
{
    let mut handler = handler;
    let svc = tower::service_fn(move |req: Request<Body>| {
        let fut = handler(req);
        async move { Ok::<_, Infallible>(fut.await) }
    });
    kube::Client::new(svc, "default")
}

type BodyAssert = Box<dyn Fn(&Value) + Send + Sync>;

struct PatchExpectation {
    path: String,
    assert_body: BodyAssert,
}

/// Every PATCH the server received, in order, as `(path, body)`.
#[derive(Clone, Default)]
pub struct PatchLog(Arc<Mutex<Vec<(String, Value)>>>);

impl PatchLog {
    /// A snapshot of the patches so far.
    #[must_use]
    pub fn entries(&self) -> Vec<(String, Value)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Number of patches so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// `true` when nothing was patched.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn push(&self, path: String, body: Value) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path, body));
    }
}

impl std::fmt::Debug for PatchLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PatchLog")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Script {
    lists: VecDeque<Vec<Value>>,
    last_list: Vec<Value>,
    watches: VecDeque<Vec<Value>>,
    patches: VecDeque<PatchExpectation>,
    statuses: VecDeque<u16>,
    objects: HashMap<String, Value>,
}

/// Scripted API server. Each request kind has its own queue, so a watcher and a reconciler
/// can interleave freely:
///
/// - collection `GET`: the next [`Self::list`], then the last one again;
/// - `GET ...?watch=true`: the next [`Self::watch`] batch, then the stream stays open;
/// - `PATCH`: checked against the next [`Self::expect_patch`], logged, and answered with the
///   known object merged with the body (JSON merge patch);
/// - named `GET`: the object last seen with that name in a list, watch or patch;
/// - [`Self::status`] answers the next request of any kind with an error `Status`.
#[derive(Default)]
pub struct MockApiServer {
    script: Script,
}

impl MockApiServer {
    /// An empty script: lists are empty and watches stay open.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one list response.
    ///
    /// # Panics
    /// If an item does not serialise to JSON.
    #[must_use]
    pub fn list<K: Serialize>(mut self, items: impl IntoIterator<Item = K>) -> Self {
        let items: Vec<Value> = items.into_iter().map(|i| to_value(&i)).collect();
        for item in &items {
            self.script.remember(item);
        }
        self.script.lists.push_back(items);
        self
    }

    /// Queue one watch response: the events are streamed, then the stream stays open.
    ///
    /// # Panics
    /// If an event does not serialise to JSON.
    #[must_use]
    pub fn watch<K: Serialize>(mut self, events: impl IntoIterator<Item = WatchEvent<K>>) -> Self {
        let events: Vec<Value> = events.into_iter().map(|e| to_value(&e)).collect();
        for ev in &events {
            if let Some(obj) = ev.get("object") {
                self.script.remember(obj);
            }
        }
        self.script.watches.push_back(events);
        self
    }

    /// Expect the next PATCH to hit `path` (no query string), and check its body.
    #[must_use]
    pub fn expect_patch(
        mut self,
        path: &str,
        assert_body: impl Fn(&Value) + Send + Sync + 'static,
    ) -> Self {
        self.script.patches.push_back(PatchExpectation {
            path: path.to_owned(),
            assert_body: Box::new(assert_body),
        });
        self
    }

    /// Answer the next request (of any kind) with an error `Status` carrying `code`.
    #[must_use]
    pub fn status(mut self, code: u16) -> Self {
        self.script.statuses.push_back(code);
        self
    }

    /// Start serving: the client and the log of PATCH requests.
    #[must_use]
    pub fn client(self) -> (kube::Client, PatchLog) {
        let log = PatchLog::default();
        let script = Arc::new(Mutex::new(self.script));
        let handler_log = log.clone();
        let client = mock_client(move |req| serve(Arc::clone(&script), handler_log.clone(), req));
        (client, log)
    }
}

impl std::fmt::Debug for MockApiServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockApiServer")
            .field("lists", &self.script.lists.len())
            .field("watches", &self.script.watches.len())
            .field("patches", &self.script.patches.len())
            .finish_non_exhaustive()
    }
}

impl Script {
    fn remember(&mut self, obj: &Value) {
        if let Some(name) = obj.pointer("/metadata/name").and_then(Value::as_str) {
            self.objects.insert(name.to_owned(), obj.clone());
        }
    }
}

enum Reply {
    Json(StatusCode, Value),
    Lines(Vec<Value>),
    Pending,
}

async fn serve(script: Arc<Mutex<Script>>, log: PatchLog, req: Request<Body>) -> Response<Body> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_owned();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    let bytes = body
        .collect()
        .await
        .map(http_body_util::Collected::to_bytes)
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);

    let (reply, check) = {
        let mut s = script.lock().unwrap_or_else(PoisonError::into_inner);
        decide(&mut s, &parts.method, &path, &query, &body)
    };
    if let Some(check) = check {
        assert_eq!(check.path, path, "PATCH hit an unexpected path");
        (check.assert_body)(&body);
    }
    if parts.method == Method::PATCH {
        log.push(path, body);
    }
    match reply {
        Reply::Json(code, v) => json_response(code, &v),
        Reply::Lines(lines) => {
            let mut out = Vec::new();
            for l in &lines {
                out.extend(serde_json::to_vec(l).unwrap_or_default());
                out.push(b'\n');
            }
            response(StatusCode::OK, out)
        }
        Reply::Pending => std::future::pending().await,
    }
}

fn decide(
    s: &mut Script,
    method: &Method,
    path: &str,
    query: &str,
    body: &Value,
) -> (Reply, Option<PatchExpectation>) {
    let is_watch = query
        .split('&')
        .any(|kv| kv == "watch=true" || kv == "watch=1");
    if let Some(code) = s.statuses.pop_front() {
        if method == Method::PATCH {
            // Consume the expectation so the next PATCH lines up with the next script entry.
            let check = s.patches.pop_front();
            return (status(code, path), check);
        }
        return (status(code, path), None);
    }
    if *method == Method::PATCH {
        let check = s.patches.pop_front();
        let name = path.rsplit('/').next().unwrap_or_default();
        let mut obj = s.objects.get(name).cloned().unwrap_or_else(|| json!({}));
        if body.is_object() {
            merge(&mut obj, body);
        }
        s.remember(&obj);
        return (Reply::Json(StatusCode::OK, obj), check);
    }
    if *method == Method::GET && is_watch {
        let reply = s.watches.pop_front().map_or(Reply::Pending, Reply::Lines);
        return (reply, None);
    }
    if *method == Method::GET {
        let name = path.rsplit('/').next().unwrap_or_default();
        if let Some(obj) = s.objects.get(name) {
            return (Reply::Json(StatusCode::OK, obj.clone()), None);
        }
        if let Some(items) = s.lists.pop_front() {
            s.last_list.clone_from(&items);
        }
        let list = json!({
            "apiVersion": "v1",
            "kind": "List",
            "metadata": { "resourceVersion": "1" },
            "items": s.last_list,
        });
        return (Reply::Json(StatusCode::OK, list), None);
    }
    (status(404, path), None)
}

fn status(code: u16, path: &str) -> Reply {
    let sc = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Reply::Json(
        sc,
        json!({
            "apiVersion": "v1",
            "kind": "Status",
            "status": "Failure",
            "message": format!("mock: {code} for {path}"),
            "reason": sc.canonical_reason().unwrap_or("Unknown"),
            "code": code,
        }),
    )
}

/// RFC 7386 JSON merge patch.
fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    if let Value::Object(t) = target {
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

fn to_value<T: Serialize>(v: &T) -> Value {
    match serde_json::to_value(v) {
        Ok(v) => v,
        Err(e) => panic!("mock api server: item does not serialise: {e}"),
    }
}

fn json_response(code: StatusCode, v: &Value) -> Response<Body> {
    response(code, serde_json::to_vec(v).unwrap_or_default())
}

fn response(code: StatusCode, body: Vec<u8>) -> Response<Body> {
    let mut r = Response::new(Body::from(body));
    *r.status_mut() = code;
    r.headers_mut().insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("application/json"),
    );
    r
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use k8s_openapi::api::core::v1::Pod;
    use kube::Api;
    use kube::api::{ListParams, Patch, PatchParams};

    fn pod(name: &str) -> Pod {
        let mut p = Pod::default();
        p.metadata.name = Some(name.into());
        p.metadata.namespace = Some("default".into());
        p
    }

    #[tokio::test]
    async fn list_round_trips() {
        let (client, _) = MockApiServer::new().list(vec![pod("a"), pod("b")]).client();
        let pods = Api::<Pod>::namespaced(client, "default")
            .list(&ListParams::default())
            .await
            .unwrap();
        let names: Vec<_> = pods
            .items
            .iter()
            .filter_map(|p| p.metadata.name.clone())
            .collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[tokio::test]
    async fn patch_is_checked_logged_and_merged() {
        let (client, log) = MockApiServer::new()
            .list(vec![pod("a")])
            .expect_patch("/api/v1/namespaces/default/pods/a", |b| {
                assert_eq!(b["metadata"]["labels"]["x"], "1");
            })
            .client();
        let api = Api::<Pod>::namespaced(client, "default");
        let patched = api
            .patch(
                "a",
                &PatchParams::default(),
                &Patch::Merge(json!({"metadata": {"labels": {"x": "1"}}})),
            )
            .await
            .unwrap();
        assert_eq!(patched.metadata.labels.unwrap()["x"], "1");
        assert_eq!(log.len(), 1);
        let got = api.get("a").await.unwrap();
        assert_eq!(got.metadata.labels.unwrap()["x"], "1");
    }

    #[tokio::test]
    async fn status_becomes_an_api_error() {
        let (client, _) = MockApiServer::new().status(403).client();
        let err = Api::<Pod>::namespaced(client, "default")
            .list(&ListParams::default())
            .await
            .unwrap_err();
        assert!(matches!(err, kube::Error::Api(s) if s.code == 403));
    }

    #[tokio::test]
    async fn mock_client_sees_the_request() {
        let client = mock_client(|req: Request<Body>| async move {
            assert_eq!(req.uri().path(), "/api/v1/namespaces/default/pods/x");
            json_response(StatusCode::OK, &to_value(&pod("x")))
        });
        let p = Api::<Pod>::namespaced(client, "default")
            .get("x")
            .await
            .unwrap();
        assert_eq!(p.metadata.name.as_deref(), Some("x"));
    }
}
