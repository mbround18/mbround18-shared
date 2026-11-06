//! Shared fixtures: a `JwksFetch` that serves the `FakeProvider`'s key set and can be made to fail.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::missing_const_for_fn,
    clippy::unused_async_trait_impl
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mbr_auth_jwt::{JwksCache, JwksConfig, JwksFetch, JwtError};
use mbr_auth_testkit::{FakeClock, FakeProvider};
use url::Url;

pub const ISSUER: &str = "https://idp.test/realms/x";

/// A fixed, realistic "now" so `NumericDate` arithmetic never touches zero.
pub fn start() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

pub fn issuer() -> Url {
    Url::parse(ISSUER).unwrap()
}

/// Serves `fake.jwks()`; every call is counted on the fake. `fail` turns answers into 500s.
#[derive(Clone)]
pub struct ProviderFetch {
    pub fake: FakeProvider,
    pub fail: Arc<AtomicBool>,
}

impl ProviderFetch {
    pub fn new(fake: &FakeProvider) -> Self {
        Self {
            fake: fake.clone(),
            fail: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_failing(&self, failing: bool) {
        self.fail.store(failing, Ordering::SeqCst);
    }
}

impl JwksFetch for ProviderFetch {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        self.fake.record_fetch();
        if self.fail.load(Ordering::SeqCst) {
            return Err(JwtError::JwksUnavailable(
                "jwks endpoint answered 500 Internal Server Error".into(),
            ));
        }
        Ok(self.fake.jwks().to_string().into_bytes())
    }
}

pub struct Fixture {
    pub clock: Arc<FakeClock>,
    pub fake: FakeProvider,
    pub fetch: ProviderFetch,
    pub cache: Arc<JwksCache<ProviderFetch>>,
}

pub fn fixture() -> Fixture {
    let clock = Arc::new(FakeClock::new(start()));
    let fake = FakeProvider::new(issuer(), clock.clone());
    let fetch = ProviderFetch::new(&fake);
    let cache = Arc::new(JwksCache::new(
        JwksConfig::new(fake.jwks_url(), ISSUER),
        fetch.clone(),
        clock.clone(),
    ));
    Fixture {
        clock,
        fake,
        fetch,
        cache,
    }
}

/// One second over the construction-time leeway cap.
pub const MAX_LEEWAY_PLUS: Duration = Duration::from_secs(301);
