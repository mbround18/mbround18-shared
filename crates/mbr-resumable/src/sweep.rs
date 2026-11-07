//! [`Uploads::sweep`] and [`Uploads::sweep_every`]: remove abandoned uploads.

use std::time::{Duration, SystemTime};

use mbr_offline::UploadState;

use crate::uploads::millis;
use crate::{Result, ResumableError, Store, Uploads};

impl<S: Store> Uploads<S> {
    /// Delete every upload created more than `sweep_after` before `now`, finished or not,
    /// except those `storing`. Directories under the root that are not uploads are left alone;
    /// an upload directory without a readable manifest is removed. Returns how many were
    /// removed.
    ///
    /// # Errors
    /// [`ResumableError::Io`] when the staging directory cannot be read or a directory cannot
    /// be removed.
    pub async fn sweep(&self, now: SystemTime) -> Result<usize> {
        let inner = &self.inner;
        let max_age = i64::try_from(inner.sweep_after.as_millis()).unwrap_or(i64::MAX);
        let now = millis(now);
        let _guard = inner.lock.lock().await;
        let mut removed = 0;
        for id in inner.staging.ids().await? {
            if inner.storing().contains(&id) {
                continue;
            }
            let expired = match inner.staging.manifest(&id).await {
                Ok(m) => {
                    m.state != UploadState::Storing && now.saturating_sub(m.created_ms) > max_age
                }
                Err(ResumableError::NotFound | ResumableError::Io(_)) => true,
                Err(e) => return Err(e),
            };
            if expired {
                inner.staging.remove(&id).await?;
                removed += 1;
            }
        }
        if removed > 0 {
            tracing::info!(removed, "swept abandoned uploads");
        }
        Ok(removed)
    }

    /// Run [`sweep`](Self::sweep) at the configured clock's `now` every `period`, starting
    /// immediately, forever. Spawn it: `tokio::spawn(uploads.clone().sweep_every(period))`.
    /// Errors are logged and the loop carries on.
    pub async fn sweep_every(self, period: Duration) {
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = self.sweep(self.inner.clock.now()).await {
                tracing::warn!(error = %e, "upload sweep failed");
            }
        }
    }
}
