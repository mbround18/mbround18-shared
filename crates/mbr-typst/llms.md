## Purpose
Sandboxed, deterministic Typst rendering: a caller's template set, a brand and a JSON value to a PDF, page text and optional PNG pages.
- `render_pdf(&TemplateSet, &Brand, document: &str, content: &serde_json::Value, &Options) -> Result<Rendered, RenderError>`. `document` is a key of the set's entries.
- `TemplateSet::new(files: BTreeMap<String, String>, entries: BTreeMap<String, String>, version)`: files by absolute virtual path (`/main.typ`), entries map a document type to its entry file. Refuses relative paths, `.`/`..` segments, the reserved `/brand.json`, `/content.json`, `/logo.*`, any `.csl` or `.xml` file (any case), an entry that is not a file, and an empty version. `version()`, `documents()`, `entry(doc)`.
- `Brand { name, palette: BTreeMap<String, Color>, logo: Option<Logo { bytes, format: LogoFormat::{Png, Jpeg, Svg} }>, fonts: Vec<FontFamily { name, faces: Vec<Vec<u8>> }> }`. `Default` is an empty brand. Palette keys are `[a-z0-9-]+` (`Brand::validate`). `Color::parse("#rrggbb")`, `Display`/serde as `#rrggbb`. `Brand` serialises to the `/brand.json` shape: `{ "name", "palette": { key: "#rrggbb" }, "logo": "/logo.png" | null, "fonts": [names] }`.
- `Options { timestamp: jiff::Timestamp, ident: String, max_pages: Option<usize>, timeout: Option<Duration>, png: Option<PngOptions { pixel_per_pt: f32 }> }`; `Options::at(ts)` has no ident, caps or PNG. `pixel_per_pt` is in `0.25..=8.0` (default 1.0 = 72 dpi).
- `Rendered { pdf, pages: Vec<String> (text per page), images: Vec<Vec<u8>> (PNG per page, empty unless asked), sha256: [u8; 32], fallbacks: Vec<String> }`. `fallbacks`: when the brand carries fonts, the other families text was laid out in.
- `BUNDLED_FONTS: &[(&str, &[u8])]`: `Inter-Regular.ttf`, `Inter-Bold.ttf` (SIL OFL 1.1, `fonts/OFL.txt`).
- `RenderError` (`#[non_exhaustive]`, thiserror, `kind()` label): `Template { file, line (1-based, 0 = no line), message }`, `Data { path (JSON pointer), message }`, `Font { family }`, `Asset { path }`, `TooManyPages { limit, got }`, `Timeout { limit }`, `UnknownDocument(String)`, `Input { message }`. `Display` never contains content values; `message` fields carry typst's wording and can.
- Sandbox: the World serves the template files, `/brand.json`, `/content.json` and `/logo.<ext>`. A package import is `PackageError::NotFound`, any other path `FileError::NotFound`; fonts are the bundled Inter then the brand's, never the system's; `today()` is `Options.timestamp` (UTC, shifted by the offset the template asks for).
- Determinism: the PDF ident is `Options.ident` (empty: typst derives one from title and author) and the PDF date is the timestamp. Same inputs, same bytes and `sha256`.
- Limits: the page cap is checked after layout. With `timeout`, compilation runs on a worker thread; on expiry the thread is abandoned and typst's loop and call-depth limits end it.
- A template reports content it cannot use by panicking or asserting with `"<pointer>: <problem>"` (`panic("/items/3/title: expected a string")`), which becomes `Data { path, message }`. An unknown font family (typst's warning) is `Font { family }`. An undecodable logo is `Asset { path }` before compilation.
- Each call is a `typst.render` span: `document`, `templates.version`, `pages`, `duration_ms`, `outcome` (`ok` or `RenderError::kind()`).

## When not to use
- Do not hand it untrusted templates and expect cheap renders: templates are code. The sandbox stops file, network and package access, not CPU; set `timeout` and `max_pages`, and run renders off the request path (a worker fed by NATS JetStream).
- Do not pass CSL styles or XML (bibliographies): the set refuses `.csl`/`.xml`, and `bibliography`/`cite` do not exist in templates (also not as `std.bibliography`), so no CSL bytes can be built from content. Using either is a `RenderError::Template` ("unknown variable").
- Do not expect system fonts or typst's embedded fonts; ship the faces the brand needs in `Brand.fonts`.
- Do not log `RenderError` `message` fields next to private content stores' logs: they can quote content. `Display` is safe.

## Features
None.

## Environment
None. Templates, brand and fonts come from the caller.

## Wiring example
```rust,no_run
use std::{collections::BTreeMap, path::Path, time::Duration};
use mbr_typst::{Brand, Color, FontFamily, Logo, LogoFormat, Options, PngOptions, RenderError, TemplateSet, render_pdf};

fn load(root: &Path) -> std::io::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for e in std::fs::read_dir(root)? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "typ") {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            files.insert(format!("/{name}"), std::fs::read_to_string(&p)?);
        }
    }
    Ok(files)
}

fn demo(root: &Path, version_id: &str, content: &serde_json::Value) -> Result<Vec<u8>, RenderError> {
    let files = load(root).map_err(|_| RenderError::UnknownDocument("templates".into()))?;
    let set = TemplateSet::new(files, BTreeMap::from([("report".into(), "/report.typ".into())]), "3")?;
    let brand = Brand {
        name: "Example Co".into(),
        palette: BTreeMap::from([("accent".into(), Color::parse("#1d4e89").unwrap())]),
        logo: Some(Logo { bytes: std::fs::read(root.join("logo.svg")).unwrap(), format: LogoFormat::Svg }),
        fonts: vec![FontFamily { name: "House Serif".into(), faces: vec![std::fs::read(root.join("house.ttf")).unwrap()] }],
    };
    let mut options = Options::at(jiff::Timestamp::from_second(1_789_374_600).unwrap()); // stored with the version
    options.ident = version_id.into();
    options.max_pages = Some(60);
    options.timeout = Some(Duration::from_secs(10));
    options.png = Some(PngOptions { pixel_per_pt: 0.5 }); // gallery thumbnails
    let out = render_pdf(&set, &brand, "report", content, &options)?;
    Ok(out.pdf) // store with out.sha256; out.images for previews
}
```

## Test adapter
None needed: renders are pure and in memory. Build a `TemplateSet` from inline strings, use `Brand::default()` (the bundled Inter covers text), and pin `Options::at(ts)` so assertions on `pages` text and `sha256` are stable. `tests/fixtures/sample` is an invented two-page template set.
