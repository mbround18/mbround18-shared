# Contract: Route guard macros

All guard macros are re-exported from `mbr_auth_axum` and apply to `async fn` handlers.

## Grammar

```text
#[require_role("admin")]                       // provider/realm role
#[require_role(realm = "admin")]               // same
#[require_role(client = "keel", role = "deploy")]
#[require_group("/ops")]                       // /ops or any subgroup
#[require_group("/ops", exact)]
#[require_any(role("admin"), group("/ops"), role(client = "keel", role = "deploy"))]
#[require_all(role("admin"), group("/ops"))]   // nesting allowed: any(all(..), ..)
```

Several attributes on one function are ANDed. Invalid group paths, empty names and empty `any`/`all` are compile errors, spanned on the literal.

## Expansion

The macro adds the first parameter `_: ::mbr_auth_axum::Guard<__mbr_req_<fn>_<n>>`, where the marker type implements `RequirementMarker`, and registers an `AuditEntry` via `inventory`. The function body is unchanged.

## Tower equivalent

```rust
Router::new()
    .route("/admin", get(h))
    .route_layer(RequireLayer::new(auth.clone(), Requirement::role("admin")).named("/admin"));
```

## Principal resolution (FR-018/FR-019)

The principal is resolved in this order:
1. A session cookie: effective memberships are the session identity's memberships merged with the assigned set.
2. Bearer claims, if `BearerLayer` inserted them: memberships are mapped from the raw claims with `AuthState.bearer_memberships`.
3. An API key: empty memberships.

## Responses

| Condition | Status | Body `code` | Extra |
|---|---|---|---|
| No principal | 401 | `unauthenticated` | `loginUrl` |
| Role requirement failed | 403 | `insufficient_role` | none; no role names |
| Group requirement failed | 403 | `insufficient_group` | none; no group names |

The body uses the standard `mbr-errors` shape: `{code, message, requestId?}`. On denial, the handler and its body extractors never run.

## Startup audit (FR-021)

`mbr_auth_axum::routes()` emits one `info!` (target `mbr_auth::audit`) per entry: `handler=<module::fn> requirement=<display> approval=<mode|none>`. `RequireLayer::named(label)` logs its own line, carrying `route=<label>`, when it is called.
