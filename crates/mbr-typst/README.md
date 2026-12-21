# mbr-typst

Sandboxed, deterministic Typst rendering: your templates, a brand and a JSON value in; a PDF, the text of each page and optional PNG pages out. Same inputs, same bytes.

```toml
[dependencies]
mbr-typst = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

Guide: [`docs/guides/typst.md`](../../docs/guides/typst.md).

## A render

```rust
use std::collections::BTreeMap;
use mbr_typst::{Brand, Options, TemplateSet, render_pdf};

let templates = TemplateSet::new(
    BTreeMap::from([(
        "/invoice.typ".to_owned(),
        r#"#let c = json("/content.json")
#let b = json("/brand.json")
#set page(paper: "a5")
= #c.customer
#b.name, #datetime.today().display()"#
            .to_owned(),
    )]),
    BTreeMap::from([("invoice".to_owned(), "/invoice.typ".to_owned())]),
    "1",
)?;
let brand = Brand { name: "Example Co".into(), ..Brand::default() };
let content = serde_json::json!({ "customer": "Ada" });
let at = jiff::Timestamp::from_second(1_789_374_600).unwrap(); // the document's moment

let mut options = Options::at(at);
options.ident = "invoice-0001".into(); // a stable id, such as the version id
options.max_pages = Some(20);
let out = render_pdf(&templates, &brand, "invoice", &content, &options)?;
assert_eq!(out.pages.len(), 1);
assert!(out.pages[0].contains("Example Co, 2026-09-14"));
```

- Templates read `/brand.json`, `/content.json` and `/logo.png` (`.jpg`, `.svg`). Nothing else exists: no packages, no host files, no system fonts.
- `today()` and the PDF date are `Options::timestamp`; the clock is never read.
- Inter Regular and Bold (SIL OFL 1.1) are bundled; a brand adds its own fonts.
- `max_pages` and `timeout` refuse oversized or runaway documents.

## Failures

`RenderError` is `#[non_exhaustive]`: `Template { file, line, message }`, `Data { path, message }` (a JSON pointer the template reported), `Font { family }`, `Asset { path }`, `TooManyPages { limit, got }`, `Timeout { limit }`, `UnknownDocument`, `Input { message }`. `Display` never includes content values; `message` fields can, so log them only where the content may go.

## Licence

The code is Apache-2.0. The bundled Inter fonts are under the SIL Open Font License 1.1, in [`fonts/OFL.txt`](fonts/OFL.txt).
