//! Quality tiers: the core type, and how `mem`, the testkit and `Scene` carry them (spec 026).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_videogen::{VideoError, VideoRequest, VideoTier};

#[test]
fn tiers_have_stable_names_that_round_trip() {
    for (tier, name) in [
        (VideoTier::Draft, "draft"),
        (VideoTier::Preview, "preview"),
        (VideoTier::Final, "final"),
    ] {
        assert_eq!(tier.as_str(), name);
        assert_eq!(tier.to_string(), name);
        assert_eq!(name.parse::<VideoTier>().unwrap(), tier);
    }
}

#[test]
fn an_unknown_tier_name_is_invalid() {
    assert_eq!(
        "best".parse::<VideoTier>(),
        Err(VideoError::Invalid("tier"))
    );
    assert_eq!("".parse::<VideoTier>(), Err(VideoError::Invalid("tier")));
}

#[test]
fn a_request_carries_an_optional_tier_and_validation_ignores_it() {
    let req = VideoRequest::new("a cat", 768, 512, 97, 1 << 20);
    assert_eq!(req.tier, None);
    let req = req.with_tier(VideoTier::Final);
    assert_eq!(req.tier, Some(VideoTier::Final));
    assert_eq!(req.validate(), Ok(()));
    assert!(format!("{req:?}").contains("Final"));
}
