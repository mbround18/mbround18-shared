//! The identity-provider conformance suite against `Discord` talking to the Discord-shaped mock.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use mbr_auth_testkit::{Clock, FakeProvider};

mbr_auth_testkit::provider_conformance!(discord, |fake: &FakeProvider, clock: Arc<dyn Clock>| {
    let fake = fake.clone();
    async move { common::discord(&fake, clock, |b| b).await }
});
