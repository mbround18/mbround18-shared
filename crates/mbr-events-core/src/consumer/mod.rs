//! [`ConsumerSpec`] and [`ConsumerLoop`]: a durable consumer with the ack/nak/term/dead-letter
//! semantics of `contracts/consumer-loop.md`, running on any [`Publisher`] + [`Subscriber`].

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{FutureExt as _, StreamExt as _};
use mbr_health::Readiness;
use mbr_testkit::{Clock, SystemClock};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::{JoinError, JoinSet};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, Span, debug, error, info, warn};

use crate::delivery::{Handler, HandlerContext, RawDelivery};
use crate::error::{EventsError, Result};
use crate::event::Event;
use crate::headers::HeaderMap;
use crate::ports::{Publisher, RawDeliveries, Subscriber};

mod dead_letter;
mod decide;
mod spec;

pub use dead_letter::{MAX_DETAIL_BYTES, build as build_dead_letter};
pub use decide::{Decision, HandlerResult, Policy, decide};
pub use spec::{
    ConsumerSpec, ConsumerSpecBuilder, DEFAULT_ACK_WAIT, DEFAULT_BATCH_SIZE, DEFAULT_CONCURRENCY,
    DEFAULT_DRAIN_TIMEOUT, DEFAULT_ENV_PREFIX, DEFAULT_EXPIRES, DEFAULT_MAX_DELIVER,
};

/// Delays between resubscribe attempts after the subscription fails or ends; clamps to the last.
pub const RESUBSCRIBE_BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// Delay before the `n`-th (1-based) resubscribe attempt.
#[must_use]
pub fn resubscribe_delay(attempt: u32) -> Duration {
    let index = (attempt.max(1) as usize - 1).min(RESUBSCRIBE_BACKOFF.len() - 1);
    RESUBSCRIBE_BACKOFF[index]
}

/// Hook run inside the `events.consume` span before the handler, with the delivery's headers;
/// `mbr-events-nats` installs trace-context extraction here.
pub type TraceHook = Arc<dyn Fn(&HeaderMap) + Send + Sync>;

/// Marker for a builder slot that has not been filled.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unset;

/// A running durable consumer. Build with [`ConsumerLoop::builder`], start with
/// [`ConsumerLoop::run`].
pub struct ConsumerLoop<B, H, T> {
    bus: B,
    spec: ConsumerSpec,
    handler: H,
    readiness: Option<Readiness>,
    clock: Arc<dyn Clock>,
    system: &'static str,
    trace_hook: Option<TraceHook>,
    _event: PhantomData<fn() -> T>,
}

/// Typestate builder: `bus`, `spec` and `handler` must be set before `finish()` exists.
pub struct ConsumerLoopBuilder<B, S, H, T> {
    bus: B,
    spec: S,
    handler: H,
    readiness: Option<Readiness>,
    clock: Arc<dyn Clock>,
    system: &'static str,
    trace_hook: Option<TraceHook>,
    _event: PhantomData<fn() -> T>,
}

impl ConsumerLoop<Unset, Unset, ()> {
    /// Start building a loop.
    #[must_use]
    pub fn builder() -> ConsumerLoopBuilder<Unset, Unset, Unset, ()> {
        ConsumerLoopBuilder {
            bus: Unset,
            spec: Unset,
            handler: Unset,
            readiness: None,
            clock: Arc::new(SystemClock),
            system: "nats",
            trace_hook: None,
            _event: PhantomData,
        }
    }
}

impl<B, S, H, T> ConsumerLoopBuilder<B, S, H, T> {
    /// The bus to subscribe on (and to publish dead-letters to).
    pub fn bus<B2>(self, bus: B2) -> ConsumerLoopBuilder<B2, S, H, T>
    where
        B2: Publisher + Subscriber + Send + Sync + 'static,
    {
        ConsumerLoopBuilder {
            bus,
            spec: self.spec,
            handler: self.handler,
            readiness: self.readiness,
            clock: self.clock,
            system: self.system,
            trace_hook: self.trace_hook,
            _event: PhantomData,
        }
    }

    /// The consumer definition.
    pub fn spec(self, spec: ConsumerSpec) -> ConsumerLoopBuilder<B, ConsumerSpec, H, T> {
        ConsumerLoopBuilder {
            bus: self.bus,
            spec,
            handler: self.handler,
            readiness: self.readiness,
            clock: self.clock,
            system: self.system,
            trace_hook: self.trace_hook,
            _event: PhantomData,
        }
    }

    /// The business logic. Name the event type when the handler is generic over it:
    /// `.handler::<OrderPlaced, _>(h)`.
    pub fn handler<T2: Event, H2: Handler<T2>>(
        self,
        handler: H2,
    ) -> ConsumerLoopBuilder<B, S, H2, T2> {
        ConsumerLoopBuilder {
            bus: self.bus,
            spec: self.spec,
            handler,
            readiness: self.readiness,
            clock: self.clock,
            system: self.system,
            trace_hook: self.trace_hook,
            _event: PhantomData,
        }
    }

    /// Flip `consumer:<durable>` while subscribed and record `last_cycle`. The flag must be
    /// declared in [`Readiness::flags`]; an undeclared flag is logged once and ignored.
    #[must_use]
    pub fn readiness(mut self, readiness: Readiness) -> Self {
        self.readiness = Some(readiness);
        self
    }

    /// Clock for `Mbr-Dead-Lettered-At` (defaults to the system clock).
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Value of the `messaging.system` span attribute (defaults to `"nats"`).
    #[must_use]
    pub const fn system(mut self, system: &'static str) -> Self {
        self.system = system;
        self
    }

    /// Run `hook` inside the consume span before the handler (trace-context extraction).
    #[must_use]
    pub fn trace_hook(mut self, hook: impl Fn(&HeaderMap) + Send + Sync + 'static) -> Self {
        self.trace_hook = Some(Arc::new(hook));
        self
    }
}

impl<B, H, T> ConsumerLoopBuilder<B, ConsumerSpec, H, T>
where
    B: Publisher + Subscriber + Send + Sync + 'static,
    H: Handler<T>,
    T: Event,
{
    /// Finish building. Validation happens in [`ConsumerLoop::run`].
    #[must_use]
    pub fn finish(self) -> ConsumerLoop<B, H, T> {
        ConsumerLoop {
            bus: self.bus,
            spec: self.spec,
            handler: self.handler,
            readiness: self.readiness,
            clock: self.clock,
            system: self.system,
            trace_hook: self.trace_hook,
            _event: PhantomData,
        }
    }
}

impl<B, H, T> fmt::Debug for ConsumerLoop<B, H, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsumerLoop")
            .field("spec", &self.spec)
            .field("system", &self.system)
            .field("readiness", &self.readiness.is_some())
            .finish_non_exhaustive()
    }
}

impl<B, S, H, T> fmt::Debug for ConsumerLoopBuilder<B, S, H, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsumerLoopBuilder")
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// State shared with every in-flight message task.
struct Shared<B, H> {
    bus: B,
    handler: H,
    spec: ConsumerSpec,
    clock: Arc<dyn Clock>,
    system: &'static str,
    trace_hook: Option<TraceHook>,
    cancel: CancellationToken,
}

/// Readiness flag bound to this loop, or `None` when not wired / not declared.
struct Flag {
    readiness: Readiness,
    name: String,
}

impl Flag {
    fn new(readiness: Option<Readiness>, spec: &ConsumerSpec) -> Option<Self> {
        let readiness = readiness?;
        let name = spec.flag_name();
        if readiness.declared(&name) {
            Some(Self { readiness, name })
        } else {
            warn!(flag = %name, "readiness flag not declared; consumer readiness not reported");
            None
        }
    }

    fn set(this: Option<&Self>, value: bool) {
        if let Some(f) = this {
            f.readiness.set(&f.name, value);
        }
    }

    fn cycle(this: Option<&Self>) {
        if let Some(f) = this {
            f.readiness.last_cycle(Instant::now());
        }
    }
}

impl<B, H, T> ConsumerLoop<B, H, T>
where
    B: Publisher + Subscriber + Send + Sync + 'static,
    H: Handler<T>,
    T: Event,
{
    /// Consume until `shutdown` resolves, then drain in-flight handlers for
    /// `spec.drain_timeout`.
    ///
    /// Subscription failures that are retryable (`Unavailable`, `Timeout`) and a delivery
    /// stream that ends are retried forever with [`RESUBSCRIBE_BACKOFF`]; the readiness flag is
    /// `false` while resubscribing.
    ///
    /// # Errors
    /// Only for unrecoverable setup problems: `Config`, `Subject`, `StreamConflict` and other
    /// non-retryable subscribe errors.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send) -> Result<()> {
        self.spec.validate()?;
        let flag = Flag::new(self.readiness, &self.spec);
        let durable = self.spec.durable.clone();
        let concurrency = self.spec.concurrency.max(1);
        let drain_timeout = self.spec.drain_timeout;
        let cycle_every = self.spec.expires.max(Duration::from_millis(100));
        let shared = Arc::new(Shared {
            bus: self.bus,
            handler: self.handler,
            spec: self.spec,
            clock: self.clock,
            system: self.system,
            trace_hook: self.trace_hook,
            cancel: CancellationToken::new(),
        });
        let semaphore = Arc::new(Semaphore::new(concurrency));
        let mut tasks: JoinSet<()> = JoinSet::new();
        let shutdown = shutdown.fuse();
        tokio::pin!(shutdown);

        let Some(mut stream) = subscribe(&shared, flag.as_ref(), &mut shutdown).await? else {
            return Ok(());
        };
        let mut cycle = tokio::time::interval(cycle_every);
        cycle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            while let Some(Some(result)) = tasks.try_join_next().map(Some) {
                log_join(result);
            }
            let permit = tokio::select! {
                biased;
                () = &mut shutdown => break,
                permit = Arc::clone(&semaphore).acquire_owned() => match permit {
                    Ok(p) => p,
                    Err(_) => break,
                },
            };
            let next = tokio::select! {
                biased;
                () = &mut shutdown => break,
                _ = cycle.tick() => {
                    Flag::cycle(flag.as_ref());
                    drop(permit);
                    continue;
                }
                next = stream.next() => next,
            };
            if let Some(delivery) = next {
                Flag::cycle(flag.as_ref());
                tasks.spawn(process::<B, H, T>(Arc::clone(&shared), delivery, permit));
            } else {
                drop(permit);
                warn!(durable = %durable, "delivery stream ended; resubscribing");
                Flag::set(flag.as_ref(), false);
                match subscribe(&shared, flag.as_ref(), &mut shutdown).await? {
                    Some(s) => stream = s,
                    None => break,
                }
            }
        }

        Flag::set(flag.as_ref(), false);
        shared.cancel.cancel();
        drop(stream);
        let in_flight = tasks.len();
        debug!(durable = %durable, in_flight, "draining consumer loop");
        let drained = tokio::time::timeout(drain_timeout, async {
            while let Some(result) = tasks.join_next().await {
                log_join(result);
            }
        })
        .await;
        if drained.is_err() {
            warn!(
                durable = %durable,
                in_flight = tasks.len(),
                drain_timeout_ms = ms(drain_timeout),
                "drain timed out; leaving in-flight deliveries unacked for redelivery"
            );
            tasks.abort_all();
        }
        Ok(())
    }
}

fn log_join(result: std::result::Result<(), JoinError>) {
    if let Err(e) = result
        && !e.is_cancelled()
    {
        error!(error = %e, "consumer task failed");
    }
}

/// Subscribe with [`RESUBSCRIBE_BACKOFF`] until it works, the error is unrecoverable, or
/// `shutdown` resolves (`Ok(None)`).
async fn subscribe<B, H>(
    shared: &Shared<B, H>,
    flag: Option<&Flag>,
    shutdown: &mut (impl Future<Output = ()> + Send + Unpin),
) -> Result<Option<RawDeliveries>>
where
    B: Publisher + Subscriber,
    H: Send + Sync,
{
    let spec = shared.spec.subscribe_spec();
    let mut attempt: u32 = 0;
    loop {
        match shared.bus.subscribe_raw(spec.clone()).await {
            Ok(stream) => {
                if attempt > 0 {
                    info!(durable = %spec.durable, attempt, "resubscribed");
                }
                Flag::set(flag, true);
                Flag::cycle(flag);
                return Ok(Some(stream));
            }
            Err(e) if e.is_retryable() => {
                attempt = attempt.saturating_add(1);
                let delay = resubscribe_delay(attempt);
                if attempt == 1 {
                    warn!(durable = %spec.durable, error = %e, "subscribe failed; retrying");
                }
                tokio::select! {
                    () = &mut *shutdown => return Ok(None),
                    () = tokio::time::sleep(delay) => {}
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Guard that aborts the handler task if the processing task is itself aborted (drain timeout).
struct AbortOnDrop(Option<tokio::task::AbortHandle>);

impl AbortOnDrop {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            h.abort();
        }
    }
}

/// Handle one delivery end to end: decode, run the handler (with progress ticks), decide, act.
async fn process<B, H, T>(
    shared: Arc<Shared<B, H>>,
    delivery: RawDelivery,
    permit: OwnedSemaphorePermit,
) where
    B: Publisher + Subscriber + Send + Sync + 'static,
    H: Handler<T>,
    T: Event,
{
    let span = tracing::info_span!(
        "events.consume",
        messaging.system = shared.system,
        messaging.operation.type = "process",
        messaging.destination.name = %delivery.raw.subject,
        messaging.message.id = %delivery.raw.id,
        messaging.nats.delivery_attempt = delivery.attempt,
        messaging.nats.stream_sequence = delivery.stream_sequence,
        messaging.consumer.group.name = %shared.spec.durable,
        events_consume_duration_ms = tracing::field::Empty,
        otel.status_code = tracing::field::Empty,
    );
    if let Some(hook) = &shared.trace_hook {
        span.in_scope(|| hook(&delivery.headers));
    }
    let started = Instant::now();
    let result = run_handler::<B, H, T>(&shared, &delivery, &span).await;
    let Some(result) = result else {
        return; // aborted during drain: leave unacked
    };
    let decision = decide(
        Policy {
            max_deliver: shared.spec.max_deliver,
            dead_letter: shared.spec.dead_letter,
            backoff: &shared.spec.backoff,
        },
        delivery.attempt,
        result,
    );
    act(&shared, &delivery, decision)
        .instrument(span.clone())
        .await;
    span.record("events_consume_duration_ms", ms(started.elapsed()));
    drop(permit);
}

/// Decode and run the handler in its own task, ticking `progress()` every `ack_wait / 2`.
/// `None` when the handler task was aborted (shutdown past the drain deadline).
async fn run_handler<B, H, T>(
    shared: &Arc<Shared<B, H>>,
    delivery: &RawDelivery,
    span: &Span,
) -> Option<HandlerResult>
where
    B: Publisher + Subscriber + Send + Sync + 'static,
    H: Handler<T>,
    T: Event,
{
    let envelope = match delivery.raw.decode::<T>() {
        Ok(env) => env,
        Err(e) => return Some(HandlerResult::Deserialize(e.to_string())),
    };
    let ctx = HandlerContext::new(
        delivery.attempt,
        delivery.stream_sequence,
        delivery.headers.clone(),
        shared.cancel.child_token(),
    );
    let task_shared = Arc::clone(shared);
    let mut handle = tokio::spawn(
        async move { task_shared.handler.handle(envelope, ctx).await }.instrument(span.clone()),
    );
    let mut guard = AbortOnDrop(Some(handle.abort_handle()));
    let mut ticker = tokio::time::interval(progress_period(shared.spec.ack_wait));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate
    let joined = loop {
        tokio::select! {
            joined = &mut handle => break joined,
            _ = ticker.tick() => {
                if let Err(e) = delivery.ack.progress().await {
                    debug!(error = %e, "progress failed");
                }
            }
        }
    };
    guard.disarm();
    Some(match joined {
        Ok(result) => HandlerResult::Returned(result),
        Err(e) if e.is_panic() => HandlerResult::Panic(panic_message(e)),
        Err(_) => return None,
    })
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn progress_period(ack_wait: Duration) -> Duration {
    (ack_wait / 2).max(Duration::from_millis(50))
}

fn panic_message(e: JoinError) -> String {
    let payload = e.into_panic();
    payload.downcast_ref::<&str>().map_or_else(
        || {
            payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_else(|| "non-string panic payload".to_owned())
        },
        |s| (*s).to_owned(),
    )
}

/// Carry out a [`Decision`], logging the metric fields from the contract.
async fn act<B, H>(shared: &Shared<B, H>, delivery: &RawDelivery, decision: Decision)
where
    B: Publisher,
    H: Send + Sync,
{
    let durable = shared.spec.durable.as_str();
    let subject = delivery.raw.subject.as_str();
    let id = delivery.raw.id;
    let attempt = delivery.attempt;
    match decision {
        Decision::Ack => {
            if let Err(e) = delivery.ack.ack().await {
                warn!(%id, error = %e, "ack failed; broker will redeliver");
            }
            info!(
                events_consumed_total = 1,
                durable, subject, attempt, "consumed"
            );
        }
        Decision::Nak(delay) => {
            if let Err(e) = delivery.ack.nak(Some(delay)).await {
                warn!(%id, error = %e, "nak failed; broker will redeliver");
            }
            info!(
                events_retried_total = 1,
                durable,
                subject,
                attempt,
                delay_ms = ms(delay),
                "retry scheduled"
            );
        }
        Decision::Term { error } => {
            if let Err(e) = delivery.ack.term(error).await {
                warn!(%id, error = %e, "term failed; broker will redeliver");
            }
            warn!(
                events_consumed_total = 1,
                durable,
                subject,
                attempt,
                error,
                "terminated without dead-letter (dead_letter = false)"
            );
        }
        Decision::DeadLetter { error, detail } => {
            let (dead, headers) = build_dead_letter(
                &delivery.raw,
                &delivery.headers,
                error,
                &detail,
                attempt,
                shared.clock.now(),
            );
            match shared.bus.publish_raw(dead, headers).await {
                Ok(_) => {
                    if let Err(e) = delivery.ack.term(error).await {
                        warn!(%id, error = %e, "term failed after dead-letter; broker will redeliver");
                    }
                    warn!(
                        events_dead_lettered_total = 1,
                        durable, subject, attempt, error, "dead-lettered"
                    );
                }
                Err(e) => {
                    let delay = shared.spec.backoff.delay(attempt);
                    error!(
                        %id,
                        durable,
                        subject,
                        attempt,
                        publish_error = %e,
                        "dead-letter publish failed; nak for redelivery"
                    );
                    if let Err(e) = delivery.ack.nak(Some(delay)).await {
                        warn!(%id, error = %e, "nak failed; broker will redeliver");
                    }
                    info!(
                        events_retried_total = 1,
                        durable, subject, attempt, "retry scheduled"
                    );
                }
            }
        }
    }
}

/// Keep `EventsError` in scope for the rustdoc link above.
#[allow(dead_code, reason = "rustdoc link target")]
type _Unused = EventsError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resubscribe_backoff_clamps() {
        assert_eq!(resubscribe_delay(0), Duration::from_secs(1));
        assert_eq!(resubscribe_delay(1), Duration::from_secs(1));
        assert_eq!(resubscribe_delay(2), Duration::from_secs(2));
        assert_eq!(resubscribe_delay(3), Duration::from_secs(4));
        assert_eq!(resubscribe_delay(40), Duration::from_secs(4));
    }

    #[test]
    fn progress_period_is_half_ack_wait_with_floor() {
        assert_eq!(
            progress_period(Duration::from_secs(30)),
            Duration::from_secs(15)
        );
        assert_eq!(
            progress_period(Duration::from_millis(20)),
            Duration::from_millis(50)
        );
    }
}
