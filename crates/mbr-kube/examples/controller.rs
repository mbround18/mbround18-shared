//! A finalizer-guarded `ConfigMap` controller with watch-gated readiness.
//!
//! Reconciles config maps labelled `demo.mbround18.dev/managed=true` in the pod's namespace:
//! `apply` logs the keys, `cleanup` runs before Kubernetes deletes the object. A real service
//! would also mount `mbr_server::HealthRoutes` with the `readiness` below so `/readyz` waits for
//! the cache.
//!
//! The `crd` subcommand prints the CRD for `ExampleCr` (`examples/support/example_cr.rs`), the
//! way a real operator binary ships its CRDs; `tests/crd_drift.rs` keeps
//! `examples/crds/` in step with the type.
//!
//! ```text
//! cargo run -p mbr-kube --example controller --features controller,crd -- run
//! cargo run -p mbr-kube --example controller --features controller,crd -- crd --out crates/mbr-kube/examples/crds
//! ```
#[path = "support/example_cr.rs"]
mod example_cr;

use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use futures::StreamExt as _;
use k8s_openapi::api::core::v1::ConfigMap;
use kube::CustomResourceExt as _;
use kube::runtime::controller::Action;
use kube::runtime::{Controller, watcher};
use kube::{Api, ResourceExt};
use mbr_health::Readiness;
use mbr_kube::controller::{default_error_policy, run_controller};
use mbr_kube::crd::CrdArgs;
use mbr_kube::finalizer::{FinalizerError, reconcile_with};
use mbr_kube::watch::reflect_into;

/// Owned by exactly one controller.
const FINALIZER: &str = "demo.mbround18.dev/cleanup";
const SELECTOR: &str = "demo.mbround18.dev/managed=true";

#[derive(Debug, thiserror::Error)]
enum DemoError {
    #[error("config map has no data")]
    Empty,
}

struct Ctx {
    api: Api<ConfigMap>,
}

async fn reconcile(cm: Arc<ConfigMap>, ctx: Arc<Ctx>) -> Result<Action, FinalizerError<DemoError>> {
    reconcile_with(
        &ctx.api,
        cm,
        FINALIZER,
        |cm| async move {
            let keys = cm.data.as_ref().ok_or(DemoError::Empty)?.len();
            tracing::info!(name = %cm.name_any(), keys, "applied");
            Ok(Action::requeue(Duration::from_secs(300)))
        },
        |cm| async move {
            tracing::info!(name = %cm.name_any(), "cleaned up");
            Ok(Action::await_change())
        },
    )
    .await
}

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the controller.
    Run,
    /// Print (or write with `--out`) this binary's CRDs.
    Crd(CrdArgs),
}

#[tokio::main]
async fn main() -> mbr_kube::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    match Cli::parse().command {
        Command::Crd(args) => args.run(&[example_cr::ExampleCr::crd]),
        Command::Run => run().await,
    }
}

async fn run() -> mbr_kube::Result<()> {
    let client = mbr_kube::client().await?;
    let api = Api::<ConfigMap>::default_namespaced(client);
    let cfg = watcher::Config::default().labels(SELECTOR);

    // `/readyz` (through `ReadinessCheck`) stays 503 until this cache has listed once.
    let readiness = Readiness::flags(&["configmaps"]);
    let mut watcher = reflect_into(api.clone(), cfg.clone(), &readiness, "configmaps");
    tokio::spawn(async move { while watcher.stream.next().await.is_some() {} });

    let controller = Controller::new(api.clone(), cfg);
    run_controller(
        controller,
        reconcile,
        default_error_policy(Duration::from_secs(60)),
        Arc::new(Ctx { api }),
    )
    .await
}
