//! The GraphQL schema, served at `/graphql`. Yours to edit.

use std::sync::Arc;

use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use mbr_graphql_axum::{GraphqlApp, GraphqlError, GraphqlLimits};

/// Query root.
pub(crate) struct Query;

#[allow(clippy::unused_async, reason = "async-graphql resolvers are async")]
#[Object]
impl Query {
    /// Greets `name` (default `world`).
    #[allow(clippy::unused_async_trait_impl, reason = "async-graphql resolvers must be async")]
    async fn hello(&self, name: Option<String>) -> async_graphql::Result<String> {
        let name = name.unwrap_or_else(|| "world".to_owned());
        Ok(roanoke_core::greet(&name)?)
    }
}

/// `/graphql` with limits from `GRAPHQL_*`.
///
/// # Errors
///
/// [`GraphqlError`] for a bad `GRAPHQL_*` value.
pub(crate) fn router(flags: Arc<mbr_flags::FlagStore<crate::flags::Flags>>) -> Result<axum::Router, GraphqlError> {
    Ok(GraphqlApp::builder(Schema::build(Query, EmptyMutation, EmptySubscription))
        .limits(GraphqlLimits::from_env()?)
        .flags(flags)
        .finish()?
        .router())
}
