//! The delivery loop.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use tokio::sync::{Mutex, Notify, broadcast};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::Stamped as _;
use crate::metrics::FeedMetrics;
use crate::{ConfigError, EventSink, EventSource, FeedConfig, FeedError, Relay, Start};

/// Pages read in one poll when every row read was already sent.
const MAX_PAGES: usize = 16;

/// Builds and spawns feeds.
#[derive(Debug, Clone, Copy)]
pub struct Feed;

impl Feed {
    /// A feed named `name` (`[a-z0-9_.-]{1,64}`) reading `source` into `sink`, with defaults.
    pub fn builder<S, K>(name: impl Into<String>, source: S, sink: K) -> FeedBuilder<S, K>
    where
        S: EventSource,
        K: EventSink<Row = S::Row>,
    {
        FeedBuilder {
            config: FeedConfig::new(name),
            source,
            sink,
        }
    }
}

/// Settings for one feed; [`spawn`](Self::spawn) starts it.
#[must_use]
pub struct FeedBuilder<S, K> {
    config: FeedConfig,
    source: S,
    sink: K,
}

impl<S, K> FeedBuilder<S, K>
where
    S: EventSource,
    K: EventSink<Row = S::Row>,
{
    /// The longest wait between polls without a wake. Default 100 ms.
    pub const fn poll_interval(mut self, d: Duration) -> Self {
        self.config.poll_interval = d;
        self
    }
    /// How long one read may take. Default 15 s.
    pub const fn poll_timeout(mut self, d: Duration) -> Self {
        self.config.poll_timeout = d;
        self
    }
    /// The shortest time between two polls. Default 10 ms.
    pub const fn wake_gap(mut self, d: Duration) -> Self {
        self.config.wake_gap = d;
        self
    }
    /// How long after insert a row's lower ids are trusted to be settled. Default 2 s; must
    /// exceed the longest inserting transaction.
    pub const fn commit_grace(mut self, d: Duration) -> Self {
        self.config.commit_grace = d;
        self
    }
    /// Where to start. Default [`Start::AfterNewest`].
    pub const fn start(mut self, start: Start) -> Self {
        self.config.start = start;
        self
    }

    /// Validate the settings and start the loop on the current tokio runtime.
    ///
    /// # Errors
    /// A setting out of range; nothing runs.
    ///
    /// # Panics
    /// Outside a tokio runtime.
    pub fn spawn(self) -> Result<FeedHandle, ConfigError> {
        self.config.validate()?;
        let metrics = Arc::new(FeedMetrics::new());
        let wake = Arc::new(Notify::new());
        let stop = CancellationToken::new();
        let task = tokio::spawn(run(
            self.config.clone(),
            Arc::new(self.source),
            self.sink,
            Arc::clone(&metrics),
            Arc::clone(&wake),
            stop.clone(),
        ));
        Ok(FeedHandle {
            #[cfg(feature = "otel")]
            _otel: crate::metrics::otel::register(&self.config.name, &metrics),
            config: self.config,
            metrics,
            wake,
            stop,
            task: Mutex::new(Some(task)),
        })
    }
}

/// A running feed. Dropping the handle stops it.
#[must_use = "dropping the handle stops the feed"]
pub struct FeedHandle {
    config: FeedConfig,
    metrics: Arc<FeedMetrics>,
    wake: Arc<Notify>,
    stop: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
    #[cfg(feature = "otel")]
    _otel: crate::metrics::otel::Instruments,
}

impl std::fmt::Debug for FeedHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedHandle")
            .field("name", &self.config.name)
            .finish_non_exhaustive()
    }
}

impl FeedHandle {
    /// The feed's settings.
    pub const fn config(&self) -> &FeedConfig {
        &self.config
    }

    /// Poll soon (after the wake gap) instead of at the end of the interval. A wake during a
    /// poll causes one more poll right after it.
    pub fn wake(&self) {
        FeedMetrics::add(&self.metrics.wakes, 1);
        self.wake.notify_one();
    }

    /// Wake on every message from `notices` (for example a listener's channel), until the
    /// feed stops or the sender goes away. A receiver that lagged also wakes.
    pub fn wake_on<N: Clone + Send + 'static>(&self, mut notices: broadcast::Receiver<N>) {
        let wake = Arc::clone(&self.wake);
        let metrics = Arc::clone(&self.metrics);
        let stop = self.stop.clone();
        tokio::spawn(async move {
            loop {
                let got = tokio::select! {
                    () = stop.cancelled() => return,
                    got = notices.recv() => got,
                };
                match got {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        FeedMetrics::add(&metrics.wakes, 1);
                        wake.notify_one();
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    /// The feed's counters.
    pub fn metrics(&self) -> Arc<FeedMetrics> {
        Arc::clone(&self.metrics)
    }

    /// A readiness check: down while the feed waits for its source at start, and when no poll
    /// has finished for three times the longer of `poll_interval` and `poll_timeout`.
    pub fn health(&self) -> FeedHealth {
        FeedHealth {
            name: format!("feed:{}", self.config.name),
            metrics: Arc::clone(&self.metrics),
            stall_after: 3 * self.config.poll_interval.max(self.config.poll_timeout),
        }
    }

    /// Stop the loop and wait for it to finish.
    pub async fn stop(&self) {
        self.stop.cancel();
        let task = self.task.lock().await.take();
        if let Some(task) = task {
            let _ = task.await;
        }
    }
}

impl Drop for FeedHandle {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// See [`FeedHandle::health`].
#[derive(Debug, Clone)]
pub struct FeedHealth {
    name: String,
    metrics: Arc<FeedMetrics>,
    stall_after: Duration,
}

impl mbr_health::HealthCheck for FeedHealth {
    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> impl Future<Output = mbr_health::Status> + Send {
        let status = if !self.metrics.started() {
            mbr_health::Status::down("feed is waiting for its source")
        } else if self.metrics.since_last_poll() > self.stall_after {
            mbr_health::Status::down("feed is stalled")
        } else {
            mbr_health::Status::Up
        };
        std::future::ready(status)
    }
}

enum Outcome<T> {
    Done(T),
    Failed(FeedError),
    Panicked,
    TimedOut,
    Stopped,
}

impl<T> Outcome<T> {
    const fn label(&self) -> &'static str {
        match self {
            Self::Done(_) => "ok",
            Self::Failed(_) => "error",
            Self::Panicked => "panic",
            Self::TimedOut => "timeout",
            Self::Stopped => "stopped",
        }
    }
}

/// Run one read in its own task, under the timeout, abandoning it on stop.
async fn isolated<T, F>(read: F, timeout: Duration, stop: &CancellationToken) -> Outcome<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, FeedError>> + Send + 'static,
{
    let mut task = tokio::spawn(read);
    let finished = tokio::select! {
        () = stop.cancelled() => {
            task.abort();
            return Outcome::Stopped;
        }
        finished = tokio::time::timeout(timeout, &mut task) => finished,
    };
    match finished {
        Err(_) => {
            task.abort();
            Outcome::TimedOut
        }
        Ok(Err(join)) if join.is_panic() => Outcome::Panicked,
        Ok(Err(_)) => Outcome::Stopped,
        Ok(Ok(Err(e))) => Outcome::Failed(e),
        Ok(Ok(Ok(v))) => Outcome::Done(v),
    }
}

/// Count a failed read, logging only when the feed goes from working to failing.
fn count_failure<T>(name: &str, outcome: &Outcome<T>, metrics: &FeedMetrics, failing: &mut bool) {
    let counter = match outcome {
        Outcome::Failed(_) => &metrics.errors,
        Outcome::Panicked => &metrics.panics,
        Outcome::TimedOut => &metrics.timeouts,
        Outcome::Done(_) | Outcome::Stopped => return,
    };
    FeedMetrics::add(counter, 1);
    if !*failing {
        *failing = true;
        match outcome {
            Outcome::Failed(e) => tracing::warn!(feed = name, error = %e, "feed read failed"),
            other => tracing::warn!(feed = name, outcome = other.label(), "feed read failed"),
        }
    }
}

async fn start_position<S: EventSource>(
    config: &FeedConfig,
    source: &Arc<S>,
    metrics: &FeedMetrics,
    stop: &CancellationToken,
) -> Option<i64> {
    let retry = config.poll_interval.max(Duration::from_millis(500));
    let mut failing = false;
    match config.start {
        Start::After(id) => Some(id),
        Start::AfterNewest => loop {
            let s = Arc::clone(source);
            let outcome = isolated(
                async move { s.high_water().await },
                config.poll_timeout,
                stop,
            )
            .await;
            match outcome {
                Outcome::Done(id) => return Some(id),
                Outcome::Stopped => return None,
                other => count_failure(&config.name, &other, metrics, &mut failing),
            }
            tokio::select! {
                () = stop.cancelled() => return None,
                () = tokio::time::sleep(retry) => {}
            }
        },
    }
}

async fn run<S, K>(
    config: FeedConfig,
    source: Arc<S>,
    sink: K,
    metrics: Arc<FeedMetrics>,
    wake: Arc<Notify>,
    stop: CancellationToken,
) where
    S: EventSource,
    K: EventSink<Row = S::Row>,
{
    let Some(after) = start_position(&config, &source, &metrics, &stop).await else {
        return;
    };
    metrics.cursor.store(after, Relaxed);
    metrics.started.store(true, Relaxed);
    tracing::debug!(feed = %config.name, after, "feed started");

    let mut relay = Relay::new(after);
    let mut last_start: Option<Instant> = None;
    let mut failing = false;
    loop {
        if let Some(gap) = last_start
            .map(|t| config.wake_gap.saturating_sub(t.elapsed()))
            .filter(|g| !g.is_zero())
        {
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep(gap) => {}
            }
        }
        last_start = Some(Instant::now());

        let span = tracing::debug_span!(
            "feed.poll",
            feed = %config.name,
            outcome = tracing::field::Empty,
            rows = tracing::field::Empty,
        );
        let mut delivered = 0usize;
        let mut after = relay.cursor();
        for page in 0..MAX_PAGES {
            let s = Arc::clone(&source);
            let outcome = isolated(
                async move { s.poll(after).await },
                config.poll_timeout,
                &stop,
            )
            .await;
            span.record("outcome", outcome.label());
            let batch = match outcome {
                Outcome::Stopped => return,
                Outcome::Done(batch) => batch,
                other => {
                    count_failure(&config.name, &other, &metrics, &mut failing);
                    break;
                }
            };
            if failing {
                failing = false;
                tracing::info!(feed = %config.name, "feed reads recovered");
            }
            let read = batch.rows.len();
            let last = batch.rows.iter().map(|r| r.stamp().id).max();
            let fresh = if page == 0 {
                relay.absorb(batch, config.commit_grace)
            } else {
                relay.absorb_beyond(batch)
            };
            let progressed = !fresh.is_empty();
            delivered += fresh.len();
            for row in fresh {
                let counter = if sink.publish(row) > 0 {
                    &metrics.sent
                } else {
                    &metrics.dropped
                };
                FeedMetrics::add(counter, 1);
            }
            // A read made only of rows already sent (still inside the grace) hides what is
            // beyond it: read the next page now rather than waiting for them to settle.
            match last {
                Some(last) if read > 0 && !progressed => after = last,
                _ => break,
            }
        }
        span.record("rows", delivered);
        metrics.cursor.store(relay.cursor(), Relaxed);
        sink.reap();
        metrics.poll_finished();
        drop(span);

        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = wake.notified() => {}
            () = tokio::time::sleep(config.poll_interval) => {}
        }
    }
}
