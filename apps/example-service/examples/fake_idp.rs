//! A fake `OpenID` issuer for the example-web e2e suite (test infrastructure, never shipped).
//!
//! Serves `mbr-auth-testkit`'s mock issuer (discovery, JWKS, an `/authorize` that signs in
//! `alice` at once, token, userinfo, logout) on a random loopback port, prints
//! `fake-idp issuer <url>` and runs until killed. `apps/example-web/playwright.config.ts` starts
//! it before the service and hands the URL over as `OIDC_ISSUER`.
//!
//! ```sh
//! cargo run -q -p example-service --example fake_idp
//! ```

use std::io::Write as _;
use std::sync::Arc;

use mbr_auth_testkit::{FakeProvider, SystemClock, wiremock_issuer};
use url::Url;

#[tokio::main]
async fn main() {
    // The mock stamps its own base URL as `iss`; this placeholder only seeds the fake.
    let placeholder = Url::parse("http://127.0.0.1/").unwrap_or_else(|e| unreachable!("{e}"));
    let fake = FakeProvider::new(placeholder, Arc::new(SystemClock));
    let issuer = wiremock_issuer::start(&fake).await;
    let mut out = std::io::stdout().lock();
    // Playwright reads this line (`webServer.wait.stdout`); flush so it is not buffered.
    let _ = writeln!(out, "fake-idp issuer {}", issuer.issuer());
    let _ = out.flush();
    drop(out);
    std::future::pending::<()>().await;
}
