//! The conformance suite every [`ImageGenerator`] must pass, written against the port.
//!
//! Each check is an `async fn` that panics with a message naming the check. Run
//! [`run_happy_path`] against a working generator, then the targeted checks against
//! generators set up to fail ([`fails_with`], [`health_is_down`]) or never to finish
//! ([`cancels_promptly`]).
//!
//! ```no_run
//! # #[cfg(feature = "mem")]
//! # async fn demo() {
//! use mbr_imagegen::{MemGenerator, testkit};
//!
//! testkit::run_happy_path(&MemGenerator::new()).await;
//! testkit::cancels_promptly(&MemGenerator::new().with_delay(std::time::Duration::MAX)).await;
//! testkit::fails_with(&MemGenerator::new().out_of_memory(), "out_of_memory").await;
//! # }
//! ```
//!
//! The checks assume the generator's workflow takes a seed and that its picture is under
//! 1 MiB and over 1 byte.

use std::time::Duration;

use tokio::time::Instant;

use crate::{CancellationToken, GenerateError, GenerateRequest, ImageGenerator};

/// The longest a generator may take to return [`GenerateError::Cancelled`] after its token is
/// cancelled.
pub const CANCEL_WITHIN: Duration = Duration::from_millis(100);

/// The byte cap the checks use for a normal picture.
pub const CAP: u64 = 1 << 20;

/// The request the checks send: a fixed description at 512×512 with `seed`.
#[must_use]
pub fn request(seed: Option<u64>) -> GenerateRequest {
    let req = GenerateRequest::new("conformance: a lighthouse at dusk", 512, 512, CAP)
        .with_negative_prompt("conformance: blurry")
        .with_run_label("conformance");
    match seed {
        Some(seed) => req.with_seed(seed),
        None => req,
    }
}

/// A normal request returns an image within the cap.
///
/// # Panics
/// If it does not.
pub async fn generates_within_cap<G: ImageGenerator>(generator: &G) {
    let image = generator
        .generate(request(Some(7)), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("generates_within_cap: {e:?}"));
    assert!(
        !image.bytes.is_empty() && image.bytes.len() as u64 <= CAP,
        "generates_within_cap: {} bytes",
        image.bytes.len()
    );
    assert!(
        image.content_type.starts_with("image/"),
        "generates_within_cap: content type {:?}",
        image.content_type
    );
}

/// A seed in the request is reported back; with none, the generator reports the one it chose.
///
/// # Panics
/// If it does not.
pub async fn reports_the_seed<G: ImageGenerator>(generator: &G) {
    let seeded = generator
        .generate(request(Some(1234)), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("reports_the_seed: {e:?}"));
    assert_eq!(seeded.seed_used, Some(1234), "reports_the_seed: given seed");
    let unseeded = generator
        .generate(request(None), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("reports_the_seed: {e:?}"));
    assert!(
        unseeded.seed_used.is_some(),
        "reports_the_seed: no seed reported when none was given"
    );
}

/// A byte cap of 1 fails with `bad_output`.
///
/// # Panics
/// If it does not.
pub async fn refuses_a_cap_below_the_picture<G: ImageGenerator>(generator: &G) {
    let mut req = request(Some(7));
    req.max_bytes = 1;
    let result = generator.generate(req, CancellationToken::new()).await;
    assert!(
        matches!(&result, Err(e) if e.code() == "bad_output"),
        "refuses_a_cap_below_the_picture: {result:?}"
    );
}

/// A zero width, height or byte cap fails with `other` and names the field.
///
/// # Panics
/// If it does not.
pub async fn rejects_zero_sizes<G: ImageGenerator>(generator: &G) {
    for field in ["width", "height", "max_bytes"] {
        let mut req = request(Some(7));
        match field {
            "width" => req.width = 0,
            "height" => req.height = 0,
            _ => req.max_bytes = 0,
        }
        let result = generator.generate(req, CancellationToken::new()).await;
        assert_eq!(
            result,
            Err(GenerateError::Invalid(field)),
            "rejects_zero_sizes: {field}"
        );
    }
}

/// An already-cancelled token returns `cancelled`.
///
/// # Panics
/// If it does not.
pub async fn cancels_before_start<G: ImageGenerator>(generator: &G) {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = generator.generate(request(Some(7)), cancel).await;
    assert_eq!(
        result,
        Err(GenerateError::Cancelled),
        "cancels_before_start"
    );
}

/// For a generator that never finishes: cancelling after 50 ms returns `cancelled` within
/// [`CANCEL_WITHIN`].
///
/// # Panics
/// If it does not.
pub async fn cancels_promptly<G: ImageGenerator>(generator: &G) {
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let run = async {
        let result = generator.generate(request(Some(7)), cancel).await;
        (result, Instant::now())
    };
    let canceller = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        trigger.cancel();
        Instant::now()
    };
    let ((result, returned_at), cancel_at) = tokio::join!(run, canceller);
    assert_eq!(result, Err(GenerateError::Cancelled), "cancels_promptly");
    let took = returned_at.saturating_duration_since(cancel_at);
    assert!(took <= CANCEL_WITHIN, "cancels_promptly: took {took:?}");
}

/// Generating fails with `code`.
///
/// # Panics
/// If it does not.
pub async fn fails_with<G: ImageGenerator>(generator: &G, code: &str) {
    let result = generator
        .generate(request(Some(7)), CancellationToken::new())
        .await;
    assert!(
        matches!(&result, Err(e) if e.code() == code),
        "fails_with({code}): {result:?}"
    );
}

/// The health check passes.
///
/// # Panics
/// If it does not.
pub async fn health_is_up<G: ImageGenerator>(generator: &G) {
    let result = generator.health().await;
    assert_eq!(result, Ok(()), "health_is_up");
}

/// The health check fails with `generator_unreachable`.
///
/// # Panics
/// If it does not.
pub async fn health_is_down<G: ImageGenerator>(generator: &G) {
    let result = generator.health().await;
    assert_eq!(result, Err(GenerateError::Unreachable), "health_is_down");
}

/// Every check a working generator must pass.
///
/// # Panics
/// If any check fails.
pub async fn run_happy_path<G: ImageGenerator>(generator: &G) {
    health_is_up(generator).await;
    generates_within_cap(generator).await;
    reports_the_seed(generator).await;
    refuses_a_cap_below_the_picture(generator).await;
    rejects_zero_sizes(generator).await;
    cancels_before_start(generator).await;
}
