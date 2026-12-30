# Plan: Native sign-in

**Spec**: [spec.md](spec.md) | **Status**: Approved

## Shape

`crates/mbr-auth-native` (new):

- `lib.rs`: `NativeAuth`, which holds the settings and hands out tokens.
- `host.rs`: the only HTTP client. It reads the metadata, and checks that every endpoint is on the given origin.
- `sign_in.rs`: `SignIn`, the loopback listener and the code exchange.
- `saved.rs`: the token file and its lock.
- `error.rs`: `NativeAuthError`.

## Why a new crate

As a feature of `mbr-auth-server`, every client program would compile the server's core. `mbr-auth-oauth` signs people in to a server through GitHub or Discord, which is another job. `make deps-check` fails if the crate pulls in `mbr-auth-server` or axum.

## Decisions

- PKCE comes from `mbr-auth-core`, and `Clock` and `RandomSource` from `mbr-testkit`, so tests are deterministic.
- The lock is `std::fs::File::lock`, as in `mbr-models`. It is released when its process dies.
- A token that is still good is read without the lock, since the file is only ever replaced whole. Otherwise the file is read again under the lock.
- The new file is created before the refresh request, so a folder that can't be written to fails while the old refresh token is still good.
- A refresh runs in a task of its own, so it goes on when its caller is dropped.
- When the host says the grant is over, the file records that. Other programs then get the same answer without asking the host.
- `mbr-auth-server` writes its issuer without a trailing slash in the metadata and with one in `iss`, so the two are compared without it.
- Error texts never quote an answer. JSON errors can contain the value they failed on, which could be a token.
- For a loopback origin, proxy settings are ignored. A proxy would see plain `http`.

## Tests

- `tests/host.rs` runs against a real `mbr-auth-server` on a loopback port. A layer in front counts refreshes, and can hold them or answer with an error.
- For "at the same moment", the host holds the first refresh until every client has looked at the expired token, which each client's clock reports. The same is done with separate processes.
- `tests/hostile.rs` uses `wiremock` for what a real host never does.
