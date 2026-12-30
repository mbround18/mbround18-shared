## Purpose
Sign a person in to an `mbr-auth-server` host from a program on their own computer (a command-line tool, a local MCP server, a desktop app), with no secret in the program. `NativeAuth::sign_in` registers a public client, listens on a free `127.0.0.1` port and gives the address to open; `SignIn::finish` waits up to 10 minutes, checks `state` and the issuer, and saves the tokens in a file only the owner can read. `NativeAuth::token` returns an access token with at least a minute left, and refreshes it when needed. Programs that use the same folder, host and resource share one sign-in and take turns to refresh, across processes too.

## When not to use
- To sign people in to a server through GitHub, Discord or an OpenID provider, use `mbr-auth-oauth` or `mbr-auth-oidc`.
- To be the host, use `mbr-auth-server`. It must allow clients to register themselves.
- Not for a computer without a browser: there is no device flow.
- Not for a folder shared between computers. File locks may not work there.
- It doesn't open the browser, sign out, or use the system's keyring.
- `token_after_refusal` is for one retry after a 401. Don't call it in a loop.

## Features
None.

## Environment
None. The program chooses the folder.

## Wiring example
```rust
use mbr_auth_native::{NativeAuth, NativeAuthError};
use secrecy::ExposeSecret as _;

let auth = NativeAuth::new(
    &"https://assets.example.org".parse()?,          // the host
    "https://assets.example.org/mcp".parse()?,       // what the token is for
    ["assets:read"],
    "Asset tools",                                   // shown on the consent page
    config_dir.join("asset-tools"),
)?;
let token = match auth.token().await {
    Err(NativeAuthError::NeverSignedIn | NativeAuthError::NoLongerSignedIn) => {
        let sign_in = auth.sign_in().await?;
        eprintln!("Sign in here: {}", sign_in.url());
        sign_in.finish().await?;
        auth.token().await?
    }
    other => other?, // `Unreachable` keeps the sign-in: try again later
};
let answer = request().bearer_auth(token.expose_secret()).send().await?;
// On a 401, once: auth.token_after_refusal(&token).await?
```

## Test adapter
`with_clock(FakeClock)` and `with_random(FakeRandom)` from `mbr-testkit`. `tests/common/mod.rs` runs a real `mbr-auth-server` with its in-memory store on a loopback port and approves without a browser.
