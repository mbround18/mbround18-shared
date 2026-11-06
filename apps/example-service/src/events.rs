//! Events: `OrderPlaced` published from `POST /orders`, consumed by the `mailer` loop.
//!
//! `main.rs` picks the bus (`NATS_URL` → `JetStream`; unset in debug builds → in-memory) and
//! owns the stream and the consumer task. This module is transport-agnostic: it only sees
//! `mbr_events_core` ports, so `tests/http.rs` drives it against `Memory`.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use mbr_config::StartError;
use mbr_errors::ApiError;
use mbr_events_core::consumer::ConsumerSpec;
use mbr_events_core::{
    ConsumerLoop, DynPublisher, Envelope, Event, HandlerContext, HandlerError, Outcome,
    Publisher as _,
};
use mbr_events_nats::{Bus, StreamSpec};
use mbr_health::Readiness;
use mbr_testkit::Clock;
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;
use tracing::info;

/// Stream every `orders.*` event lands in.
pub const STREAM: &str = "ORDERS";
/// Durable name of the mailer consumer; its readiness flag is `consumer:mailer`.
pub const MAILER: &str = "mailer";
/// The readiness flag the mailer loop owns (see `mbr_events_core::consumer::ConsumerSpec::flag_name`).
pub const MAILER_FLAG: &str = "consumer:mailer";

/// An order was accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderPlaced {
    /// Order id, chosen by the client.
    pub order_id: String,
    /// Total in cents.
    pub total_cents: u64,
}

impl Event for OrderPlaced {
    const SUBJECT: &'static str = "orders.placed";
}

/// The `ORDERS` stream: `orders.>` with the crate defaults (file storage, dead letters on).
#[must_use]
pub fn stream_spec() -> StreamSpec {
    StreamSpec::new(STREAM, ["orders.>"])
}

/// The mailer's consumer: durable, filtered to `orders.placed`, five attempts then dead-letter.
///
/// # Errors
/// Never for the constants used here; surfaced as the builder's own validation error.
pub fn mailer_spec() -> mbr_events_core::Result<ConsumerSpec> {
    ConsumerSpec::builder(STREAM, MAILER)
        .filter(OrderPlaced::SUBJECT)
        .max_deliver(5)
        .finish()
}

/// What `POST /orders` needs: somewhere to publish and a clock for `occurred_at`.
#[derive(Clone)]
pub struct EventsState {
    /// Erased publisher (NATS or memory).
    pub publisher: Arc<dyn DynPublisher>,
    /// Clock stamped into every envelope.
    pub clock: Arc<dyn Clock>,
}

/// `POST /orders` → publish [`OrderPlaced`], answer `202` with the envelope id.
pub fn routes(state: EventsState) -> Router {
    Router::new()
        .route("/orders", post(place_order))
        .with_state(state)
}

#[derive(Debug, Serialize)]
struct Accepted {
    id: uuid::Uuid,
    duplicate: bool,
}

async fn place_order(
    State(state): State<EventsState>,
    Json(order): Json<OrderPlaced>,
) -> Result<(axum::http::StatusCode, Json<Accepted>), ApiError> {
    if order.order_id.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_order",
            "order_id must not be empty",
        ));
    }
    let envelope = Envelope::new(state.clock.as_ref(), order);
    let receipt = state
        .publisher
        .publish(&envelope)
        .await
        .map_err(|e| ApiError::internal(std::io::Error::other(e)))?;
    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(Accepted {
            id: receipt.id,
            duplicate: receipt.duplicate,
        }),
    ))
}

/// The mailer handler: logs the order (a real service would render and send an email).
///
/// # Errors
/// `Permanent` for a zero total, so the dead-letter path is exercised end to end.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the Handler contract hands over owned values"
)]
pub fn mailer(
    envelope: Envelope<OrderPlaced>,
    ctx: HandlerContext,
) -> impl Future<Output = Result<Outcome, HandlerError>> + Send {
    std::future::ready(deliver(&envelope, &ctx))
}

fn deliver(
    envelope: &Envelope<OrderPlaced>,
    ctx: &HandlerContext,
) -> Result<Outcome, HandlerError> {
    if envelope.payload.total_cents == 0 {
        return Err(HandlerError::permanent(std::io::Error::other(
            "zero-total order cannot be invoiced",
        )));
    }
    info!(
        order_id = %envelope.payload.order_id,
        total_cents = envelope.payload.total_cents,
        attempt = ctx.attempt,
        "mailer: order confirmation sent"
    );
    Ok(Outcome::Ack)
}

/// Declare the readiness flags a service with the mailer needs.
#[must_use]
pub fn readiness() -> Readiness {
    Readiness::flags(&["synced", MAILER_FLAG])
}

/// Start the mailer `ConsumerLoop` on whichever bus was chosen.
///
/// The task owns [`MAILER_FLAG`] in `readiness` (true while polling, false once stopped) and
/// ends when `shutdown` resolves. Await the handle after the HTTP listener drained, before
/// draining NATS.
///
/// # Errors
/// `StartError::other` when the consumer spec fails validation.
pub fn spawn_mailer(
    bus: &Bus,
    readiness: Readiness,
    clock: Arc<dyn Clock>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<JoinHandle<mbr_events_core::Result<()>>, StartError> {
    let spec = mailer_spec().map_err(StartError::other)?;
    Ok(match bus {
        Bus::Nats(nats) => {
            let consumer = nats
                .consumer_loop(spec)
                .handler::<OrderPlaced, _>(mailer)
                .readiness(readiness)
                .finish();
            tokio::spawn(consumer.run(shutdown))
        }
        Bus::Memory(mem) => {
            let consumer = ConsumerLoop::builder()
                .bus(mem.clone())
                .spec(spec)
                .handler::<OrderPlaced, _>(mailer)
                .readiness(readiness)
                .clock(clock)
                .finish();
            tokio::spawn(consumer.run(shutdown))
        }
    })
}
