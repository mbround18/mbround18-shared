//! The executor port (research R7): [`ToolExecutor`], [`FnExecutor`] and, with feature
//! `async-graphql`, [`SchemaExecutor`] for an in-process schema.

use std::future::Future;

use http::request::Parts;
use serde_json::{Map, Value};

use crate::surface::GraphQlTool;

/// One call to run.
#[derive(Debug, Clone, Copy)]
pub struct ToolCall<'a> {
    /// The tool.
    pub tool: &'a GraphQlTool,
    /// The operation text.
    pub document: &'a str,
    /// The supplied arguments, as variables.
    pub variables: &'a Map<String, Value>,
    /// The HTTP request, when served over HTTP.
    pub parts: Option<&'a Parts>,
}

/// A GraphQL error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphQlError {
    /// The message.
    pub message: String,
    /// The response path, as JSON segments.
    pub path: Vec<Value>,
}

/// What an operation returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecResult {
    /// The `data` object, when there is one.
    pub data: Option<Value>,
    /// The errors.
    pub errors: Vec<GraphQlError>,
}

/// Runs a tool's operation.
pub trait ToolExecutor: Send + Sync + 'static {
    /// Run `call` and return its data and errors.
    fn execute(&self, call: ToolCall<'_>) -> impl Future<Output = ExecResult> + Send;
}

/// An executor from a closure, for tests.
pub struct FnExecutor<F>(pub F);

impl<F> ToolExecutor for FnExecutor<F>
where
    F: Fn(ToolCall<'_>) -> ExecResult + Send + Sync + 'static,
{
    fn execute(&self, call: ToolCall<'_>) -> impl Future<Output = ExecResult> + Send {
        std::future::ready((self.0)(call))
    }
}

#[cfg(feature = "async-graphql")]
mod schema {
    use std::sync::Arc;

    use async_graphql::{ObjectType, Request, Schema, SubscriptionType, Variables};
    use http::request::Parts;
    use serde_json::Value;

    use super::{ExecResult, GraphQlError, ToolCall, ToolExecutor};

    type Extend = Arc<dyn Fn(&Parts, Request) -> Request + Send + Sync>;

    /// Runs calls against an in-process async-graphql schema.
    pub struct SchemaExecutor<Q, M, S> {
        schema: Schema<Q, M, S>,
        extend: Option<Extend>,
    }

    impl<Q, M, S> SchemaExecutor<Q, M, S> {
        /// Run calls against `schema`.
        #[must_use]
        pub const fn new(schema: Schema<Q, M, S>) -> Self {
            Self {
                schema,
                extend: None,
            }
        }

        /// Add request data the way the service's `/graphql` route does (for example spec
        /// 033's `GrantContext`), so resolvers and guards see the same caller.
        #[must_use]
        pub fn request_context<C: mbr_graphql_axum::RequestContext>(mut self, context: C) -> Self {
            self.extend = Some(Arc::new(move |parts, req| context.extend(parts, req)));
            self
        }
    }

    impl<Q, M, S> ToolExecutor for SchemaExecutor<Q, M, S>
    where
        Q: ObjectType + 'static,
        M: ObjectType + 'static,
        S: SubscriptionType + 'static,
    {
        async fn execute(&self, call: ToolCall<'_>) -> ExecResult {
            let mut req = Request::new(call.document)
                .variables(Variables::from_json(Value::Object(call.variables.clone())));
            if let (Some(extend), Some(parts)) = (&self.extend, call.parts) {
                req = extend(parts, req);
            }
            let res = self.schema.execute(req).await;
            let data = match res.data {
                async_graphql::Value::Null => None,
                v => v.into_json().ok(),
            };
            let errors = res
                .errors
                .into_iter()
                .map(|e| GraphQlError {
                    message: e.message,
                    path: e
                        .path
                        .into_iter()
                        .map(|seg| match seg {
                            async_graphql::PathSegment::Field(f) => Value::String(f),
                            async_graphql::PathSegment::Index(i) => Value::from(i),
                        })
                        .collect(),
                })
                .collect();
            ExecResult { data, errors }
        }
    }
}

#[cfg(feature = "async-graphql")]
pub use schema::SchemaExecutor;
