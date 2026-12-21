//! The model's pinned manifest, and building a [`LocalGenerator`] from an `mbr-models` store
//! (feature `models`).

use mbr_models::{Fetch, Installed, Manifest, ModelsError, Store};

use super::generator::{LocalGenerator, LocalGeneratorBuilder};

/// Z-Image-Turbo's manifest (`Tongyi-MAI/Z-Image-Turbo`, diffusers layout, pinned).
pub const Z_IMAGE_TURBO: &str = include_str!("models/z-image-turbo.toml");

/// Z-Image-Turbo's manifest, parsed.
#[must_use]
#[allow(clippy::missing_panics_doc, clippy::expect_used)]
pub fn z_image_turbo() -> Manifest {
    // Checked by this module's tests; a shipped manifest that doesn't parse is a build bug.
    Manifest::from_toml(Z_IMAGE_TURBO).expect("the shipped Z-Image-Turbo manifest is valid")
}

impl LocalGenerator {
    /// Settings for a generator over Z-Image-Turbo from `store`, downloading what is missing
    /// first (about 33 GB on first use). The entry stays in use, so it can't be removed, until
    /// the generator is dropped.
    ///
    /// # Errors
    /// Any [`ModelsError`] from [`Store::ensure`]: `offline`, `insufficient_space`,
    /// `checksum_mismatch`, `unreachable`, `cancelled`, …
    pub async fn from_store(
        store: &Store,
        fetch: &Fetch,
    ) -> Result<LocalGeneratorBuilder, ModelsError> {
        let installed = store.ensure(&z_image_turbo(), fetch).await?;
        Ok(Self::from_installed(installed))
    }

    /// Settings for a generator over an installed entry in the diffusers layout: the
    /// published model, or a derived copy such as a bf16 conversion. The entry stays in use
    /// until the generator is dropped.
    pub fn from_installed(installed: Installed) -> LocalGeneratorBuilder {
        Self::builder(installed.dir()).hold(installed)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_shipped_manifest_is_valid() {
        let m = z_image_turbo();
        assert_eq!(m.name, "z-image-turbo");
        for part in [
            "transformer/",
            "vae/",
            "text_encoder/",
            "tokenizer/tokenizer.json",
        ] {
            assert!(m.files.iter().any(|f| f.path.starts_with(part)), "{part}");
        }
    }

    #[tokio::test]
    async fn builds_over_an_installed_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir_all(src.join("tokenizer")).unwrap();
        std::fs::write(src.join("tokenizer/tokenizer.json"), b"{}").unwrap();
        let m = Manifest::from_dir("tiny-zimage", mbr_models::Kind::Model, &src)
            .await
            .unwrap();
        let store = Store::builder()
            .hub(tmp.path().join("hub"))
            .records(tmp.path().join("mbr"))
            .offline(true)
            .finish()
            .unwrap();
        store
            .import(&m, &src, mbr_models::Import::Copy)
            .await
            .unwrap();
        let installed = store.open(&m).await.unwrap();
        let dir = installed.dir().to_path_buf();
        let builder = LocalGenerator::from_installed(installed);
        assert_eq!(builder.model_dir(), dir);
        // The builder holds the entry: removal is refused until it is dropped.
        assert_eq!(store.remove(&m).unwrap_err().code(), "in_use");
        drop(builder);
        store.remove(&m).unwrap();
    }
}
