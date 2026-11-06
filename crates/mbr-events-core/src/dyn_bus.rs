//! Object-safe bus handles: `Arc<dyn DynBus>` implements both ports, so a service can be
//! generic over `B: Publisher + Subscriber` and still be handed a runtime-chosen adapter.

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::Result;
use crate::event::RawEnvelope;
use crate::headers::HeaderMap;
use crate::ports::{Publisher, RawDeliveries, Receipt, SubscribeSpec, Subscriber};

/// Object-safe publisher: just the raw method. Blanket-implemented for every [`Publisher`].
pub trait DynPublisher: Send + Sync {
    /// See [`Publisher::publish_raw`].
    fn dyn_publish_raw(
        &self,
        raw: RawEnvelope,
        headers: HeaderMap,
    ) -> BoxFuture<'_, Result<Receipt>>;
}

impl<P: Publisher + ?Sized> DynPublisher for P {
    fn dyn_publish_raw(
        &self,
        raw: RawEnvelope,
        headers: HeaderMap,
    ) -> BoxFuture<'_, Result<Receipt>> {
        self.publish_raw(raw, headers)
    }
}

/// Object-safe publisher + subscriber. Blanket-implemented for every type that is both.
pub trait DynBus: DynPublisher {
    /// See [`Subscriber::subscribe_raw`].
    fn dyn_subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>>;
}

impl<B: Publisher + Subscriber + ?Sized> DynBus for B {
    fn dyn_subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        self.subscribe_raw(spec)
    }
}

impl Publisher for Arc<dyn DynPublisher> {
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>> {
        self.as_ref().dyn_publish_raw(raw, headers)
    }
}

impl Publisher for Arc<dyn DynBus> {
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> BoxFuture<'_, Result<Receipt>> {
        self.as_ref().dyn_publish_raw(raw, headers)
    }
}

impl Subscriber for Arc<dyn DynBus> {
    fn subscribe_raw(&self, spec: SubscribeSpec) -> BoxFuture<'_, Result<RawDeliveries>> {
        self.as_ref().dyn_subscribe_raw(spec)
    }
}

/// Erase a concrete bus into a shared handle.
pub fn boxed_bus<B: Publisher + Subscriber + 'static>(bus: B) -> Arc<dyn DynBus> {
    Arc::new(bus)
}

/// Erase a concrete publisher into a shared handle.
pub fn boxed_publisher<P: Publisher + 'static>(p: P) -> Arc<dyn DynPublisher> {
    Arc::new(p)
}
