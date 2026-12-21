# Implementation Plan: mbr-auth-server

**Branch**: `033-mcp-auth-server` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/033-mcp-auth-server/spec.md`, adopted from ThunderForge's proposal. Checked against the MCP authorization specification, revision 2025-11-25 (R1).

## Summary

A new crate, `mbr-auth-server`, issues OAuth tokens to MCP clients for a service that is the authority for its own users.

- **Core (no HTTP):** the protocol rules as plain functions over two ports, `GrantStore` and `Consent`:
  - client registration, the authorisation request, the consent decision;
  - the code and refresh exchanges, revocation, token verification, idle expiry.
  It reuses `mbr-auth-core`'s `Pkce`, `TokenHash` and `random_token`, and `mbr-testkit`'s `Clock` and `RandomSource`, so tests are deterministic.
- **Feature `axum`:** the router (metadata, `/authorize`, `/token`, `/register`, `/revoke`), the bearer layer for `mbr-mcp-http`'s `Layers.auth`, and protected-resource metadata for `Layers.metadata`.
- **Feature `client-metadata`:** fetches client ID metadata documents over a guarded HTTP client (no redirects, public addresses only, size and time caps, cached).
- **Feature `mem`:** the in-memory store. **Postgres:** `mbr-auth-store-postgres` feature `server`, sqlx with embedded migrations. **Conformance:** `grant_store_conformance!` in `mbr-auth-testkit` feature `server`, run by both stores.
- **Feature `otel`:** counters on the global meter, as `mbr-auth-axum` does.
- **Scopes as a first-class model (owner direction):** a scope catalogue with inclusion (R16), checked the same way everywhere.
- **Feature `mcp`:** rmcp tools declare scopes in `#[tool(meta = mcp_scopes([...]))]` (R13). `Scoped<S>` filters and refuses tools inside any rmcp server; the bearer layer answers 403 `insufficient_scope` for step-up (R14). `McpApp` mounts servers, OAuth routes, metadata and checks in one call, built from the tools' own declarations (R17). Step-up re-consent replaces the old grant (R15).
- **Features `axum` and `graphql`:** a `GrantIdentity` extractor and `bearer` / `require_scope` layers for any route (R18); `GrantContext` and `ScopeGuard` for async-graphql fields, with 034's generated tools fitting the same model (R19).

## Technical Context

**Language/Version**: Rust 2024, latest stable (1.100).

**Primary Dependencies**: all already in the workspace.
- core: `mbr-auth-core` (PKCE, token hashing), `mbr-testkit` (`Clock`, `RandomSource`), `serde`, `serde_json`, `url`, `secrecy`, `thiserror`, `tracing`, `tokio` (sync only);
- `axum`: `axum` 0.8, `tower` 0.5, `http`, `serde_urlencoded`;
- `client-metadata`: `reqwest` 0.13 with `rustls`, `ipnet`;
- `mcp`: `rmcp` 3.16, `mbr-mcp-http` (implies `axum`);
- `graphql`: `async-graphql` 7.2, `mbr-graphql-axum` (implies `axum`);
- `otel`: `opentelemetry` 0.33;
- Postgres: `sqlx` 0.9 (in `mbr-auth-store-postgres`).
No new third-party crate.

**Storage**: the `GrantStore` port; in-memory and Postgres adapters.

**Testing**: TDD on the core with a manual clock and seeded randomness; the conformance macro over `mem`, and over Postgres behind the `integration` feature (testcontainers); the full flow through the router with `mbr-testkit-http`, and through `mbr-mcp-http` to a tool call; `wiremock` for client metadata documents. Real clients (Claude Code, the MCP Inspector) are a quickstart step.

**Target Platform**: Linux servers; the core also builds without `tokio`'s runtime.

**Project Type**: Library crate plus additions to three existing crates.

**Performance Goals**: verifying a token costs one store read, or none while cached (up to 2 s); revocation takes effect within 5 s (SC-003).

**Constraints**: no `unsafe`; no default features; no secret in logs, spans or errors; `https` issuer off loopback.

**Scale/Scope**: about 4,500 lines of code and tests, plus the guide and a migration.

## Constitution Check

| Principle | Check |
|---|---|
| I. Agnostic core + adapters | **Pass.** The core has no HTTP, database or vendor dependency: it is usable from a CLI or a test. Axum glue and the metadata fetcher are features; Postgres lives with the other auth stores; `mem` is the reference store. |
| II. One line, one file | **Pass.** `AuthorizationServer::builder(issuer, resource).scope(..).consent(..).store(..).finish()` with defaults for every lifetime. README, `llms.md` and `docs/guides/mcp-auth-server.md` carry the wiring example, which compiles as a doctest. |
| III. Strictly linted | **Pass.** `#![forbid(unsafe_code)]`, `AuthzError` is `#[non_exhaustive]` with stable codes, `default = []`. Tokens, codes and verifiers are `SecretString`; `Debug` redacts. |
| IV. Test-first, deterministic | **Pass.** Every security case in SC-002 is a conformance or core test written first. Time and randomness are injected; HTTP peers are `wiremock`; Postgres is behind `integration`. |
| V. Observability | **Pass.** Spans `authz.register`, `authz.authorize`, `authz.decide`, `authz.token`, `authz.revoke`, `authz.verify`; counters behind `otel`; a `HealthCheck` over the store. |

No violations. Post-design re-check: still none (see Complexity Tracking).

## Project Structure

### Documentation (this feature)

```text
specs/033-mcp-auth-server/
├── spec.md
├── plan.md              this file
├── research.md          decisions R1–R19
├── data-model.md        clients, requests, grants, codes, tokens
├── contracts/api.md     the Rust API and the HTTP endpoints
├── quickstart.md        how to validate
├── checklists/requirements.md
└── tasks.md             /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-auth-server/
├── Cargo.toml          features: axum, client-metadata, mcp, graphql, mem, otel
├── README.md, llms.md
├── src/lib.rs          re-exports, wiring doctest
├── src/error.rs        AuthzError, OAuth error codes
├── src/config.rs       builder, lifetimes, scopes, issuer checks
├── src/model.rs        Client, AuthorizationRequest, Grant, Code, TokenRecord, GrantIdentity
├── src/redirect.rs     redirect-address rules (exact; loopback any port)
├── src/store.rs        GrantStore port
├── src/consent.rs      Consent port, Decision
├── src/server.rs       AuthorizationServer: register, authorize, decide, exchange, refresh, revoke, verify
├── src/cache.rs        short verified-token cache
├── src/scopes.rs       ScopeCatalog, inclusion closure, ScopeSet checks
├── src/metadata.rs     RFC 8414 and RFC 9728 documents
├── src/client_metadata.rs   guarded fetch and cache            (client-metadata)
├── src/http/           router, forms, errors, bearer / require_scope layers, extractor, CORS (axum)
├── src/mcp/            mcp_scopes, ToolScopes, Scoped<S>, step-up check, McpApp, tool_catalog! (mcp)
├── src/graphql.rs      GrantContext, ScopeGuard                (graphql)
├── src/mem.rs          MemGrantStore                          (mem)
├── src/metrics.rs      counters                               (otel)
└── tests/              flow.rs, security.rs, revoke.rs, mcp.rs, scopes.rs, stepup.rs, routes.rs, graphql.rs, client_metadata.rs

crates/mbr-auth-store-postgres/   feature `server`: PgGrantStore, migrations/server/*
crates/mbr-auth-testkit/          feature `server`: grant_store_conformance!
crates/mbr-mcp-http/              docs: wiring the bearer layer and metadata
docs/guides/mcp-auth-server.md
```

**Structure Decision**: one new crate, because the authorisation server is a separate capability from signing people in (`mbr-auth-axum`) and from checking third-party JWTs (`mbr-auth-jwt`); folding it into either would pull its dependencies into services that don't issue tokens. The Postgres store and the conformance suite join the existing auth crates, as every other auth store port does.

## Complexity Tracking

| Choice | Why | Simpler alternative rejected because |
|---|---|---|
| Axum glue as a feature of the new crate, not a separate `mbr-auth-server-axum` | The router and bearer layer are small, and the core stays HTTP-free behind the feature. Adapters as features are the workspace norm (`mbr-svggen`, `mbr-models`). | A second crate doubles the release and docs surface for about 600 lines. |
| rmcp and GraphQL integrations as features of the same crate | They share the scope catalogue and `GrantIdentity`; separate crates would need a shared core crate for those two types alone. Each is optional. | `mbr-auth-server-mcp` + `-graphql` crates: three releases and three docs for one model. |
| Two-layer tool enforcement (in server and at HTTP) | Only HTTP enables step-up; only the server covers every transport (R14). | Either alone leaves a gap (SC-008, SC-009). |
| Opaque tokens with a store read per verification | Revocation within 5 s (FR-012) without a revocation list. | JWT access tokens would need a deny list or short lifetimes to meet FR-012; they stay a later option. |
