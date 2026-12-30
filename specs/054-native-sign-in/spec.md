# Feature Specification: Native sign-in

**Feature Branch**: `native-sign-in` | **Created**: 2026-12-29 | **Status**: Approved

**Input**: asset-host's proposal `2026-12-30-native-sign-in`. `mbr-auth-server` signs programs in, but nothing covers the program's side. asset-host wrote about 300 lines for it, and the next local MCP server or CLI would write them again.

## User stories

1. **P1.** I run a program on my computer. It opens my browser, I approve, and the program can call the host as me.
2. **P1.** I run several of these programs at once. They share one sign-in and never sign each other out.
3. **P1.** When my sign-in has ended, the program says so and asks me to sign in again. It doesn't confuse that with the host being down.

## Requirements

**Signing in**

- **FR-001** A program gives the host's origin, the resource, the scopes, its name and a folder. The origin must be `https`, or `http` on loopback. Anything else is refused before a request is made.
- **FR-002** The program finds the host's endpoints in its authorization server metadata. An issuer or endpoint on another origin is refused, so tokens only ever go to the given origin.
- **FR-003** Signing in registers a public client, listens on a free port of `127.0.0.1`, and uses PKCE `S256`. The program gets the address to open and then waits.
- **FR-004** A request with another path, or a missing or wrong `state`, gets a 404 and doesn't end the wait. With the right `state`, a missing or wrong `iss` fails the sign-in.
- **FR-005** The wait ends after 10 minutes. Declining in the browser is its own outcome.

**Tokens**

- **FR-006** Asking for a token returns one for the requested resource, and refreshes it when it has less than 60 seconds left.
- **FR-007** Programs that share a folder take turns to refresh, across processes. Whoever waited uses the new token and doesn't refresh again.
- **FR-008** Once started, a refresh finishes and is saved even if its caller gives up.
- **FR-009** The token file has mode 0600 in a folder created with 0700, and is replaced in one step.
- **FR-010** A program can report a token the host refused. If that token is still the saved one, it is refreshed. This is how a revoked sign-in is noticed before its token would have run out.

**Errors**

- **FR-011** "Never signed in", "no longer signed in" and "host unreachable" are separate errors. Only the host's answer that the grant or client is invalid means "no longer signed in". A 429, a 5xx or a failed connection means "unreachable" and keeps the saved sign-in.
- **FR-012** No token, code, verifier or `state` appears in an error, in `Debug` or in a log.

## Success criteria

- **SC-001** Against a real `mbr-auth-server` host, a program signs in. Its token works for the requested resource and is refused for another one.
- **SC-002** Several clients that share a folder and find an expired token at the same moment cause exactly one refresh, and all go on working. This also holds between separate processes.
- **SC-003** An answer with a wrong `state` is ignored, and the sign-in can still finish. One with a wrong `iss` fails it.
- **SC-004** After the grant is revoked, the next refresh reports "no longer signed in".
- **SC-005** The token file has mode 0600, and a plain `http` origin that isn't loopback is refused.

## Decisions

The owner approved these on 2026-12-29. Two differ from the proposal.

1. It is a new crate, `mbr-auth-native`, so a small program doesn't compile any server code.
2. A token file covers one host and one resource, not a whole host. Otherwise two programs that share a folder and use different resources would overwrite each other's sign-in.
3. Tokens are handed out as redacted secrets, not plain strings.

## Limits

- No device flow and no OS keyring. The tokens are readable by anything that runs as the same person.
- File modes apply on Unix. Windows uses the folder's own permissions.
- If the host's answer to a refresh is lost on the way, that sign-in is over and the person signs in again.
- Signing in again leaves the earlier grant on the host until it is revoked or lapses.
- The library doesn't open the browser, and there is no sign-out call.
- A program that exits in the middle of a refresh can lose the sign-in, because the host may already have replaced the refresh token.

## Assumptions

- The host allows dynamic registration. If it doesn't, signing in fails with an error that says so.
- Programs that share a folder are on one computer, on a disk that supports file locks.
