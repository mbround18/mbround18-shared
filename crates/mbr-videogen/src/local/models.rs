//! The LTX models' pinned manifests, and building a [`LocalVideoGenerator`] from an
//! `mbr-models` store (feature `models`).

use mbr_models::{Fetch, Manifest, ModelsError, Store};

use super::worker::{LocalVideoGenerator, LocalVideoGeneratorBuilder};
use crate::VideoTier;

/// The 2B distilled model with the T5 encoder and tokenizer
/// (`oxide-lab/LTX-Video-0.9.8-2B-distilled`, pinned). Needed by every tier.
pub const LTX_VIDEO_2B: &str = include_str!("models/ltx-video-2b.toml");
/// Lightricks' official 13B distilled fp8 checkpoint (`Lightricks/LTX-Video`, one file,
/// pinned). Needed by the preview and final tiers.
pub const LTX_VIDEO_13B: &str = include_str!("models/ltx-video-13b.toml");
/// The view (one folder of links over both entries) the generator loads from.
pub const VIEW: &str = "ltx-video";

/// The 2B manifest, parsed.
#[must_use]
#[allow(clippy::missing_panics_doc, clippy::expect_used)]
pub fn ltx_video_2b() -> Manifest {
    Manifest::from_toml(LTX_VIDEO_2B).expect("the shipped LTX 2B manifest is valid")
}

/// The 13B manifest, parsed.
#[must_use]
#[allow(clippy::missing_panics_doc, clippy::expect_used)]
pub fn ltx_video_13b() -> Manifest {
    Manifest::from_toml(LTX_VIDEO_13B).expect("the shipped LTX 13B manifest is valid")
}

/// The entries `tiers` need: always the 2B (it carries the text encoder), plus the 13B for
/// [`VideoTier::Preview`] or [`VideoTier::Final`].
#[must_use]
pub fn manifests_for(tiers: &[VideoTier]) -> Vec<Manifest> {
    let mut out = vec![ltx_video_2b()];
    if tiers
        .iter()
        .any(|t| matches!(t, VideoTier::Preview | VideoTier::Final))
    {
        out.push(ltx_video_13b());
    }
    out
}

impl LocalVideoGenerator {
    /// Settings for a generator over the LTX models `tiers` need, from `store`, downloading
    /// what is missing first (the 2B is about 9 GB, the 13B about 16 GB). The entries are
    /// combined in the store's `ltx-video` view and stay in use until the generator is
    /// dropped. Set the default tier on the returned builder as usual.
    ///
    /// # Errors
    /// Any [`ModelsError`] from [`Store::ensure`] or [`Store::view`].
    pub async fn from_store(
        store: &Store,
        fetch: &Fetch,
        tiers: &[VideoTier],
    ) -> Result<LocalVideoGeneratorBuilder, ModelsError> {
        let mut held = Vec::new();
        for m in manifests_for(tiers) {
            held.push(store.ensure(&m, fetch).await?);
        }
        let refs: Vec<_> = held.iter().collect();
        let dir = store.view(VIEW, &refs)?;
        Ok(Self::builder(dir).hold(held))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::ltx::weights::{T5_FILE, TOKENIZER_FILE, WEIGHTS_FILE};
    use crate::local::variant::WEIGHTS_FILE_13B;

    #[test]
    fn the_shipped_manifests_hold_the_files_the_loader_looks_for() {
        let small = ltx_video_2b();
        for f in [WEIGHTS_FILE, T5_FILE, TOKENIZER_FILE] {
            assert!(small.file(f).is_some(), "{f}");
        }
        let big = ltx_video_13b();
        assert!(big.file(WEIGHTS_FILE_13B).is_some());
        assert!(big.files[0].sha256.starts_with("111a3d07"));
        // No path in both, or the view would refuse them.
        assert!(big.files.iter().all(|f| small.file(&f.path).is_none()));
    }

    #[test]
    fn tiers_pick_entries() {
        assert_eq!(manifests_for(&[VideoTier::Draft]).len(), 1);
        assert_eq!(
            manifests_for(&[VideoTier::Draft, VideoTier::Final]).len(),
            2
        );
        assert_eq!(
            manifests_for(&[VideoTier::Preview])[1].name,
            "ltx-video-13b"
        );
    }
}
