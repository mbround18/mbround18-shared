# Feature Specification: Close idle server connections

**Feature Branch**: `051-server-idle-connections` | **Created**: 2026-12-28 | **Status**: Approved

**Input**: sessionops (`server-idle-http2-connections`): a client that sends only the HTTP/2 preface and settings stays connected to `mbr-server` for good, and connections aren't limited, so anyone who reaches the port can use up its file descriptors. HTTP/1 connections are already closed by `header_read_timeout`, between requests too. The owner approved the design and defaults below on 2026-12-28.

## User stories

1. **P1.** I put a service on a public port, and clients that connect and do nothing are disconnected.
2. **P1.** My long downloads, event streams and WebSockets keep running.
3. **P2.** I cap how many connections a service holds at once.

## Requirements

- **FR-001** HTTP/2 connections are pinged after 30 s without a frame. A peer that doesn't answer within 10 s is dropped, also in the middle of a response. Both times can be set, and pings can be turned off.
- **FR-002** A connection without an open request for 60 s is closed, HTTP/1 and HTTP/2 alike. The time can be set or turned off. On HTTP/1 `header_read_timeout` still applies between requests, so the shorter of the two counts.
- **FR-003** A request is open from its head until the last byte of its response is handed to the connection, or until it is cancelled. A response the client reads slowly is still open.
- **FR-004** An idle HTTP/2 peer is told to go away first. If it is still there and idle after the ping timeout, it is cut off.
- **FR-005** `max_connections` is unset by default. When set, accepting waits until a connection closes. Shutdown isn't held up by that wait.
- **FR-006** An upgraded HTTP/1 connection (WebSocket) is exempt from FR-001 and FR-002, and holds its `max_connections` slot until its socket closes.
- **FR-007** Existing callers of `ServeOptions` compile unchanged.

## Success criteria

- **SC-001** Preface and settings, then silence: closed after the ping interval plus the ping timeout.
- **SC-002** Pings answered but no stream opened: closed after the idle time.
- **SC-003** A response that takes ten minutes arrives whole over HTTP/1 and HTTP/2, and so does one the client leaves unread for ten minutes.
- **SC-004** With `max_connections = 2`, a third connection is served once one of the first two closes.
- **SC-005** The tests for these use a paused clock and in-memory connections, never real waiting.

## Limits

- Without `max_connections`, many connections or requests held open can still use up file descriptors.
- At the limit, health probes on the same port wait like everyone else.
- With `TlsListener`, connections still in the handshake or queued after it don't count towards `max_connections`; `max_concurrent_handshakes` bounds the handshakes.
- Not included: environment variables for these settings, limits per client address, and `CONNECT` tunnels over HTTP/2, which don't count as open requests.
