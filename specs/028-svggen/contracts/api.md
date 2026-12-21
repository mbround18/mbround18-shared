# Public API: mbr-svggen

Signatures are indicative; names and shapes are fixed by this contract, generics and lifetimes by the code.

## Core (no features)

```rust
pub trait SvgGenerator: Send + Sync {
    fn describe(&self) -> SvgGeneratorInfo;                 // adapter, models, route
    fn health(&self) -> impl Future<Output = Result<()>> + Send;
    fn generate(&self, req: SvgRequest, cancel: CancellationToken)
        -> impl Future<Output = Result<VectorImage>> + Send;
    /// Default: Err(SvgError::Unsupported). The author route implements it.
    fn revise(&self, rev: SvgRevision, cancel: CancellationToken)
        -> impl Future<Output = Result<VectorImage>> + Send;
}
pub trait SvgGeneratorDyn { /* boxed form */ }
pub type DynSvgGenerator = Arc<dyn SvgGeneratorDyn>;

pub struct VectorPolicy { /* R2, R8 */ }
impl VectorPolicy {
    pub fn builder() -> VectorPolicyBuilder;               // .mode() .max_bytes() …
    pub fn check(&self, svg: &str) -> Result<(SvgDocument, Vec<Removed>)>;
}

#[non_exhaustive]
pub enum SvgError {
    Invalid(&'static str), Unreachable, Cancelled, Timeout, BadOutput(String),
    PolicyViolation(Vec<Removed>), TooComplex { limit: &'static str, value: u64 },
    NoValidRound, Unsupported,
}
impl SvgError { pub fn code(&self) -> &'static str; }
```

`VectorPolicy::check` is usable alone, to vet SVG from any source.

## Features

| Feature | Adds | Dependencies |
|---|---|---|
| `render` | `render_png(&SvgDocument, w, h) -> Result<Bytes>`; previews in results; `outline_text` | `resvg`, `usvg`, `tiny-skia` |
| `mem` | `MemSvgGenerator`: fixed SVG and PNG, honours validation and policy | — |
| `testkit` | `run_suite(gen)`, `ssim(a, b)` | — |
| `author` | `AuthorGenerator::builder(author: Arc<dyn LanguageModel>).critic(..).rounds(3).finish()`; `LanguageModel` port and `Message`/`Part` | `render` |
| `author-openai` | `OpenAiCompatible::builder(base_url, model).api_key(SecretString)` | `author`, `reqwest` |
| `author-anthropic` | `Anthropic::builder(model).api_key(SecretString)` | `author`, `reqwest` |
| `trace` | `TraceGenerator::builder().images(DynImageGenerator).finish()`; `trace_picture(png_or_jpeg, TraceOptions)` for an existing picture | `render`, `vtracer`, `image`, `mbr-imagegen` (port only) |

`default = []`.

## Spans

`svggen.generate` and `svggen.revise` with `route`, `rounds`, `best_round`, `score`, `removed`, `bytes`; `svggen.round` per round; `svggen.trace` with `palette`, `detail`, `paths`. Prompts are not recorded, as in the image port.
