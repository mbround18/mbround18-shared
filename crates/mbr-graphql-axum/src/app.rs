//! [`GraphqlApp`] and its builder.

use std::sync::Arc;

use async_graphql::{ObjectType, Schema, SchemaBuilder, SubscriptionType};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{FromRequest as _, Request};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{any, get};
use http::{HeaderValue, Method, StatusCode, header};
use mbr_config::{Lookup, ProcessEnv};

use crate::context::{AcceptAll, ConnectionInitHook, ContextChain, DynInitHook, RequestContext};
use crate::handlers::{playground, post, schema_hash, ws};
use crate::{GraphqlError, GraphqlLimits, Result, toggles};

/// State shared by the handlers.
pub(crate) struct Shared<Q, M, S> {
    pub(crate) schema: Schema<Q, M, S>,
    pub(crate) chain: ContextChain,
    pub(crate) hook: Arc<dyn DynInitHook>,
    pub(crate) introspection: bool,
    pub(crate) playground: bool,
    pub(crate) path: String,
    pub(crate) schema_hash: Option<&'static str>,
    pub(crate) upload: Option<async_graphql::http::MultipartOptions>,
}

/// A finished GraphQL endpoint: the schema with limits applied and the router serving it.
pub struct GraphqlApp<Q, M, S> {
    shared: Arc<Shared<Q, M, S>>,
}

impl<Q, M, S> std::fmt::Debug for GraphqlApp<Q, M, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphqlApp")
            .field("path", &self.shared.path)
            .field("introspection", &self.shared.introspection)
            .field("playground", &self.shared.playground)
            .finish_non_exhaustive()
    }
}

impl<Q, M, S> GraphqlApp<Q, M, S>
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    /// Start from an async-graphql schema builder (before `.finish()`); data and extensions set
    /// on it are kept.
    pub fn builder(schema: SchemaBuilder<Q, M, S>) -> GraphqlAppBuilder<Q, M, S> {
        GraphqlAppBuilder {
            schema,
            limits: None,
            introspection: None,
            playground: None,
            path: "/graphql".to_owned(),
            chain: ContextChain::default(),
            hook: Arc::new(AcceptAll),
            schema_hash: None,
            upload: None,
            lookup: Box::new(ProcessEnv),
        }
    }

    /// The schema, with limits and introspection applied.
    #[must_use]
    pub fn schema(&self) -> &Schema<Q, M, S> {
        &self.shared.schema
    }

    /// The schema's SDL (`Schema::sdl()`), for `export-schema` and contract tests.
    #[must_use]
    pub fn sdl(&self) -> String {
        self.shared.schema.sdl()
    }

    /// The routes: `POST`/`GET <path>` and, with `.schema_hash`, `GET <path>/schema-hash`.
    /// Merge it into the app router inside the 005 hardening layers.
    pub fn router<St: Clone + Send + Sync + 'static>(self) -> Router<St> {
        let shared = self.shared;
        let path = shared.path.clone();
        let mut router = Router::new().route(
            &path,
            any({
                let shared = Arc::clone(&shared);
                move |req: Request| dispatch(Arc::clone(&shared), req)
            }),
        );
        if let Some(hash) = shared.schema_hash {
            let hash_path = format!("{}/schema-hash", path.trim_end_matches('/'));
            router = router.route(
                &hash_path,
                get(move || {
                    std::future::ready(schema_hash::stamp(schema_hash::body(hash), Some(hash)))
                }),
            );
        }
        router
    }
}

async fn dispatch<Q, M, S>(shared: Arc<Shared<Q, M, S>>, req: Request) -> Response
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let hash = shared.schema_hash;
    let resp = match *req.method() {
        Method::POST => {
            let (parts, body) = req.into_parts();
            let mut shell = Request::new(body);
            *shell.headers_mut() = parts.headers.clone();
            *shell.extensions_mut() = parts.extensions.clone();
            match Bytes::from_request(shell, &()).await {
                Ok(bytes) => post::handle(shared, parts, bytes).await,
                Err(rejection) => rejection.into_response(),
            }
        }
        Method::GET => {
            let (parts, _body) = req.into_parts();
            if ws::is_upgrade(&parts) {
                ws::handle(shared, parts).await
            } else if shared.playground {
                playground::page(&shared.path, &parts).into_response()
            } else {
                not_allowed(false)
            }
        }
        _ => not_allowed(shared.playground),
    };
    schema_hash::stamp(resp, hash)
}

fn not_allowed(get_allowed: bool) -> Response {
    let allow = if get_allowed { "GET, POST" } else { "POST" };
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, HeaderValue::from_static(allow))],
    )
        .into_response()
}

/// Configures a [`GraphqlApp`]. Explicit setters win over `GRAPHQL_*` variables, which win
/// over defaults.
#[must_use]
pub struct GraphqlAppBuilder<Q, M, S> {
    schema: SchemaBuilder<Q, M, S>,
    limits: Option<GraphqlLimits>,
    introspection: Option<bool>,
    playground: Option<bool>,
    path: String,
    pub(crate) chain: ContextChain,
    hook: Arc<dyn DynInitHook>,
    schema_hash: Option<&'static str>,
    upload: Option<async_graphql::http::MultipartOptions>,
    lookup: Box<dyn Lookup>,
}

impl<Q, M, S> std::fmt::Debug for GraphqlAppBuilder<Q, M, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphqlAppBuilder")
            .field("path", &self.path)
            .field("limits", &self.limits)
            .field("introspection", &self.introspection)
            .field("playground", &self.playground)
            .finish_non_exhaustive()
    }
}

impl<Q, M, S> GraphqlAppBuilder<Q, M, S>
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    /// Depth and complexity limits; default [`GraphqlLimits::from_env`] at `finish()`.
    pub const fn limits(mut self, limits: GraphqlLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Allow introspection; default `GRAPHQL_INTROSPECTION`, else on in debug builds only.
    pub const fn introspection(mut self, on: bool) -> Self {
        self.introspection = Some(on);
        self
    }

    /// Serve `GraphiQL` on `GET <path>`; default `GRAPHQL_PLAYGROUND`, else off.
    pub const fn playground(mut self, on: bool) -> Self {
        self.playground = Some(on);
        self
    }

    /// Mount path; default `/graphql`.
    pub fn path(mut self, path: &str) -> Self {
        path.clone_into(&mut self.path);
        self
    }

    /// Add an app [`RequestContext`]; runs after [`DefaultContext`](crate::DefaultContext) and
    /// any earlier contexts.
    pub fn request_context(mut self, ctx: impl RequestContext) -> Self {
        self.chain.push(ctx);
        self
    }

    /// Check WebSocket `connection_init` payloads; default [`AcceptAll`].
    pub fn on_connection_init(mut self, hook: impl ConnectionInitHook) -> Self {
        self.hook = Arc::new(hook);
        self
    }

    /// Serve `GET <path>/schema-hash` and add `X-Contract-Hash` to `<path>` responses.
    /// Usually `env!("CONTRACT_SDL_HASH")` from a `build.rs` using `build::sdl_hash`.
    pub const fn schema_hash(mut self, hash: &'static str) -> Self {
        self.schema_hash = Some(hash);
        self
    }

    /// Accept `multipart/form-data` (GraphQL multipart request spec) with these limits.
    #[cfg(feature = "upload")]
    pub const fn upload(mut self, options: async_graphql::http::MultipartOptions) -> Self {
        self.upload = Some(options);
        self
    }

    /// Read `GRAPHQL_*` variables through `lookup` instead of the process environment.
    pub fn lookup(mut self, lookup: impl Lookup + 'static) -> Self {
        self.lookup = Box::new(lookup);
        self
    }

    /// Resolve limits and switches and build the schema.
    ///
    /// # Errors
    /// [`GraphqlError::Config`] for an invalid `GRAPHQL_*` value; [`GraphqlError::Handler`] when
    /// the path does not start with `/`.
    pub fn finish(self) -> Result<GraphqlApp<Q, M, S>> {
        if !self.path.starts_with('/') {
            return Err(GraphqlError::Handler {
                reason: format!("path must start with '/', got {:?}", self.path),
            });
        }
        let limits = match self.limits {
            Some(l) => l,
            None => GraphqlLimits::from_lookup(&*self.lookup)?,
        };
        let introspection = toggles::resolve(
            self.introspection,
            &*self.lookup,
            "GRAPHQL_INTROSPECTION",
            cfg!(debug_assertions),
        )?;
        let playground =
            toggles::resolve(self.playground, &*self.lookup, "GRAPHQL_PLAYGROUND", false)?;
        let mut schema = self
            .schema
            .limit_depth(limits.max_depth.get())
            .limit_complexity(limits.max_complexity.get());
        if !introspection {
            schema = schema
                .disable_introspection()
                .extension(crate::introspection::Refuse);
        }
        Ok(GraphqlApp {
            shared: Arc::new(Shared {
                schema: schema.finish(),
                chain: self.chain,
                hook: self.hook,
                introspection,
                playground,
                path: self.path,
                schema_hash: self.schema_hash,
                upload: self.upload,
            }),
        })
    }
}
