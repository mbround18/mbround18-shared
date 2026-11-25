# Data Model: 016 Declarative Auth Provider Wiring

Types are grouped by crate. "Breaking" marks changes to existing public struct literals (see plan, Complexity Tracking).

## mbr-auth-core

### RoleScope / ScopedRole

| Field | Type | Notes |
|---|---|---|
| `ScopedRole.name` | `String` | Non-empty, case preserved. |
| `ScopedRole.scope` | `RoleScope` | `Provider` for a realm or global role. `Resource(String)` for a client role (Keycloak client id) or a Discord guild id. |

`Ord` derives give a stable order. Serialized form: `{"name":"deploy","scope":{"resource":"keel"}}` or `{"name":"admin","scope":"provider"}`.

### GroupPath

- A newtype over `String`, always normalized (research R3).
- `GroupPath::parse(&str) -> Result<GroupPath, InvalidGroupPath>`; `is_within(&GroupPath) -> bool`.
- Serialized as a plain string.

### Memberships

| Field | Type | Notes |
|---|---|---|
| `roles` | `BTreeSet<ScopedRole>` | Deduplicated. |
| `groups` | `BTreeSet<GroupPath>` | Deduplicated. |

- Methods: `is_empty`, `merge(&Memberships)`, `has_role(name, &RoleScope)`, `in_group(&GroupPath, exact: bool)`.
- Validation: each set is capped at `MembershipMapping.max_roles` / `max_groups` (default 256). Extra entries are dropped in sorted order, with one `warn!` per sign-in (FR-016).
- Lifecycle: built at sign-in and refreshed at every provider sign-in. It is stored inside `auth_users.identity` (the snapshot) and copied into each `Session.identity`.

### Identity (changed, breaking literal)

Gains `memberships: Memberships` (`#[serde(default, skip_serializing_if = "Memberships::is_empty")]`) and derives `Default`. Old serialized identities deserialize with empty memberships.

### MembershipMapping

| Field | Type | Default | Notes |
|---|---|---|---|
| `realm_roles` | `Vec<String>` (claim paths) | `[]` | Dotted path; an array of strings is read as provider-scope roles. |
| `client_roles` | `Option<String>` (claim path to object) | `None` | Each `{<client>: {roles: [..]}}` entry becomes `Resource(<client>)` roles. |
| `client_filter` | `Vec<String>` | `[]` | Empty means all clients. |
| `groups` | `Vec<String>` (claim paths) | `[]` | Arrays of strings are normalized to `GroupPath`; invalid entries are skipped with a `debug!`. |
| `max_roles` / `max_groups` | `usize` | 256 / 256 | |

Presets:

- `keycloak()`: `realm_roles = ["realm_access.roles"]`, `client_roles = Some("resource_access")`, `groups = ["groups"]`.
- `generic()`: `realm_roles = ["roles"]`, `groups = ["groups"]`.
- `none()`.

### ClaimsConfig (changed, breaking literal)

Gains `memberships: MembershipMapping` (`#[serde(default)]`). `ClaimsConfig::keycloak()` uses `MembershipMapping::keycloak()`. `map_identity` fills `Identity.memberships`.

### Requirement

```text
Requirement = Role { name, scope: RoleScope }   // realm/provider or client
            | Group { path: GroupPath, exact: bool }
            | Any(Vec<Requirement>)             // non-empty
            | All(Vec<Requirement>)             // non-empty
```

- `evaluate(&Memberships) -> Result<(), Denial>`.
- `Denial { kind: DenialKind::{Role, Group} }`. It carries no names, so it cannot leak them in a response.
- For `Any`, the denial kind comes from the first child. For `All`, it comes from the first failing child.
- `Display` gives the audit form, e.g. `all(role(realm:admin), group(/ops))`.

### ChallengeKind (changed)

Adds `PasskeyApproval` (`passkey_approval`) and `ApprovalWindow` (`approval_window`).

`ChallengeStore::peek(id) -> Result<Option<Challenge>, StoreError>` is a provided method.

### ApprovalBinding (stored as the `PasskeyApproval` challenge payload, JSON)

| Field | Type | Notes |
|---|---|---|
| `user` | `UserId` | Must equal the session user on consume. |
| `session` | `String` | Hex SHA-256 of the session token hash. |
| `digest` | `String` | Hex action digest (contracts/http-approval.md). |
| `mode` | `"request" \| "window"` | |
| `window_secs` | `u32` | Present when mode is `window`. |
| `webauthn` | opaque | The serialized `PasskeyAuthentication` state from `mbr-auth-passkeys`. |

State transitions: `issued`, then either `consumed` (an atomic take, at most once) or `expired` (TTL reached). On window-mode consume, an `ApprovalWindow` record with id `win.<hex sha256 of the session token hash>.<first 16 hex of sha256(matched route)>` is created (any stale row with that id is taken first), with `user_id` set and `expires_at = now + window`. One window covers one route in one session. It is read with `peek` and expires naturally.

### PendingLogin (changed)

Gains `provider: Option<String>` (`#[serde(default)]`). Its absence is accepted only when exactly one provider is registered (legacy rows in flight).

### UserDirectory (changed)

Gains two provided methods:

- `assigned(&UserId) -> Result<Memberships, StoreError>` (default `Ok(empty)`)
- `assign(&UserId, Memberships) -> Result<(), StoreError>` (default `Err(Unsupported)`)

Effective memberships for a session are the snapshot merged with the assigned set (FR-040).

## mbr-auth-providers

### ProviderKind

`Oidc { preset: OidcPreset::{Keycloak, Generic, Google} } | GitHub | Discord | Passkeys`

### ProviderSpec

`{ id: &'static str, display_name: &'static str, kind: ProviderKind }`. Ids match `^[a-z][a-z0-9-]{0,31}$` and are unique per declaration. The macro checks both at compile time, and the loader re-checks them for hand-written specs.

### Declaration (trait)

`const SPECS: &'static [ProviderSpec];` implemented by the macro.

### LoadedProviders

`Vec<LoadedProvider { spec: ProviderSpec, provider: Option<Arc<dyn Provider>> }>` plus `passkeys: bool`. Passkeys have no `Provider`, which is why `provider` is an `Option`. Only enabled providers are included.

### ProviderLoadError (`#[non_exhaustive]`)

- `Config(Vec<ConfigProblem { var: String, reason: String }>)`
- `NoneEnabled`
- `Discovery { id, source }`
- `InvalidSpec(String)`

Display never contains values.

## mbr-auth-axum

| Type | Purpose |
|---|---|
| `ProviderRegistry` / `RegisteredProvider { id, display_name, kind, provider }` | Inside `AuthState`. Ordered, ids unique. |
| `AuthedUser { user, memberships, via: Principal::{Session, Bearer, ApiKey} }` | Extractor. Effective memberships for the request (FR-018). |
| `Guard<R: RequirementMarker>` | Zero-sized extractor that evaluates `R::requirement()`. |
| `RequireLayer` | Tower layer for a `Requirement`, with an optional `named(label)` for the audit. |
| `ApprovalSpec { mode, ttl, body_limit, unbound_body: bool, exempt_bearer_roles: Vec<ScopedRole> }` | Validated at construction: TTL ≤ 10 min, window ≤ 15 min. |
| `ApprovalLayer` | Tower layer for an `ApprovalSpec`. |
| `AuditEntry { handler: &'static str, requirement: fn() -> &'static Requirement, approval: Option<fn() -> ApprovalSpec> }` | Collected via `inventory`. |
