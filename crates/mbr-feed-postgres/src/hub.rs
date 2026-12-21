//! [`PgListenerHub`]: the one `LISTEN` connection of a process, shared by every channel.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgPoolOptions};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::error::{Error, Result, channel};

/// The `application_name` of the listener's connection, as `pg_stat_activity` shows it.
pub const LISTENER_APPLICATION_NAME: &str = "mbr-feed-listener";

/// Notices buffered per channel subscriber before it lags.
const CHANNEL_CAPACITY: usize = 1024;

/// What a channel's subscribers receive.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Notice {
    /// One notification on the channel, with its payload (at most 8,000 bytes).
    Payload(String),
    /// The connection was lost and is back: notifications sent meanwhile are gone.
    Gap,
}

type Listen = (String, oneshot::Sender<std::result::Result<(), String>>);

struct Inner {
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<Notice>>>>,
    commands: mpsc::UnboundedSender<Listen>,
    control: String,
    pool: PgPool,
    connected: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One `LISTEN` connection for the whole process. Clone it freely; the connection closes when
/// the last clone is dropped.
///
/// The connection comes from its own one-connection pool, built from the application pool's
/// connect options, so it never takes a connection the application needs. When the
/// connection drops, it reconnects with backoff (250 ms doubling to 30 s), listens again on
/// every channel and sends every subscriber [`Notice::Gap`].
#[derive(Clone)]
pub struct PgListenerHub {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for PgListenerHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgListenerHub")
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

fn control_channel() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!(
        "mbr_feed_hub_{:x}_{:x}_{:x}",
        std::process::id(),
        nanos,
        NEXT.fetch_add(1, Relaxed)
    )
}

impl PgListenerHub {
    /// Connect the listener. `pool` is the application's pool: its connect options are reused
    /// for the listener, and it sends the hub's own wake-ups.
    ///
    /// # Errors
    /// [`Error::Connect`] or [`Error::Listen`] when the first connection fails.
    pub async fn start(pool: &PgPool) -> Result<Self> {
        let options = (*pool.connect_options())
            .clone()
            .application_name(LISTENER_APPLICATION_NAME);
        let listen_pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(10))
            .connect_lazy_with(options);
        let mut listener = PgListener::connect_with(&listen_pool)
            .await
            .map_err(Error::Connect)?;
        let control = control_channel();
        listener.listen(&control).await.map_err(|e| Error::Listen {
            channel: control.clone(),
            reason: e.to_string(),
        })?;

        let channels = Arc::new(Mutex::new(HashMap::new()));
        let connected = Arc::new(AtomicBool::new(true));
        let (commands, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(
            listener,
            rx,
            control.clone(),
            Arc::clone(&channels),
            Arc::clone(&connected),
        ));
        Ok(Self {
            inner: Arc::new(Inner {
                channels,
                commands,
                control,
                pool: pool.clone(),
                connected,
                task,
            }),
        })
    }

    /// Receive `channel`'s notifications from now on. The first subscriber of a channel
    /// waits until `LISTEN` has run, so nothing sent after this returns is missed.
    ///
    /// # Errors
    /// [`Error::Identifier`] for a name that is not a plain identifier; [`Error::Listen`] when
    /// `LISTEN` fails; [`Error::Query`] when the hub's wake-up can't be sent.
    pub async fn subscribe(&self, channel_name: &str) -> Result<broadcast::Receiver<Notice>> {
        let channel_name = channel(channel_name, 63)?;
        if let Some(existing) = self.join(channel_name) {
            return Ok(existing);
        }
        let rx = {
            let mut channels = self.channels();
            let (sender, rx) = broadcast::channel(CHANNEL_CAPACITY);
            channels.insert(channel_name.to_owned(), sender);
            rx
        };
        let listen_failed = |reason: String| Error::Listen {
            channel: channel_name.to_owned(),
            reason,
        };
        let (reply, done) = oneshot::channel();
        self.inner
            .commands
            .send((channel_name.to_owned(), reply))
            .map_err(|_| listen_failed("the hub has stopped".to_owned()))?;
        // The listener task is waiting on the socket: a notification on its control channel
        // wakes it to run the LISTEN, without cancelling a read in progress.
        sqlx::query("SELECT pg_notify($1, '')")
            .bind(&self.inner.control)
            .execute(&self.inner.pool)
            .await
            .map_err(Error::Query)?;
        match done.await {
            Ok(Ok(())) => Ok(rx),
            Ok(Err(reason)) => {
                self.forget(channel_name);
                Err(listen_failed(reason))
            }
            Err(_) => {
                self.forget(channel_name);
                Err(listen_failed("the hub has stopped".to_owned()))
            }
        }
    }

    fn channels(&self) -> std::sync::MutexGuard<'_, HashMap<String, broadcast::Sender<Notice>>> {
        self.inner
            .channels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn join(&self, channel_name: &str) -> Option<broadcast::Receiver<Notice>> {
        self.channels()
            .get(channel_name)
            .map(broadcast::Sender::subscribe)
    }

    fn forget(&self, channel_name: &str) {
        self.channels().remove(channel_name);
    }

    /// Whether the listener's connection is up.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Relaxed)
    }

    /// A health check: degraded while the listener reconnects. Delivery still works on the
    /// feeds' timers meanwhile, so it never fails readiness.
    #[must_use]
    pub fn health(&self) -> HubHealth {
        HubHealth {
            connected: Arc::clone(&self.inner.connected),
        }
    }
}

/// See [`PgListenerHub::health`].
#[derive(Debug, Clone)]
pub struct HubHealth {
    connected: Arc<AtomicBool>,
}

impl mbr_health::HealthCheck for HubHealth {
    fn name(&self) -> &'static str {
        "feed-listener"
    }

    fn check(&self) -> impl std::future::Future<Output = mbr_health::Status> + Send {
        std::future::ready(if self.connected.load(Relaxed) {
            mbr_health::Status::Up
        } else {
            mbr_health::Status::degraded("listener reconnecting")
        })
    }
}

fn send_all(channels: &Mutex<HashMap<String, broadcast::Sender<Notice>>>, notice: &Notice) {
    for sender in channels
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
    {
        let _ = sender.send(notice.clone());
    }
}

async fn run(
    mut listener: PgListener,
    mut commands: mpsc::UnboundedReceiver<Listen>,
    control: String,
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<Notice>>>>,
    connected: Arc<AtomicBool>,
) {
    const FIRST_BACKOFF: Duration = Duration::from_millis(250);
    let mut backoff = FIRST_BACKOFF;
    loop {
        while let Ok((name, reply)) = commands.try_recv() {
            let result = listener.listen(&name).await.map_err(|e| e.to_string());
            let _ = reply.send(result);
        }
        match listener.try_recv().await {
            Ok(Some(notification)) => {
                if notification.channel() == control {
                    continue;
                }
                let sender = channels
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(notification.channel())
                    .cloned();
                if let Some(sender) = sender {
                    let _ = sender.send(Notice::Payload(notification.payload().to_owned()));
                }
            }
            Ok(None) => {
                // sqlx reconnected and listened again on every channel.
                connected.store(true, Relaxed);
                tracing::info!("feed listener reconnected; notifications may have been missed");
                send_all(&channels, &Notice::Gap);
            }
            Err(e) => {
                if connected.swap(false, Relaxed) {
                    tracing::warn!(error = %e, "feed listener lost its connection; retrying");
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
                // LISTEN reconnects first when the connection is gone, then listens again on
                // every channel.
                if listener.listen(&control).await.is_ok() {
                    backoff = FIRST_BACKOFF;
                    connected.store(true, Relaxed);
                    tracing::info!("feed listener reconnected; notifications may have been missed");
                    send_all(&channels, &Notice::Gap);
                }
            }
        }
    }
}
