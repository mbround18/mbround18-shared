//! The conformance suite every [`VideoGenerator`] must pass, written against the port.
//!
//! Each check is an `async fn` that panics with a message naming the check. Run
//! [`run_happy_path`] against a working generator, then the targeted checks against
//! generators set up to fail ([`fails_with`], [`health_is_down`]) or to be slow
//! ([`cancels_promptly`]). [`conformance`] runs the happy path on a fresh generator.
//!
//! ```
//! # #[cfg(feature = "mem")]
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! use mbr_videogen::{MemVideoGenerator, VideoError, testkit};
//!
//! testkit::conformance(MemVideoGenerator::new).await;
//! testkit::cancels_promptly(&MemVideoGenerator::new().delay(std::time::Duration::MAX)).await;
//! testkit::fails_with(&MemVideoGenerator::new().fail_with(|| VideoError::OutOfMemory), "out_of_memory").await;
//! # }
//! # #[cfg(not(feature = "mem"))]
//! # fn main() {}
//! ```
//!
//! The checks send a 512 × 512, 9-frame request (valid for every shipped adapter) and assume
//! the clip is under [`CAP`] and over 1 byte.

use std::time::Duration;

use tokio::time::Instant;

use crate::{CancellationToken, VideoError, VideoGenerator, VideoRequest, VideoTier};

/// The longest a generator may take to return [`VideoError::Cancelled`] after its token is
/// cancelled.
pub const CANCEL_WITHIN: Duration = Duration::from_millis(100);

/// The byte cap the checks use for a normal clip.
pub const CAP: u64 = 8 << 20;

/// The request the checks send: a fixed description, 512 × 512, 9 frames, with `seed`.
#[must_use]
pub fn request(seed: Option<u64>) -> VideoRequest {
    let req = VideoRequest::new("conformance: waves on a beach", 512, 512, 9, CAP)
        .with_negative_prompt("conformance: blurry")
        .with_run_label("conformance");
    match seed {
        Some(seed) => req.with_seed(seed),
        None => req,
    }
}

/// `describe()` gives the same answer twice.
///
/// # Panics
/// If it does not.
pub fn describe_is_stable<G: VideoGenerator>(generator: &G) {
    assert_eq!(
        generator.describe(),
        generator.describe(),
        "describe_is_stable"
    );
}

/// A normal request returns an MP4 within the cap that echoes the request's shape.
///
/// # Panics
/// If it does not.
pub async fn generates_within_cap<G: VideoGenerator>(generator: &G) {
    let req = request(Some(7));
    let clip = generator
        .generate(req.clone(), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("generates_within_cap: {e:?}"));
    assert_eq!(clip.content_type, "video/mp4", "generates_within_cap");
    assert!(
        !clip.bytes.is_empty() && clip.bytes.len() as u64 <= CAP,
        "generates_within_cap: {} bytes",
        clip.bytes.len()
    );
    assert_eq!(
        (clip.frames, clip.width, clip.height, clip.fps),
        (req.frames, req.width, req.height, req.fps),
        "generates_within_cap: frames, width, height, fps"
    );
}

/// A seed in the request is reported back.
///
/// # Panics
/// If it does not.
pub async fn reports_the_seed<G: VideoGenerator>(generator: &G) {
    let clip = generator
        .generate(request(Some(1234)), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("reports_the_seed: {e:?}"));
    assert_eq!(clip.seed, 1234, "reports_the_seed");
}

/// A byte cap of 1 fails with `bad_output`.
///
/// # Panics
/// If it does not.
pub async fn refuses_a_cap_below_the_clip<G: VideoGenerator>(generator: &G) {
    let mut req = request(Some(7));
    req.max_bytes = 1;
    let result = generator.generate(req, CancellationToken::new()).await;
    assert!(
        matches!(&result, Err(e) if e.code() == "bad_output"),
        "refuses_a_cap_below_the_clip: {result:?}"
    );
}

/// A zero width, height, frame count, byte cap or fps fails with `other` and names the field.
///
/// # Panics
/// If it does not.
pub async fn rejects_zero_sizes<G: VideoGenerator>(generator: &G) {
    for field in ["width", "height", "frames", "fps", "max_bytes"] {
        let mut req = request(Some(7));
        match field {
            "width" => req.width = 0,
            "height" => req.height = 0,
            "frames" => req.frames = 0,
            "fps" => req.fps = 0,
            _ => req.max_bytes = 0,
        }
        let result = generator.generate(req, CancellationToken::new()).await;
        assert_eq!(
            result.map(|_| ()),
            Err(VideoError::Invalid(field)),
            "rejects_zero_sizes: {field}"
        );
    }
}

/// An already-cancelled token returns `cancelled`.
///
/// # Panics
/// If it does not.
pub async fn cancels_before_start<G: VideoGenerator>(generator: &G) {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = generator.generate(request(Some(7)), cancel).await;
    assert_eq!(
        result.map(|_| ()),
        Err(VideoError::Cancelled),
        "cancels_before_start"
    );
}

/// For a slow generator: cancelling 20 ms in returns `cancelled` within [`CANCEL_WITHIN`].
///
/// # Panics
/// If it does not.
pub async fn cancels_promptly<G: VideoGenerator>(generator: &G) {
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let run = async {
        let result = generator.generate(request(Some(7)), cancel).await;
        (result, Instant::now())
    };
    let canceller = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        trigger.cancel();
        Instant::now()
    };
    let ((result, returned_at), cancel_at) = tokio::join!(run, canceller);
    assert_eq!(
        result.map(|_| ()),
        Err(VideoError::Cancelled),
        "cancels_promptly"
    );
    let took = returned_at.saturating_duration_since(cancel_at);
    assert!(took <= CANCEL_WITHIN, "cancels_promptly: took {took:?}");
}

/// Generating fails with `code`.
///
/// # Panics
/// If it does not.
pub async fn fails_with<G: VideoGenerator>(generator: &G, code: &str) {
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
pub async fn health_is_up<G: VideoGenerator>(generator: &G) {
    assert_eq!(generator.health().await, Ok(()), "health_is_up");
}

/// The health check fails with `generator_unreachable`.
///
/// # Panics
/// If it does not.
pub async fn health_is_down<G: VideoGenerator>(generator: &G) {
    assert_eq!(
        generator.health().await,
        Err(VideoError::Unreachable),
        "health_is_down"
    );
}

/// A request for 1 s that loops with a 0.25 s cross-fade returns a clip of at least 1 s whose
/// frame count, length and raw frames agree; a zero cross-fade is refused as `Invalid("loop")`.
///
/// # Panics
/// If it does not.
pub async fn loops_to_length<G: VideoGenerator>(generator: &G) {
    let req = request(Some(3))
        .with_duration(Duration::from_secs(1))
        .with_loop(Duration::from_millis(250))
        .with_raw_frames();
    let clip = generator
        .generate(req.clone(), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("loops_to_length: {e:?}"));
    assert!(
        clip.frames >= 24 && clip.duration() >= Duration::from_secs(1),
        "loops_to_length: {} frames, {:?}",
        clip.frames,
        clip.duration()
    );
    if let Some(raw) = &clip.raw_frames {
        assert_eq!(
            raw.len(),
            clip.frames as usize,
            "loops_to_length: raw frames"
        );
    }
    let refused = generator
        .generate(
            request(None).with_loop(Duration::ZERO),
            CancellationToken::new(),
        )
        .await;
    assert_eq!(
        refused.map(|_| ()),
        Err(VideoError::Invalid("loop")),
        "loops_to_length: a zero cross-fade"
    );
}

/// Every check a working generator must pass.
///
/// # Panics
/// If any check fails.
pub async fn run_happy_path<G: VideoGenerator>(generator: &G) {
    describe_is_stable(generator);
    health_is_up(generator).await;
    generates_within_cap(generator).await;
    reports_the_seed(generator).await;
    refuses_a_cap_below_the_clip(generator).await;
    rejects_zero_sizes(generator).await;
    cancels_before_start(generator).await;
    loops_to_length(generator).await;
    reports_its_tier(generator).await;
}

/// A generator with tiers reports on each clip the tier that made it.
///
/// With `describe().tier` set, a request without an override reports that default and one
/// with an override reports the request's tier. An override for a tier whose model the
/// adapter lacks may be [`VideoError::Refused`]. Generators without tiers pass at once.
///
/// # Panics
/// If a clip reports another tier, or an override fails otherwise.
pub async fn reports_its_tier<G: VideoGenerator>(generator: &G) {
    let Some(default) = generator.describe().tier else {
        return;
    };
    let clip = generator
        .generate(request(Some(3)), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("reports_its_tier (default): {e:?}"));
    assert_eq!(clip.tier, Some(default), "reports_its_tier (default)");
    assert!(!clip.model.is_empty(), "reports_its_tier: model");
    for tier in [VideoTier::Draft, VideoTier::Preview, VideoTier::Final] {
        match generator
            .generate(request(Some(3)).with_tier(tier), CancellationToken::new())
            .await
        {
            Ok(clip) => assert_eq!(clip.tier, Some(tier), "reports_its_tier ({tier})"),
            Err(VideoError::Refused(_)) => {}
            Err(e) => panic!("reports_its_tier ({tier}): {e:?}"),
        }
    }
}

/// [`run_happy_path`] on a generator from `make`.
///
/// # Panics
/// If any check fails.
pub async fn conformance<G: VideoGenerator>(make: impl Fn() -> G) {
    run_happy_path(&make()).await;
}
