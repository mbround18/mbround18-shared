//! Webhook signature verification: constant-time HMAC-SHA256 checks for the GitHub,
//! Forgejo/Gitea and generic header schemes, a rotation window for the previous secret, and
//! delivery-id deduplication.
//!
//! ```
//! use http::HeaderMap;
//! use mbr_auth_webhooks::{Scheme, Secrets, verify};
//! use secrecy::SecretString;
//! use std::time::SystemTime;
//!
//! let secrets = Secrets::new(SecretString::from("It's a Secret to Everybody"));
//! let mut headers = HeaderMap::new();
//! headers.insert(
//!     "x-hub-signature-256",
//!     "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17".parse().unwrap(),
//! );
//! verify(&Scheme::GitHubSha256, &headers, b"Hello, World!", &secrets, SystemTime::now())
//!     .expect("GitHub's published example verifies");
//! ```
//!
//! See `specs/006-auth/data-model.md` §7.

#![forbid(unsafe_code)]

mod dedupe;
mod error;
mod scheme;
mod secrets;
mod verify;

pub use dedupe::{DeliveryDedupe, MAX_DELIVERY_ID_LEN, MemoryDedupe};
pub use error::WebhookError;
pub use scheme::Scheme;
pub use secrets::Secrets;
pub use verify::{delivery_id, verify};
