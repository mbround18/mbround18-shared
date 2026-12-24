//! What goes into a generator and what comes out.

use bytes::Bytes;

use crate::GenerateError;

/// One picture to make.
///
/// `Debug` prints the lengths of the prompt and the negative prompt, never their text.
#[derive(Clone, PartialEq, Eq)]
pub struct GenerateRequest {
    /// What to draw.
    pub prompt: String,
    /// What to leave out; empty for none.
    pub negative_prompt: String,
    /// Width in pixels; must be greater than zero.
    pub width: u32,
    /// Height in pixels; must be greater than zero.
    pub height: u32,
    /// `None`: the generator picks one and reports it.
    pub seed: Option<u64>,
    /// Passed to the backend as its client id where it has one (`ComfyUI` does).
    pub run_label: String,
    /// The most bytes the picture may be; enforced while it streams in. Greater than zero.
    pub max_bytes: u64,
    /// Encoded pictures (PNG or JPEG) to draw from, in the order the prompt counts them.
    /// Adapters that cannot use them refuse the request.
    pub references: Vec<Bytes>,
}

impl GenerateRequest {
    /// A request with no negative prompt, no seed and an empty run label.
    #[must_use]
    pub fn new(prompt: impl Into<String>, width: u32, height: u32, max_bytes: u64) -> Self {
        Self {
            prompt: prompt.into(),
            negative_prompt: String::new(),
            width,
            height,
            seed: None,
            run_label: String::new(),
            max_bytes,
            references: Vec::new(),
        }
    }

    /// Draw from these pictures; the prompt calls them "image 1", "image 2" and so on.
    #[must_use]
    pub fn with_references(mut self, references: impl IntoIterator<Item = Bytes>) -> Self {
        self.references = references.into_iter().collect();
        self
    }

    /// For adapters that cannot use reference pictures: refuses a request that has some, so
    /// they are never silently ignored.
    ///
    /// # Errors
    /// [`GenerateError::Invalid`] naming `references`.
    pub const fn refuse_references(&self) -> Result<(), GenerateError> {
        if self.references.is_empty() {
            Ok(())
        } else {
            Err(GenerateError::Invalid("references"))
        }
    }

    /// Set what to leave out.
    #[must_use]
    pub fn with_negative_prompt(mut self, negative_prompt: impl Into<String>) -> Self {
        self.negative_prompt = negative_prompt.into();
        self
    }

    /// Fix the seed.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Label the run (`ComfyUI`'s client id).
    #[must_use]
    pub fn with_run_label(mut self, run_label: impl Into<String>) -> Self {
        self.run_label = run_label.into();
        self
    }

    /// Checks the sizes before anything reaches a backend.
    ///
    /// # Errors
    /// [`GenerateError::Invalid`] naming `width`, `height` or `max_bytes` when it is zero.
    pub const fn validate(&self) -> Result<(), GenerateError> {
        if self.width == 0 {
            Err(GenerateError::Invalid("width"))
        } else if self.height == 0 {
            Err(GenerateError::Invalid("height"))
        } else if self.max_bytes == 0 {
            Err(GenerateError::Invalid("max_bytes"))
        } else {
            Ok(())
        }
    }
}

impl std::fmt::Debug for GenerateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GenerateRequest")
            .field("prompt_chars", &self.prompt.chars().count())
            .field(
                "negative_prompt_chars",
                &self.negative_prompt.chars().count(),
            )
            .field("width", &self.width)
            .field("height", &self.height)
            .field("seed", &self.seed)
            .field("run_label", &self.run_label)
            .field("max_bytes", &self.max_bytes)
            .field("references", &self.references.len())
            .finish()
    }
}

/// A picture made. `Debug` prints the byte count, not the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct GeneratedImage {
    /// The encoded picture, at most the request's `max_bytes`.
    pub bytes: Bytes,
    /// Its media type, e.g. `image/png`.
    pub content_type: String,
    /// The seed the backend used; `None` when the workflow takes no seed.
    pub seed_used: Option<u64>,
}

impl std::fmt::Debug for GeneratedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeneratedImage")
            .field("bytes", &self.bytes.len())
            .field("content_type", &self.content_type)
            .field("seed_used", &self.seed_used)
            .finish()
    }
}

/// What a generator says about itself, for provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorInfo {
    /// The adapter: `comfyui`, `sd-server`, `local-zimage` or `mem` for the shipped ones.
    pub adapter: &'static str,
    /// What the person calls the model, e.g. `FLUX.1 [schnell] fp8`.
    pub model_label: String,
    /// `sha256:<hex>` of the workflow file, when there is one.
    pub workflow_fingerprint: Option<String>,
}
