//! The identity-provider conformance suite against `GitHub` talking to the GitHub-shaped mock.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use mbr_auth_testkit::{Clock, FakeProvider};

mbr_auth_testkit::provider_conformance!(github, |fake: &FakeProvider, clock: Arc<dyn Clock>| {
    let fake = fake.clone();
    async move { common::github(&fake, clock, |b| b).await }
});
