# Data Model: Kubernetes Integration

Public API of `crates/mbr-kube` and `apps/mbr-probe`. Feature gates in brackets. All public items are `#[must_use]` where a value is returned, documented, and free of `unwrap`/`expect`.

## Error (`src/error.rs`)

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("kubernetes api: {0}")]            Kube(#[from] kube::Error),
    #[error("missing environment variable {0}")] MissingEnv(&'static str),
    #[error("watcher not synced: {0}")]        NotSynced(String),          // name(s) of unsynced handles
    #[error("leader lease lost")]              LeaseLost,
    #[error("serialisation: {0}")]             Serde(#[from] serde_json::Error),
}
pub type Result<T, E = Error> = core::result::Result<T, E>;
```

Codes are stable for matching; new variants may be added (hence `#[non_exhaustive]`). `Serde` also carries `serde_yaml` errors via `Error::Serde(serde_json::Error::custom(..))` in `crd`, so adopters match one variant.

## Client (`src/client.rs`) [client]

```rust
pub async fn client() -> Result<kube::Client>;            // Client::try_default()
pub fn is_in_cluster() -> bool;                            // via ProcessEnv + real FileReader
pub fn is_in_cluster_with(lookup: &impl Lookup, files: &impl FileReader) -> bool;

pub struct KubeClient;                                     // builder entry only, never instantiated
impl KubeClient {
    pub fn builder() -> KubeClientBuilder;
}
pub struct KubeClientBuilder { context: Option<String>, namespace: Option<String>, lookup: Box<dyn Lookup> }
impl KubeClientBuilder {
    pub fn context(self, name: impl Into<String>) -> Self;   // kubeconfig context override
    pub fn namespace(self, ns: impl Into<String>) -> Self;   // default namespace override
    pub fn lookup(self, lookup: impl Lookup + 'static) -> Self;
    pub async fn finish(self) -> Result<kube::Client>;
}

pub struct LazyClient { cell: tokio::sync::OnceCell<kube::Client> }
impl LazyClient {
    pub const fn new() -> Self;
    pub async fn get(&self) -> Result<&kube::Client>;      // init once; failed init is not cached
}
impl Default for LazyClient {}
```

## PodEnv (`src/podenv.rs`) [client]

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodEnv {
    pub pod_name: String,            // POD_NAME     (required)
    pub pod_namespace: String,       // POD_NAMESPACE (required)
    pub node_name: Option<String>,   // NODE_NAME    (optional)
}
impl PodEnv {
    pub fn from_env() -> Result<Self>;                        // mbr_config::env::ProcessEnv
    pub fn from_lookup(lookup: &impl mbr_config::Lookup) -> Result<Self>;
}
```

`Error::MissingEnv` names the first missing required variable in the order `POD_NAME`, `POD_NAMESPACE`. `Debug` is derived: none of the fields are secrets.

## Watcher (`src/watch.rs`) [controller]

```rust
pub struct Watcher<K: Resource + Clone + 'static> {
    pub store: kube::runtime::reflector::Store<K>,
    pub stream: Pin<Box<dyn Stream<Item = Result<kube::runtime::watcher::Event<K>, kube::runtime::watcher::Error>> + Send>>,
}

pub fn reflect_into<K>(
    api: kube::Api<K>,
    config: kube::runtime::watcher::Config,
    readiness: mbr_health::ReadinessHandle,
) -> Watcher<K>
where K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug + Send + Sync + 'static;

pub fn reflect_into_with<K>(api, config, dyntype: K::DynamicType, readiness) -> Watcher<K>;  // for DynamicObject
```

Behaviour: builds `reflector::store()`, `watcher(api, config)` with `default_backoff()`, spawns `store.wait_until_ready().await` → `readiness.set_ready(true)`. The caller drives `stream` (`for_each`/`try_for_each`); dropping it ends the watch. `Watcher::store_ready(&self) -> impl Future<Output = Result<()>>` is a convenience over `wait_until_ready` mapping `WriterDropped` to `Error::NotSynced(name)`.

## Controller (`src/controller.rs`) [controller]

```rust
pub fn default_error_policy<K, E, Ctx>(after: Duration)
    -> impl Fn(Arc<K>, &E, Arc<Ctx>) -> kube::runtime::controller::Action + Clone;

pub struct ControllerRun<K, ...> { controller: kube::runtime::Controller<K, ...>, shutdown: Option<BoxFuture<()>>, leader: Option<LeaderGate> }
impl<K, ...> ControllerRun<K, ...> {
    pub fn new(controller: Controller<K, ...>) -> Self;
    pub fn shutdown_on(self, fut: impl Future<Output = ()> + Send + Sync + 'static) -> Self; // default: mbr_server::shutdown_signal()
    #[cfg(feature = "leader")]
    pub fn when_leader(self, election: &LeaderElection) -> Self;
    pub async fn run<ReconcilerFut, Reconciler, ErrorPolicy, Ctx>(
        self,
        reconcile: Reconciler,       // Fn(Arc<K>, Arc<Ctx>) -> ReconcilerFut
        error_policy: ErrorPolicy,   // Fn(Arc<K>, &E, Arc<Ctx>) -> Action
        ctx: Arc<Ctx>,
    ) -> Result<()>;
}

pub async fn run_controller<K, ...>(
    controller: Controller<K, ...>,
    reconcile: Reconciler,
    error_policy: ErrorPolicy,
    ctx: Arc<Ctx>,
) -> Result<()>;                     // == ControllerRun::new(controller).run(reconcile, error_policy, ctx)
```

Generic bounds mirror `Controller::run` exactly (`K: Clone + Resource + DeserializeOwned + Debug + Send + Sync + 'static`, `K::DynamicType: Eq + Hash + Clone + Debug + Unpin`, `E: std::error::Error + Send + 'static`). Each reconcile is wrapped in `info_span!("mbr_kube.reconcile", k8s.namespace.name = %ns, "k8s.{kind}.name" = %name, otel.status_code = Empty)`; errors from the stream are logged `warn!(object = %obj_ref, error = %e, "reconcile failed")`.

## Finalizer (`src/finalizer.rs`) [controller]

```rust
pub async fn ensure<K>(api: &Api<K>, name: &str, finalizer: &str) -> Result<bool>;   // true if added
pub async fn remove<K>(api: &Api<K>, name: &str, finalizer: &str) -> Result<bool>;   // true if removed
pub async fn reconcile_with<K, Ctx, ApplyFut, CleanupFut>(
    api: &Api<K>,
    obj: Arc<K>,
    finalizer: &str,
    apply: impl FnOnce(Arc<K>) -> ApplyFut,      // Future<Output = Result<Action, E>>
    cleanup: impl FnOnce(Arc<K>) -> CleanupFut,  // Future<Output = Result<Action, E>>
) -> Result<Action, FinalizerError<E>>;
pub enum FinalizerError<E> { Apply(E), Cleanup(E), Kube(Error) }   // #[non_exhaustive]
```

Both helpers use `Patch::Merge` on `metadata.finalizers`; foreign entries are preserved verbatim and order is kept. `K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug`.

## CRD (`src/crd.rs`) [crd]

```rust
pub fn print_yaml<K: kube::CustomResourceExt>() -> Result<String>;
pub fn write_all(dir: &Path, crds: &[fn() -> CustomResourceDefinition]) -> Result<Vec<PathBuf>>; // <plural>.<group>.yaml

#[derive(clap::Args, Debug, Clone)]
pub struct CrdArgs {
    /// Write CRDs into this directory instead of stdout
    #[arg(long)] pub out: Option<PathBuf>,
}
impl CrdArgs {
    pub fn run(&self, crds: &[fn() -> CustomResourceDefinition]) -> Result<()>;
}
```

Derive conventions (documented in the guide, enforced by the drift test): `#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema)]`, `#[kube(group, version, kind, namespaced, status = "XStatus", shortname)]`, `#[serde(default)]` on status, `JsonSchema` on every nested type, `#[schemars(...)]` for validation. Drift test: committed `crds/*.yaml` equals `print_yaml` byte for byte.

## Flux (`src/flux.rs`) [flux]

```rust
pub type Condition = k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Kustomization { pub metadata: ObjectMeta, pub spec: KustomizationSpec, pub status: Option<FluxStatus> }
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct KustomizationSpec {
    pub path: Option<String>, pub source_ref: SourceRef, pub interval: String, pub suspend: Option<bool>,
    #[serde(flatten)] pub extra: BTreeMap<String, serde_json::Value>,
}
pub struct SourceRef { pub kind: String, pub name: String, pub namespace: Option<String> }

pub struct HelmRelease { pub metadata: ObjectMeta, pub spec: HelmReleaseSpec, pub status: Option<FluxStatus> }
pub struct HelmReleaseSpec {
    pub chart: Option<serde_json::Value>, pub interval: String, pub suspend: Option<bool>, pub values: Option<serde_json::Value>,
    #[serde(flatten)] pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FluxStatus {
    pub conditions: Vec<Condition>, pub last_applied_revision: Option<String>, pub observed_generation: Option<i64>,
    #[serde(flatten)] pub extra: BTreeMap<String, serde_json::Value>,
}

impl kube::Resource for Kustomization { type DynamicType = (); type Scope = NamespaceResourceScope; /* group kustomize.toolkit.fluxcd.io, version v1, kind Kustomization, plural kustomizations */ }
impl kube::Resource for HelmRelease   { /* helm.toolkit.fluxcd.io, v2, HelmRelease, helmreleases */ }

pub trait FluxObject { fn status(&self) -> Option<&FluxStatus>; fn ready_condition(&self) -> Option<&Condition>; fn is_ready(&self) -> bool; }
impl FluxObject for Kustomization {} impl FluxObject for HelmRelease {}
```

Spec fields use `#[serde(rename_all = "camelCase")]`. Read-only: no `CustomResource` derive, no CRD emitted.

## LeaderLease (`src/lease.rs`) [leader]

```rust
pub struct LeaderElection { .. }
impl LeaderElection {
    pub fn new(client: kube::Client, lease_name: impl Into<String>, pod_env: PodEnv) -> Self;
    pub fn lease_duration(self, d: Duration) -> Self;   // default 15s
    pub fn renew_deadline(self, d: Duration) -> Self;   // default 10s
    pub fn retry_period(self, d: Duration) -> Self;     // default 2s
    pub fn clock(self, clock: Arc<dyn mbr_testkit::Clock>) -> Self; // default SystemClock
    pub fn is_leader(&self) -> bool;                    // AtomicBool
    pub fn changes(&self) -> tokio::sync::watch::Receiver<bool>;
    pub async fn run(&self) -> Result<()>;              // acquire/renew loop; Err(LeaseLost) when renew fails past deadline
}
```

Lease object: `coordination.k8s.io/v1 Lease` named `lease_name` in `pod_env.pod_namespace`, `holderIdentity = pod_env.pod_name`, `leaseDurationSeconds`, `acquireTime`, `renewTime`, `leaseTransitions` maintained per client-go.

## Recorder (`src/recorder.rs`) [events]

```rust
#[derive(Clone)]
pub struct Events { recorder: kube::runtime::events::Recorder, controller: String }
impl Events {
    pub fn new(client: kube::Client, reporting_controller: impl Into<String>) -> Self;       // instance = PodEnv::from_env().ok() pod_name
    pub fn with_instance(client, reporting_controller, instance: impl Into<String>) -> Self;
    pub async fn normal(&self, obj: &ObjectReference, reason: &'static str, note: impl Into<String>);
    pub async fn warning(&self, obj: &ObjectReference, reason: &'static str, note: impl Into<String>);
}
```

Infallible by contract: publish failures → `tracing::debug!`. `action` = `reason`. Conventional reasons: `Reconciled`, `ReconcileFailed`, `FinalizerAdded`, `Cleanup`.

## Testkit (`src/testkit.rs`) [cfg(any(test, feature = "testkit"))]

```rust
pub fn mock_client<H, Fut>(handler: H) -> (kube::Client, tokio::task::JoinHandle<()>)
where H: FnMut(http::Request<kube::client::Body>) -> Fut + Send + 'static, Fut: Future<Output = http::Response<kube::client::Body>> + Send;

pub struct MockApiServer;                               // scripted list/watch/patch sequence
impl MockApiServer {
    pub fn new() -> Self;
    pub fn list<K: Serialize>(self, items: Vec<K>) -> Self;
    pub fn watch<K: Serialize>(self, events: Vec<WatchEvent<K>>) -> Self;
    pub fn expect_patch(self, path: &str, assert_body: impl Fn(&serde_json::Value) + Send + Sync + 'static) -> Self;
    pub fn status(self, code: u16) -> Self;              // next response is an error Status
    pub fn client(self) -> (kube::Client, PatchLog);     // PatchLog: Vec<(String, Value)> behind a Mutex
}
```

## mbr-probe (`apps/mbr-probe/src/main.rs`)

```text
mbr-probe <live|ready> [--url URL] [--host 127.0.0.1] [--port PORT|$PORT=8080] [--timeout 2s]
exit 0   2xx
exit 1   non-2xx, connect/read error, timeout, bad arguments (usage on stderr)
```

Internal types: `enum Probe { Live, Ready }` with `path(&self) -> &'static str` (`/healthz`, `/readyz`); `struct Target { url: String }` resolved from `--url` or `http://{host}:{port}{path}`; `fn probe(target, timeout) -> Result<u16, ProbeError>`.

## State and relationships

```text
Readiness (003) ──register(name)──▶ ReadinessHandle ◀──set_ready──┐
                                                                  │
kube::Api<K> + watcher::Config ──reflect_into──▶ Watcher<K> {store, stream}
                                                     └── spawn(store.wait_until_ready) ─┘
Controller<K> ──ControllerRun──▶ .shutdown_on(shutdown_signal()) .when_leader(&LeaderElection) ──run──▶ Result<()>
PodEnv ──▶ LeaderElection(holderIdentity, namespace) ; Events(reportingInstance)
```
