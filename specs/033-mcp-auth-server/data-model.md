# Data model: mbr-auth-server

All times are UTC from the injected `Clock`. Every secret value (token, code, verifier) is stored only as a `TokenHash` (SHA-256 hex) and travels as `SecretString`.

## Client

| Field | Type | Rules |
|---|---|---|
| `id` | string | Dynamic: 32 random base64url characters. Metadata document: the `https` URL itself, at most 2,048 characters. |
| `name` | string | 1–100 characters; from `client_name`, else the client ID's host. |
| `redirect_uris` | list of URLs | 1–10; each `https`, or `http` to `localhost` / `127.0.0.1` / `[::1]`; no fragment or userinfo (R6). |
| `kind` | `Dynamic` \| `MetadataDocument` | |
| `created_at` | time | |
| `fetched_at`, `cache_until` | time, metadata documents only | Cache window clamped to 5 min–24 h (R7). |

A dynamic client with no grant is deleted by `sweep()` 24 hours after `created_at`.

## AuthorizationRequest (pending consent)

| Field | Type | Rules |
|---|---|---|
| `id` | string | 32 random base64url characters; the only thing the consent page receives. |
| `client_id` | string | A known client. |
| `redirect_uri` | URL | Matched to the client (R6); stored as sent, port included. |
| `scopes` | set of scope IDs | Each configured; default set when absent. |
| `resource` | URL | A configured resource (R9). |
| `code_challenge` | string | S256 only; 43 characters, base64url. |
| `state` | string, optional | At most 1,024 characters; returned unchanged. |
| `expires_at` | time | Created + 10 min (configurable). |

**States**: `Pending → Approved | Denied | Expired`. A request is decided once: `take_request(id)` is atomic.

## Grant

| Field | Type | Rules |
|---|---|---|
| `id` | string | Random; never a secret. |
| `subject` | string | From the decision; 1–255 characters. |
| `client_id` | string | |
| `scopes` | set | Approved ≤ requested; narrows on refresh, never widens. |
| `resource` | URL | Bound for the grant's life (R9). |
| `extra` | JSON value | The service's data, at most 16 KiB serialised; returned on every verification. |
| `created_at`, `last_used_at` | time | `last_used_at` is written at most hourly (R10). |
| `ended_at`, `end_reason` | optional | `revoked_by_service`, `revoked_by_client`, `refresh_reuse`, `code_reuse`, `idle`, `max_lifetime`. |

**States**: `Active → Ended(reason)`. Ending a grant ends every token in it. A grant is idle-expired when `now - last_used_at > idle_limit`.

## Code

| Field | Type | Rules |
|---|---|---|
| `hash` | TokenHash | Of the `mac_…` value. |
| `grant_id` | string | Created with the grant at approval. |
| `client_id`, `redirect_uri`, `resource`, `code_challenge` | | Copied from the request; the token request must match each. |
| `expires_at` | time | Created + 60 s. |
| `consumed_at` | optional time | Set atomically by `take_code`; a second take reports `Consumed { grant_id }`. |

## Token record

| Field | Type | Rules |
|---|---|---|
| `hash` | TokenHash | Of `mat_…` (access) or `mrt_…` (refresh). |
| `kind` | `Access` \| `Refresh` | |
| `grant_id` | string | |
| `scopes` | set | Access only: the scopes at issue (a narrowed refresh issues narrower access tokens). |
| `expires_at` | optional time | Access: issue + 1 h. Refresh: none of its own (lives with the grant). |
| `rotated_at` | optional time | Refresh only: set when replaced; presenting it again is reuse (R4). |

Each grant has exactly one current refresh token.

## GrantIdentity (what a verified call carries)

`{ subject, client_id, client_name, scopes, grant_id, resource, extra }`. It is put in the request extensions by the bearer layer, and is what `mbr_mcp_http::identity_from_context::<GrantIdentity>` returns inside a tool.

## Scope

`{ id, description }`. The ID is 1–64 characters of `[a-z0-9:._-]`; the description is plain words for the consent page. A `default` flag marks the set used when a request names none.
