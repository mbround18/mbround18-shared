# Contract: mbr-typst

```rust
pub fn render_pdf(
    templates: &TemplateSet,
    brand: &Brand,
    document: &str,                 // a key of templates.entries
    content: &serde_json::Value,
    options: &Options,
) -> Result<Rendered, RenderError>;

impl TemplateSet { pub fn new(files, entries, version) -> Result<Self, RenderError>; }
impl Options     { pub fn at(timestamp: jiff::Timestamp) -> Self; /* ident = "", no caps, no PNG */ }
pub const BUNDLED_FONTS: &[(&str, &[u8])];   // Inter Regular and Bold
```

## Template interface

These are virtual files. Any other path is refused.

| Path | Content |
|---|---|
| any key of `TemplateSet.files` | caller source |
| `/brand.json` | `{ "name", "palette": { key: "#rrggbb" }, "logo": "/logo.png" \| null, "fonts": [names] }` |
| `/content.json` | the caller's `content` value |
| `/logo.<png\|jpg\|svg>` | the logo bytes, if a logo was given |

## Guarantees

1. The same `(templates, brand, document, content, options)` always gives the same `Rendered.pdf` bytes and `sha256`.
2. Package imports, absolute host paths and system fonts are never used.
3. `RenderError::Template` carries the file and the 1-based line. `Data` carries a JSON pointer (`/items/3/title`).
4. `TooManyPages` and `Timeout` report which limit was hit.
5. The `typst.render` span records `document`, `templates.version`, `pages`, `duration_ms` and `outcome`.
