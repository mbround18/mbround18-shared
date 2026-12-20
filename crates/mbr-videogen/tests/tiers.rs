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

#[cfg(feature = "mem")]
mod mem {
    use mbr_videogen::{
        CancellationToken, MemVideoGenerator, VideoError, VideoGenerator, VideoRequest, VideoTier,
    };

    fn req() -> VideoRequest {
        VideoRequest::new("a cat", 512, 512, 9, 1 << 20)
    }

    #[tokio::test]
    async fn a_default_tier_is_described_and_reported_on_clips() {
        let g = MemVideoGenerator::new().tier(VideoTier::Final);
        assert_eq!(g.describe().tier, Some(VideoTier::Final));
        let clip = g.generate(req(), CancellationToken::new()).await.unwrap();
        assert_eq!(
            (clip.tier, clip.model.as_str()),
            (Some(VideoTier::Final), "mem")
        );
    }

    #[tokio::test]
    async fn a_request_overrides_the_tier_for_one_clip_only() {
        let g = MemVideoGenerator::new().tier(VideoTier::Final);
        let draft = g
            .generate(req().with_tier(VideoTier::Draft), CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(draft.tier, Some(VideoTier::Draft));
        let next = g.generate(req(), CancellationToken::new()).await.unwrap();
        assert_eq!(next.tier, Some(VideoTier::Final));
    }

    #[tokio::test]
    async fn without_tiers_clips_report_none() {
        let g = MemVideoGenerator::new();
        assert_eq!(g.describe().tier, None);
        let clip = g.generate(req(), CancellationToken::new()).await.unwrap();
        assert_eq!(clip.tier, None);
    }

    #[tokio::test]
    async fn a_tier_limit_applies_to_that_tier_only() {
        let g = MemVideoGenerator::new()
            .tier(VideoTier::Draft)
            .tier_max_frames(VideoTier::Final, 121);
        let long = VideoRequest::new("a cat", 512, 512, 265, 1 << 20);
        assert!(
            g.generate(long.clone(), CancellationToken::new())
                .await
                .is_ok()
        );
        assert_eq!(
            g.generate(long.with_tier(VideoTier::Final), CancellationToken::new())
                .await,
            Err(VideoError::TooLong { max_frames: 121 })
        );
    }

    #[cfg(feature = "testkit")]
    #[tokio::test]
    async fn the_testkit_passes_for_every_default_tier() {
        for tier in [VideoTier::Draft, VideoTier::Preview, VideoTier::Final] {
            mbr_videogen::testkit::run_happy_path(&MemVideoGenerator::new().tier(tier)).await;
        }
        mbr_videogen::testkit::run_happy_path(&MemVideoGenerator::new()).await;
    }

    #[cfg(feature = "compose")]
    #[tokio::test]
    async fn a_scene_sends_its_tier_with_the_clip_request() {
        use bytes::Bytes;
        use mbr_videogen::Scene;
        let videos = MemVideoGenerator::new().tier(VideoTier::Draft);
        let out = Scene::new("she lifts the teacup")
            .picture(Bytes::from_static(mbr_imagegen::MemGenerator::PNG))
            .tier(VideoTier::Final)
            .seed(5)
            .render(
                &mbr_imagegen::MemGenerator::new(),
                &videos,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(out.clip.tier, Some(VideoTier::Final));
        assert!(
            videos
                .requests()
                .iter()
                .all(|r| r.tier == Some(VideoTier::Final))
        );
    }
}
