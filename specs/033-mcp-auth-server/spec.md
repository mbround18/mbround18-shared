# Feature Specification: mbr-auth-server, an OAuth authorisation server for MCP services

**Feature Branch**: `033-mcp-auth-server`

**Created**: 2026-12-21

**Status**: Draft

**Input**: ThunderForgeVTT's inbox proposal `2026-12-14-mcp-oauth-authorization-server` (from their spec 107), adopted by the owner on 2026-12-21. It is not blocking: ThunderForge runs a local stopgap marked `TODO(shared): mcp-oauth-authorization-server` and moves to this crate when it ships.

## Context

`mbr-mcp-http` serves MCP over streamable HTTP and publishes protected-resource metadata. Spec 006 covers two sides of OAuth:
- signing people in against an outside identity provider;
- checking bearer tokens on a resource server, and the `WWW-Authenticate` challenge.

Nothing covers the third side: **issuing** tokens when the service is itself the authority for its users. An MCP client that meets a 401 expects to find an authorisation server, register itself, send the person through a consent step, and come back with tokens. Each service that offers "connect your AI assistant to your account" would otherwise write that flow again, and it is security-critical code.

This feature adds a shared authorisation server that any service mounts next to its MCP endpoint. The service keeps its own sign-in, its own consent page and its own storage; the crate supplies the protocol and its security rules.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Connect an AI assistant with no manual setup (Priority: P1)

A person adds a service's MCP address to a stock MCP client (Claude Code, the MCP Inspector). The client is refused with a 401, finds the authorisation server from the refusal, registers itself, and opens the service's consent page in the browser. The person signs in the service's usual way, reviews what the assistant asks for, and approves. The client receives tokens and calls a tool.

**Why this priority**: It is the whole point: without it, no stock client can connect.

**Independent Test**: With an in-memory store and a test consent hook that approves at once, a scripted client starting from nothing but the MCP address reaches a successful tool call.

**Acceptance Scenarios**:

1. **Given** a client with only the MCP address, **When** it calls the endpoint without a token, **Then** the 401 names the protected-resource metadata, which names the authorisation server, whose metadata lists every endpoint the client needs.
2. **Given** the metadata, **When** the client registers (dynamically, or by a client ID that is a metadata document URL), **Then** it can start an authorisation request.
3. **Given** an authorisation request with a PKCE S256 challenge, **When** the person approves on the service's page, **Then** the client receives a one-time code at its exact registered redirect address, with its `state` returned unchanged.
4. **Given** that code and the matching verifier, **When** the client asks the token endpoint, **Then** it receives an access token and a refresh token, bound to the requested resource and the approved scopes.
5. **Given** the access token, **When** the client calls a tool, **Then** the service sees who the caller is, which client it is, the approved scopes, the grant, and the service's own extra data recorded at approval.

---

### User Story 2 - Stay connected, safely (Priority: P1)

The assistant keeps working for weeks without the person signing in again, as long as it is used. Stolen or replayed credentials stop working.

**Why this priority**: Long-lived connections are what people expect; rotation and reuse detection are what make them safe.

**Independent Test**: A clock the test controls drives expiry; replayed codes and refresh tokens are sent on purpose.

**Acceptance Scenarios**:

1. **Given** a valid refresh token, **When** the client refreshes, **Then** it gets a new access token and a new refresh token, and the old refresh token stops working.
2. **Given** a refresh token that was already used, **When** anyone presents it again, **Then** it is refused and the whole grant is ended.
3. **Given** an authorisation code that was already exchanged, **When** it is presented again, **Then** it is refused and the grant made from it is ended.
4. **Given** a refresh that asks for more scopes than were approved, **When** it is sent, **Then** it is refused; asking for fewer is allowed and narrows the new tokens.
5. **Given** a grant unused for longer than the idle limit, **When** its tokens are presented, **Then** they are refused; a grant in regular use has no fixed end.

---

### User Story 3 - Disconnect (Priority: P2)

The person removes an assistant's access from the service's settings page, or the client revokes its own token. Access stops at once.

**Why this priority**: People must be able to take access back; it is also the acceptance criterion ThunderForge named.

**Independent Test**: Revoke a grant, then call a tool with its access token.

**Acceptance Scenarios**:

1. **Given** a connected client, **When** the service revokes the grant, **Then** a tool call with its tokens is refused within 5 seconds.
2. **Given** a client, **When** it revokes its own refresh or access token through the revocation endpoint, **Then** that grant ends, and the endpoint answers the same way for a token it doesn't know.
3. **Given** a person, **When** the service asks, **Then** it can list that person's grants: client name, scopes, when approved and when last used.

---

### User Story 4 - Adopt it in a service (Priority: P2)

A service developer mounts the server next to an `mbr-mcp-http` endpoint by supplying the public address, the resource, the scopes with plain-words text, a consent hook and a store, and wires the bearer check and metadata into the MCP layers.

**Why this priority**: The crate is only useful if adopting it is short and hard to get wrong.

**Independent Test**: The documented wiring example compiles and the full flow from Story 1 passes against it.

**Acceptance Scenarios**:

1. **Given** the builder, **When** the issuer is plain `http` on anything but loopback, **Then** building fails and says why.
2. **Given** a service with its own sessions, **When** it implements the consent hook, **Then** it decides how the person signs in and what the page shows; the crate never renders HTML.
3. **Given** a service with its own database, **When** it implements the store or uses the Postgres adapter, **Then** the conformance suite passes against it.

### Edge Cases

- A redirect address that differs from the registered one in any way, except the port of a loopback address, is refused, and the person is not redirected to it.
- An authorisation request without PKCE, or with the `plain` method, is refused.
- A token presented for a different resource than it was issued for is refused.
- A client ID metadata document that can't be fetched, isn't valid, is too large, or whose `client_id` doesn't match its own URL, is refused. Fetching it never follows redirects to a private network address.
- The person denies consent, or closes the page: the client gets an `access_denied` error at its redirect address, and nothing is stored.
- A consent decision arrives after the request expired: it is refused.
- The store is unavailable: requests fail closed with a server error; no token is accepted unchecked.
- Two refreshes with the same token race: exactly one succeeds; the other counts as reuse.
- Logs, spans and errors never contain a token, code, verifier, or client secret.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The server MUST publish authorisation-server metadata (RFC 8414) listing its issuer, endpoints, supported grants, PKCE method S256, scopes and registration options.
- **FR-002**: The server MUST provide protected-resource metadata (RFC 9728) for the MCP resource, naming this authorisation server, for `mbr-mcp-http` to serve.
- **FR-003**: The server MUST support dynamic client registration (RFC 7591) for public clients, and MAY be configured to refuse it.
- **FR-004**: The server MUST support client ID metadata documents: an `https` URL used as the client ID, fetched with limits on size, time and address range, and cached.
- **FR-005**: The authorisation endpoint MUST require PKCE with S256, MUST refuse `plain`, MUST return `state` unchanged, and MUST match the redirect address exactly, except that a loopback address may use any port (RFC 8252).
- **FR-006**: The authorisation endpoint MUST hand the person to the service's consent hook with the client's name, the requested scopes and their plain-words text, and MUST accept the hook's later decision: approve (with the approved scopes, subject and extra data) or deny.
- **FR-007**: The token endpoint MUST support the `authorization_code` and `refresh_token` grants; codes MUST be single-use and short-lived (default 60 seconds).
- **FR-008**: Each refresh MUST issue a new refresh token and end the old one; presenting an ended refresh token MUST end the whole grant.
- **FR-009**: Presenting a used code MUST be refused and MUST end any grant issued from it.
- **FR-010**: Tokens MUST be bound to the resource named by the client (RFC 8707); a token MUST be refused for any other resource.
- **FR-011**: A refresh MUST NOT widen scopes; it MAY narrow them.
- **FR-012**: The server MUST support revocation (RFC 7009) and service-side revocation of a whole grant; revoked access MUST be refused within 5 seconds.
- **FR-013**: A grant unused for longer than the configured idle limit MUST end; there is no fixed maximum lifetime unless the service configures one.
- **FR-014**: Access and refresh tokens MUST be opaque, high-entropy values, stored only as hashes.
- **FR-015**: The server MUST provide a bearer check for the MCP endpoint that refuses missing, unknown, expired, revoked or wrong-resource tokens with the standard challenge, and gives the handler the caller's identity: subject, client, scopes, grant and the service's extra data.
- **FR-016**: Storage MUST sit behind a port the service can implement; the crate MUST ship an in-memory store for tests and a Postgres adapter, and a conformance suite any store can run.
- **FR-017**: Consent MUST sit behind a port; the crate MUST NOT render pages or depend on any particular session system.
- **FR-018**: The issuer MUST be `https`, except on loopback for development.
- **FR-019**: The server MUST let the service list and revoke a subject's grants, with client name, scopes, approval time and last use.
- **FR-020**: Every endpoint MUST emit OpenTelemetry spans (with the client) and counters (outcome, grant type; never the client, whose ID may be any URL) and MUST NOT record secrets.
- **FR-021**: Errors MUST use the standard OAuth error codes in responses, and stable codes in the crate's own error type.

### Key Entities

- **Client**: a registered application: ID, name, redirect addresses, how it registered, when.
- **Authorisation request**: a pending request awaiting consent: client, redirect, scopes, resource, PKCE challenge, `state`, expiry.
- **Grant**: what the person approved: subject, client, scopes, resource, extra data, approval time, last use, ended or not.
- **Code**: a one-time exchange for a grant's first tokens, bound to the PKCE challenge and redirect.
- **Token**: an access or refresh token, stored hashed, tied to its grant, with an expiry; refresh tokens form a chain for reuse detection.
- **Grant identity**: what a verified call carries to the handler.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Claude Code and the MCP Inspector each connect to a service using this crate with no manual setup: from the MCP address alone to a successful tool call.
- **SC-002**: Every security case passes in the conformance suite: PKCE required, `plain` refused, code reuse refused and grant ended, refresh reuse refused and grant ended, redirect mismatch refused, idle expiry enforced, scopes never widened, resource bound.
- **SC-003**: Revoked access is refused within 5 seconds, measured end to end.
- **SC-004**: A service adds the server in under 40 lines of wiring, as the documented example shows.
- **SC-005**: No token, code, verifier or secret appears in any log, span or error in the test suite's captured output.
- **SC-006**: ThunderForge replaces its stopgap with this crate without changing its consent page or its session system.

## Assumptions

- The crate name is `mbr-auth-server`, in the `mbr-auth-*` family; the proposal left the name open.
- MCP clients are public clients (no client secret); confidential clients may come later.
- Access tokens are opaque and checked against the store, so revocation is near-immediate; a cache of verified tokens holds entries for at most a few seconds. JWT access tokens may be offered later.
- Default lifetimes: code 60 seconds, access token 1 hour, idle limit 90 days; all configurable.
- The Postgres adapter uses `sqlx`, as the workspace's other Postgres stores do; a service on another stack implements the store port.
- The MCP authorisation specification revision current at planning time (2025-11) is the target; client ID metadata documents are its preferred registration form.
- `mbr-mcp-http` gets documentation for wiring the bearer check and metadata, and only the code changes that requires.

## Out of Scope

- Signing people in, sessions and passwords: the service keeps its own.
- Rendering consent or settings pages.
- OpenID Connect ID tokens and the userinfo endpoint.
- The client-credentials and device-code grants.
- Token introspection (RFC 7662) for third-party resource servers; may come later.
