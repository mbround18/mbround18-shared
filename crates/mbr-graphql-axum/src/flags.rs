//! Feature `flags`: the request's flag snapshot in every operation's data.

use std::sync::Arc;

use async_graphql::{ObjectType, Request, SubscriptionType};
use http::request::Parts;
use mbr_flags::axum::FlagsSnapshot;
use mbr_flags::{FlagStore, Flags};

use crate::GraphqlAppBuilder;
use crate::context::RequestContext;

struct FlagsContext<F: Flags> {
    store: Arc<FlagStore<F>>,
}

impl<F: Flags> RequestContext for FlagsContext<F> {
    fn extend(&self, parts: &Parts, req: Request) -> Request {
        let snapshot = parts
            .extensions
            .get::<FlagsSnapshot<F>>()
            .cloned()
            .unwrap_or_else(|| FlagsSnapshot(self.store.snapshot()));
        req.data(snapshot)
    }
}

impl<Q, M, S> GraphqlAppBuilder<Q, M, S>
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    /// Put a [`FlagsSnapshot<F>`] in every operation's data: the one `FlagsLayer` put in the
    /// request extensions, else a fresh snapshot of `store`. Resolvers read
    /// `ctx.data::<FlagsSnapshot<F>>()?`. Within one operation every resolver sees the same
    /// values.
    pub fn flags<F: Flags>(mut self, store: Arc<FlagStore<F>>) -> Self {
        self.chain.push(FlagsContext { store });
        self
    }
}
