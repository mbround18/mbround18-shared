### Added

- `mbr-server` (051): `ServeOptions` has `idle_timeout`, `http2_ping_interval`, `http2_ping_timeout` and `max_connections`. With `max_connections` set, further connections wait until one closes; it is unset by default.

### Changed

- `mbr-server` (051): a connection without an open request is closed after 60 s, and an HTTP/2 peer that doesn't answer a ping within 10 s is dropped. Event streams, long responses and WebSockets aren't idle.

### Security

- `mbr-server` (051): a client that sent only the HTTP/2 preface and settings stayed connected for good, so anyone who could reach the port could use up its file descriptors.
