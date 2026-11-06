//! Kubernetes glue for mbr services.
//!
//! Without features the crate is [`PodEnv`] plus [`Error`]; `client` (default) adds the
//! client bootstrap, and the other features layer controllers, finalizers, CRD output, Flux
//! status, leader election and an offline mock API server on top.
//!
//! # Wiring example
//!
//! ```no_run
//! # #[cfg(feature = "client")]
//! # async fn boot() -> mbr_kube::Result<()> {
//! use mbr_kube::{PodEnv, client};
//!
//! let kube = client().await?;
//! if let Ok(pod) = PodEnv::from_env() {
//!     tracing::info!(pod = %pod.pod_name, ns = %pod.pod_namespace, "running in a pod");
//! }
//! let _version = kube.apiserver_version().await?;
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod podenv;

pub use error::{Error, Result};
pub use podenv::PodEnv;

#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub use client::{
    KubeClient, KubeClientBuilder, LazyClient, client, is_in_cluster, is_in_cluster_with,
};

#[cfg(feature = "controller")]
pub mod controller;
#[cfg(feature = "controller")]
pub mod finalizer;
#[cfg(feature = "controller")]
pub mod watch;

#[cfg(feature = "crd")]
pub mod crd;
#[cfg(feature = "flux")]
pub mod flux;
#[cfg(feature = "leader")]
pub mod lease;
#[cfg(feature = "events")]
pub mod recorder;
#[cfg(feature = "testkit")]
pub mod testkit;
