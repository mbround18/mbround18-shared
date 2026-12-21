# Quickstart: validating mbr-auth-server

## 1. Unit and conformance tests (no network, no database)

```sh
cargo test -p mbr-auth-server --all-features
cargo test -p mbr-auth-testkit --features server
```

Expected: every SC-002 case passes, each a named test. They cover:
- PKCE: `plain` refused, a missing challenge refused, a wrong verifier refused.
- Codes: reuse refused and the grant ended; an expired code refused.
- Refresh: reuse refused and the grant ended; a concurrent refresh race lets exactly one succeed.
- Redirect and resource: a redirect mismatch refused, with the loopback port allowed to differ; a token for another resource refused.
- Scopes and expiry: scopes never widened on refresh; idle expiry enforced by a clock moved 91 days.
- Revocation: seen within the 2 s cache window.
- Secrets: none in the captured spans and logs (SC-005).

## 2. Postgres store

```sh
cargo test -p mbr-auth-store-postgres --features server,integration -- --ignored
```

Expected: the same conformance suite passes against a container; test containers are labelled and removed by `make clean-house`.

## 3. Through MCP, in-process

`crates/mbr-auth-server/tests/mcp.rs` mounts an `mbr-mcp-http` server with the bearer layer and metadata. A scripted client then runs the whole flow:
1. A 401 on the first call.
2. Read the protected-resource metadata, then the authorization-server metadata.
3. Register.
4. Authorise, with a test consent that approves.
5. Exchange the code.
6. Call a tool, and read the `GrantIdentity`.
7. Refresh.
8. Revoke the grant: the next call is refused.

Expected: passes with the manual clock; no sockets.

## 4. Real clients (manual, SC-001)

Run the example service:
```sh
cargo run -p mbr-auth-server --example mcp-demo --features axum,mem,client-metadata
```
It serves `http://localhost:8787/mcp`, with a consent page that asks only "approve as `demo`?".

- **Claude Code**: `claude mcp add --transport http demo http://localhost:8787/mcp`, then `/mcp`, authenticate, approve in the browser, and call the `whoami` tool. Expected: it answers with subject `demo` and the approved scopes.
- **MCP Inspector**: `npx @modelcontextprotocol/inspector`, connect to the same URL, and go through its OAuth flow. Expected: the same, and the inspector shows the metadata documents it read.
- **Revocation**: open the demo's `/grants` page and revoke the grant. Expected: the next tool call fails within 5 seconds (SC-003).

## 5. Adoption (SC-004, SC-006)

The README's wiring example compiles as a doctest and is under 40 lines. ThunderForge swaps its stopgap behind its `TODO(shared): mcp-oauth-authorization-server` markers; that is checked in its repository, not here.
