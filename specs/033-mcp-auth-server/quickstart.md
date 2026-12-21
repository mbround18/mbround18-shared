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

## 3b. Scopes everywhere, in-process (SC-007, SC-008)

`tests/scopes.rs`, `tests/stepup.rs`, `tests/routes.rs` and `tests/graphql.rs` use one test service: `Lore` with `search` (`lore:read`), `write` (`lore:write`, which includes `lore:read`) and `version` (public), a REST route and a GraphQL field, each scoped. Expected:
- A grant with `lore:read` lists `search` and `version` only.
- Calling `write` over HTTP gets 403 `insufficient_scope` with `scope="lore:read lore:write"`, and the server isn't reached.
- Calling `write` on the server directly gets JSON-RPC `-32003`.
- After a step-up approval, the old grant is `superseded` and `write` succeeds.
- The route and field answer 403 and `INSUFFICIENT_SCOPE`, while other fields in the same query resolve.
- A server with an unscoped tool, or an undeclared scope, fails `finish()` naming it.

## 4. Real clients (manual, SC-001)

Run the example service:
```sh
cargo run -p mbr-auth-server --example mcp-demo --features mcp,graphql,mem,client-metadata
```
It serves `http://localhost:8787/mcp`, with `lore:read` and `lore:write` tools and a consent page that lists the scopes and approves as `demo`, letting you untick any.

- **Claude Code**: `claude mcp add --transport http demo http://localhost:8787/mcp`, then `/mcp`, authenticate, approve in the browser, and call the `whoami` tool. Expected: it answers with subject `demo` and the approved scopes.
- **MCP Inspector**: `npx @modelcontextprotocol/inspector`, connect to the same URL, and go through its OAuth flow. Expected: the same, and the inspector shows the metadata documents it read.
- **Step-up (SC-009)**: approve only `lore:read` at first, then ask Claude Code to write lore. Expected: it is told to re-authenticate. The consent page shows only `lore:write` as new. After approval the call succeeds.
- **Revocation**: open the demo's `/grants` page and revoke the grant. Expected: the next tool call fails within 5 seconds (SC-003).

## 5. Adoption (SC-004, SC-006)

The README's wiring example compiles as a doctest and is under 40 lines. ThunderForge swaps its stopgap behind its `TODO(shared): mcp-oauth-authorization-server` markers; that is checked in its repository, not here.
