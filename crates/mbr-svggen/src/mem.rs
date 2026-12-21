//! `MemSvgGenerator`: one fixed document, for tests and local development.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Result, SvgError};
use crate::policy::VectorPolicy;
use crate::types::{Provenance, Route, SvgGeneratorInfo, SvgRequest, SvgRevision, VectorImage};
use crate::{CancellationToken, SvgGenerator, check_cancel, traced};

const DOCUMENT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1d3557"/><stop offset="1" stop-color="#e76f51"/></linearGradient></defs>
<g id="sky-layer"><rect width="64" height="64" fill="url(#sky)"/></g>
<g id="sun"><circle cx="44" cy="22" r="8" fill="#f4a261"/></g>
<g id="ground"><path d="M0 48 Q16 40 32 46 T64 44 V64 H0 Z" fill="#264653"/></g>
</svg>"##;

/// Returns one fixed, checked document scaled to the request's view box, with a preview
/// when `render` is on. Validates requests like a real generator. Can be switched to be
/// unreachable.
#[derive(Debug, Clone, Default)]
pub struct MemSvgGenerator {
    down: Arc<AtomicBool>,
}

impl MemSvgGenerator {
    /// A generator that answers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes every call fail with [`SvgError::Unreachable`] (or answer again).
    pub fn set_unreachable(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    fn make(&self, width: u32, height: u32, policy: crate::PolicyMode) -> Result<VectorImage> {
        if self.down.load(Ordering::SeqCst) {
            return Err(SvgError::Unreachable);
        }
        let svg = DOCUMENT.replacen(
            "viewBox=\"0 0 64 64\"",
            &format!("viewBox=\"0 0 64 64\" width=\"{width}\" height=\"{height}\" preserveAspectRatio=\"none\""),
            1,
        );
        let checked = VectorPolicy::builder().mode(policy).check(&svg)?;
        #[cfg(feature = "render")]
        let preview = Some(crate::render_png(&checked.svg, width, height)?);
        #[cfg(not(feature = "render"))]
        let preview = None;
        let mut provenance = Provenance::new(Route::Mem);
        provenance.models.push("mem".to_owned());
        provenance.removed = checked.removed;
        Ok(VectorImage::new(checked.svg, preview, provenance))
    }
}

impl SvgGenerator for MemSvgGenerator {
    fn describe(&self) -> SvgGeneratorInfo {
        SvgGeneratorInfo::new("mem", vec!["mem".to_owned()])
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        let down = self.down.load(Ordering::SeqCst);
        async move {
            if down {
                Err(SvgError::Unreachable)
            } else {
                Ok(())
            }
        }
    }

    fn generate(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        traced("generate", "mem", async move {
            req.validate()?;
            check_cancel(&cancel)?;
            self.make(req.width, req.height, req.policy)
        })
    }

    fn revise(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        traced("revise", "mem", async move {
            rev.validate()?;
            check_cancel(&cancel)?;
            self.make(rev.width, rev.height, rev.policy)
        })
    }
}
