//! [`LeaderElection`]: client-go style leader election over a `coordination.k8s.io/v1` Lease.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use k8s_openapi::api::coordination::v1::{Lease, LeaseSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{MicroTime, ObjectMeta};
use kube::Api;
use kube::api::PostParams;
use mbr_testkit::{Clock, SystemClock};
use tokio::sync::watch;

use crate::{Error, PodEnv, Result};

/// Leader election for replicas of one controller.
///
/// The algorithm and defaults are client-go's:
/// - **Acquire** when the Lease is missing, has no holder, or its record has not changed for
///   `lease_duration`, measured on this replica's clock from when it first saw that record.
///   Comparing against the holder's `renewTime` would trust another node's clock.
/// - **Renew** every `retry_period` while leading.
/// - **Give up** when no renew has succeeded for `renew_deadline`, or another holder took over.
///   [`Self::run`] then returns [`Error::LeaseLost`].
///
/// Writes are `replace`s carrying the read `resourceVersion`, so two candidates racing for an
/// expired Lease cannot both win. Cloning is cheap and clones share state.
#[derive(Clone)]
pub struct LeaderElection {
    api: Api<Lease>,
    name: String,
    identity: String,
    lease_duration: Duration,
    renew_deadline: Duration,
    retry_period: Duration,
    clock: Arc<dyn Clock>,
    shared: Arc<Shared>,
}

struct Shared {
    leader: watch::Sender<bool>,
    /// `resourceVersion` of the last record seen and when (on our clock) it was first seen.
    observed: Mutex<Option<(String, SystemTime)>>,
}

impl LeaderElection {
    /// Elect among replicas sharing `lease_name` in `pod.pod_namespace`, as `pod.pod_name`.
    #[must_use]
    pub fn new(client: kube::Client, lease_name: impl Into<String>, pod: PodEnv) -> Self {
        Self {
            api: Api::namespaced(client, &pod.pod_namespace),
            name: lease_name.into(),
            identity: pod.pod_name,
            lease_duration: Duration::from_secs(15),
            renew_deadline: Duration::from_secs(10),
            retry_period: Duration::from_secs(2),
            clock: Arc::new(SystemClock),
            shared: Arc::new(Shared {
                leader: watch::Sender::new(false),
                observed: Mutex::new(None),
            }),
        }
    }

    /// How long a Lease stays valid without a renew (default 15 s). Must exceed
    /// `renew_deadline`.
    #[must_use]
    pub const fn lease_duration(mut self, d: Duration) -> Self {
        self.lease_duration = d;
        self
    }

    /// How long the leader keeps trying to renew before giving up (default 10 s).
    #[must_use]
    pub const fn renew_deadline(mut self, d: Duration) -> Self {
        self.renew_deadline = d;
        self
    }

    /// Interval between attempts, leading or not (default 2 s).
    #[must_use]
    pub const fn retry_period(mut self, d: Duration) -> Self {
        self.retry_period = d;
        self
    }

    /// Time source for timestamps and expiry (default the system clock).
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The identity written to `holderIdentity`.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// `true` while this replica holds the Lease.
    #[must_use]
    pub fn is_leader(&self) -> bool {
        *self.shared.leader.borrow()
    }

    /// Leadership changes; the current value is marked seen.
    #[must_use]
    pub fn changes(&self) -> watch::Receiver<bool> {
        self.shared.leader.subscribe()
    }

    fn set_leader(&self, leading: bool) {
        let changed = self.shared.leader.send_if_modified(|l| {
            let changed = *l != leading;
            *l = leading;
            changed
        });
        if changed {
            tracing::info!(
                lease = %self.name,
                identity = %self.identity,
                leading,
                "leadership changed"
            );
        }
    }

    /// Campaign, then renew, until leadership is lost.
    ///
    /// Not leading, API errors are logged and retried indefinitely. Run it next to the
    /// controller and exit (letting the pod restart) when it returns.
    ///
    /// # Errors
    /// [`Error::LeaseLost`] after holding the Lease and then failing to renew it for
    /// `renew_deadline`, or seeing another holder take it.
    pub async fn run(&self) -> Result<()> {
        let mut last_renew: Option<SystemTime> = None;
        loop {
            match self.try_acquire_or_renew().await {
                Ok(true) => {
                    last_renew = Some(self.clock.now());
                    self.set_leader(true);
                }
                Ok(false) if last_renew.is_some() => {
                    self.set_leader(false);
                    return Err(Error::LeaseLost);
                }
                Ok(false) => {}
                Err(error) => {
                    if let Some(at) = last_renew {
                        let since = self.clock.now().duration_since(at).unwrap_or_default();
                        tracing::warn!(lease = %self.name, %error, "lease renew failed");
                        if since >= self.renew_deadline {
                            self.set_leader(false);
                            return Err(Error::LeaseLost);
                        }
                    } else {
                        tracing::debug!(lease = %self.name, %error, "lease acquire failed");
                    }
                }
            }
            tokio::time::sleep(self.retry_period).await;
        }
    }

    /// One attempt: `Ok(true)` when this replica holds the Lease afterwards. Losing a write
    /// race (409) is `Ok(false)`. [`Self::run`] calls this every `retry_period`; it does not
    /// update [`Self::is_leader`].
    ///
    /// # Errors
    /// Any other API failure.
    pub async fn try_acquire_or_renew(&self) -> Result<bool> {
        let i = self;
        let now = i.clock.now();
        let stamp = micro_time(now)?;
        let duration_secs = i32::try_from(i.lease_duration.as_secs()).unwrap_or(i32::MAX);

        let Some(mut lease) = i.api.get_opt(&i.name).await? else {
            let lease = Lease {
                metadata: ObjectMeta {
                    name: Some(i.name.clone()),
                    ..ObjectMeta::default()
                },
                spec: Some(LeaseSpec {
                    holder_identity: Some(i.identity.clone()),
                    lease_duration_seconds: Some(duration_secs),
                    acquire_time: Some(stamp.clone()),
                    renew_time: Some(stamp),
                    lease_transitions: Some(0),
                    ..LeaseSpec::default()
                }),
            };
            return conflict_is_false(i.api.create(&PostParams::default(), &lease).await);
        };

        let version = lease.metadata.resource_version.clone().unwrap_or_default();
        let first_seen = {
            let mut observed = self
                .shared
                .observed
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match &*observed {
                Some((v, at)) if *v == version => *at,
                _ => {
                    *observed = Some((version, now));
                    now
                }
            }
        };

        let spec = lease.spec.get_or_insert_with(LeaseSpec::default);
        let holder = spec.holder_identity.as_deref().filter(|h| !h.is_empty());
        let mine = holder == Some(i.identity.as_str());
        if !mine && holder.is_some() {
            let held_for = spec
                .lease_duration_seconds
                .and_then(|s| u64::try_from(s).ok())
                .map_or(i.lease_duration, Duration::from_secs);
            if first_seen + held_for > now {
                return Ok(false);
            }
        }
        if !mine {
            spec.lease_transitions = Some(spec.lease_transitions.unwrap_or(0) + 1);
            spec.acquire_time = Some(stamp.clone());
            spec.holder_identity = Some(i.identity.clone());
        }
        spec.renew_time = Some(stamp);
        spec.lease_duration_seconds = Some(duration_secs);
        conflict_is_false(i.api.replace(&i.name, &PostParams::default(), &lease).await)
    }
}

fn conflict_is_false(result: kube::Result<Lease>) -> Result<bool> {
    match result {
        Ok(_) => Ok(true),
        Err(kube::Error::Api(status)) if status.code == 409 => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn micro_time(t: SystemTime) -> Result<MicroTime> {
    k8s_openapi::jiff::Timestamp::try_from(t)
        .map(MicroTime)
        .map_err(|e| Error::Serde(serde::de::Error::custom(e)))
}

impl fmt::Debug for LeaderElection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LeaderElection")
            .field("lease", &self.name)
            .field("identity", &self.identity)
            .field("lease_duration", &self.lease_duration)
            .field("renew_deadline", &self.renew_deadline)
            .field("retry_period", &self.retry_period)
            .field("leading", &self.is_leader())
            .finish_non_exhaustive()
    }
}
