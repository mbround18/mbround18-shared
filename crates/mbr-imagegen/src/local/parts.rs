//! Building blocks shared with sibling in-process generators (such as `mbr-videogen`): the
//! GPU lock, safe weight loading, device-error mapping, tiling and seeded noise.
//!
//! These keep two local generators in one process consistent: they load weights the same
//! way, map device failures to the same [`GenerateError`] codes, and take turns on the GPU
//! through one [`GpuLock`]. They are building blocks for adapters, not an end-user API.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use crate::GenerateError;

pub use super::errors::{is_device_loss, map_device_error};
pub use super::pipeline::{noise, open_device};
pub use super::tiles::{Tile, TileLayout};
pub use super::weights::{f8e4m3_value, fingerprint, load_tensors, load_tensors_raw_fp8};

/// Whether generators sharing a [`GpuLock`] keep their models loaded while another computes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Residency {
    /// Every generator keeps its models loaded (for GPUs with room for all of them).
    #[default]
    Shared,
    /// Only the generator holding the lock may have models loaded: taking the lock first
    /// asks the previous resident to release its models. Each switch costs a reload.
    Exclusive,
}

/// Asks a generator's worker to drop its models; resolves once they are gone. `None` when
/// the worker has already stopped (so it holds nothing).
type Releaser = Arc<dyn Fn() -> Option<oneshot::Receiver<()>> + Send + Sync>;

struct State {
    resident: Option<u64>,
    releasers: HashMap<u64, Releaser>,
}

struct Shared {
    permits: Arc<Semaphore>,
    residency: Residency,
    state: Mutex<State>,
    next_id: AtomicU64,
}

impl Shared {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic while holding this mutex leaves the state consistent (single assignments),
        // so a poisoned lock is still safe to use.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One GPU shared by several local generators: at most one computes at a time, and with
/// [`Residency::Exclusive`] at most one has models loaded.
///
/// Pass a clone to each generator's builder. A generator that finds the lock held returns
/// [`GenerateError::Busy`] at once, or after the bounded wait set by
/// [`with_wait`](Self::with_wait).
#[derive(Clone)]
pub struct GpuLock {
    shared: Arc<Shared>,
    wait: Option<Duration>,
}

impl std::fmt::Debug for GpuLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuLock")
            .field("residency", &self.shared.residency)
            .field("wait", &self.wait)
            .field("free", &(self.shared.permits.available_permits() > 0))
            .finish()
    }
}

impl GpuLock {
    /// A free lock with the given residency policy and no wait.
    #[must_use]
    pub fn new(residency: Residency) -> Self {
        Self {
            shared: Arc::new(Shared {
                permits: Arc::new(Semaphore::new(1)),
                residency,
                state: Mutex::new(State {
                    resident: None,
                    releasers: HashMap::new(),
                }),
                next_id: AtomicU64::new(0),
            }),
            wait: None,
        }
    }

    /// How long a generator waits for the lock before returning [`GenerateError::Busy`]
    /// (default: not at all). Applies to this handle and the clones made from it afterwards.
    #[must_use]
    pub const fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = Some(wait);
        self
    }

    /// The residency policy.
    #[must_use]
    pub fn residency(&self) -> Residency {
        self.shared.residency
    }

    /// Registers a generator. `releaser` asks its worker to drop its models and returns a
    /// receiver that resolves once they are gone (`None` if the worker has stopped). It is
    /// called only under [`Residency::Exclusive`], and never while that generator holds the
    /// lock.
    #[must_use]
    pub fn join(
        &self,
        releaser: impl Fn() -> Option<oneshot::Receiver<()>> + Send + Sync + 'static,
    ) -> GpuMember {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        self.shared.state().releasers.insert(id, Arc::new(releaser));
        GpuMember {
            lock: self.clone(),
            id,
        }
    }
}

/// A generator's place in a [`GpuLock`]. Dropping it leaves the lock.
pub struct GpuMember {
    lock: GpuLock,
    id: u64,
}

impl std::fmt::Debug for GpuMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuMember")
            .field("id", &self.id)
            .field("lock", &self.lock)
            .finish()
    }
}

impl GpuMember {
    /// Takes the lock for one job. Under [`Residency::Exclusive`], first releases whichever
    /// other generator still has models loaded, so the caller can (re)load its own.
    ///
    /// # Errors
    /// [`GenerateError::Busy`] when the lock stays held past the lock's wait (or at once,
    /// with no wait).
    pub async fn acquire(&self) -> Result<GpuGuard, GenerateError> {
        let shared = &self.lock.shared;
        let permits = Arc::clone(&shared.permits);
        let permit = match self.lock.wait {
            None => permits
                .try_acquire_owned()
                .map_err(|_| GenerateError::Busy)?,
            Some(wait) => tokio::time::timeout(wait, permits.acquire_owned())
                .await
                .map_err(|_| GenerateError::Busy)?
                .map_err(|_| GenerateError::Busy)?,
        };
        if shared.residency == Residency::Exclusive {
            let previous = {
                let state = shared.state();
                match state.resident {
                    Some(other) if other != self.id => state.releasers.get(&other).cloned(),
                    _ => None,
                }
            };
            // A dropped sender means the worker stopped: its models are gone either way.
            if let Some(release) = previous
                && let Some(done) = release()
            {
                let _ = done.await;
            }
            shared.state().resident = Some(self.id);
        }
        Ok(GpuGuard { _permit: permit })
    }

    /// Tells the lock this generator dropped its models on its own (for example through its
    /// `release` call), so nobody needs to release it.
    pub fn released(&self) {
        let mut state = self.lock.shared.state();
        if state.resident == Some(self.id) {
            state.resident = None;
        }
    }
}

impl Drop for GpuMember {
    fn drop(&mut self) {
        let mut state = self.lock.shared.state();
        state.releasers.remove(&self.id);
        if state.resident == Some(self.id) {
            state.resident = None;
        }
    }
}

/// Held while one job runs on the GPU; dropping it frees the lock.
#[derive(Debug)]
pub struct GpuGuard {
    _permit: OwnedSemaphorePermit,
}
