# Contract: RequestContext and connection_init hooks

## RequestContext

```rust
pub trait RequestContext: Send + Sync + 'static {
    fn extend(&self, parts: &http::request::Parts, req: async_graphql::Request) -> async_graphql::Request;
    fn extend_async(&self, parts: &http::request::Parts, req: async_graphql::Request)
        -> impl Future<Output = async_graphql::Request> + Send { async move { self.extend(parts, req) } }
}
```

- Called once per **operation**: each entry of a batch POST, and each `subscribe` message on a WebSocket (with the `Parts` captured at upgrade time).
- Order: `DefaultContext` first, then the app's `request_context`. The app cannot remove what the default inserted (it may overwrite by type).
- `DefaultContext` inserts: `mbr_server_layers::RequestId` (005) if `parts.extensions` holds one — never fabricated; `RequestCache` — always, fresh.
- Typical app impl (nats-map pattern): copy `CurrentPrincipal` (006 `PrincipalLayer`) from `parts.extensions` into `req.data(...)`; fall back to `Principal::Anonymous` when the layer is not mounted.
- `extend_async` is for contexts that must await (session store lookups). It must not perform authorization; it only supplies data for guards/resolvers.
- Errors cannot be returned from the hook by design: reject in a tower layer before the handler (401/403 problem body via 003) or in a resolver guard with `ApiError`.

## on_connection_init (WebSocket)

```rust
pub trait ConnectionInitHook: Send + Sync + 'static {
    fn on_init(&self, payload: serde_json::Value)
        -> impl Future<Output = Result<async_graphql::Data, ConnectionInitError>> + Send;
}
```

- Called once per connection with the `connection_init` payload (`{}` when the client sent none).
- `Ok(data)`: merged into every operation's data on that connection (after `RequestContext`, so hook data wins on type collision).
- `Err(ConnectionInitError { reason })`: socket closed with code `4403`, close reason = `reason` (keep it user-safe; it reaches the browser).
- No `connection_init` within async-graphql's init timeout: connection closed by the library; hook never runs.
- Default hook: `AcceptAll` (empty `Data`), so cookie-based auth through `RequestContext` works without configuration.

## Interaction with 005/006 layers

Outer → inner: 005 `Hardening` (body limit … request-id … CORS … CSRF gate) → 006 `PrincipalLayer` → `FlagsLayer<F>` (optional, 010) → `GraphqlApp` router. The request-id and principal must be *outside* the GraphQL router for `DefaultContext`/app contexts to see them; the quickstart shows this nesting.
