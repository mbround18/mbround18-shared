# Documents with Typst

`mbr-typst` turns your own Typst templates, a brand and a JSON document into a PDF. The
same inputs always give the same bytes, so a stored document can be rendered again and
checked against its hash. This guide is for people writing templates and wiring a render
worker; per-function detail lives in [`crates/mbr-typst/llms.md`](../../crates/mbr-typst/llms.md).

## What a template sees

A template is ordinary Typst. It can read exactly these files and nothing else:

| Path | What it holds |
|---|---|
| Your template files | Every file in the `TemplateSet`, at the path you gave it (`/main.typ`, `/parts/table.typ`) |
| `/brand.json` | `{ "name", "palette": { "accent": "#1d4e89" }, "logo": "/logo.png" or null, "fonts": ["House Serif"] }` |
| `/content.json` | The JSON value you passed to `render_pdf` |
| `/logo.png`, `/logo.jpg` or `/logo.svg` | The brand's logo, when it has one |

```typ
#let brand = json("/brand.json")
#let content = json("/content.json")
#set text(fill: rgb(brand.palette.accent))
#if brand.logo != none { image(brand.logo, height: 1cm) }
= #content.title
Printed #datetime.today().display().
```

Packages (`@preview/...`), files on the host and system fonts are not available. A
template that tries to use them fails with an error naming its file and line.

## Fonts

Inter Regular and Inter Bold are always available (SIL Open Font License 1.1). To use
another typeface, add its font files to the brand. Select it in the template by the family
name inside the font file. Asking for a family that is not loaded is an error, not a silent
substitute, so a template never prints in a font you did not ship.

## Dates and identity

`today()` and the PDF's creation date come from the timestamp in the render options. Store
that timestamp with the document; rendering again with it gives the same file. The PDF's
identifier comes from `ident` (use the document's version id).

## Telling the caller what is wrong with the content

When content has the wrong shape, panic with a JSON pointer, a colon and the problem:

```typ
#let need-str(value, path) = if type(value) == str { value } else {
  panic(path + ": expected a string")
}
#for (i, item) in content.items.enumerate() {
  [- #need-str(item.title, "/items/" + str(i) + "/title")]
}
```

The render fails with a `Data` error carrying `/items/3/title`, which your service can
point at in its own form or API response.

## Limits

- `max_pages` refuses a document that lays out longer, after layout.
- `timeout` refuses a render that takes longer. Typst also stops a loop after 10,000
  iterations, so a runaway template ends on its own.
- Renders take tens of milliseconds to seconds. Run them in a worker fed by a queue, not in
  a web request.

## Errors and logs

An error's text names the file and line, the JSON pointer, the font or the limit, and never
a value from the content, so it can go in logs. The longer `message` inside some errors is
Typst's own wording and can quote content: show it to template authors, not in shared logs.
Every render is a `typst.render` trace span with the document type, template version, page
count, duration and outcome.

## What it will not take

- CSL bibliography styles and XML files are refused in a template set, and templates have no `bibliography` or `cite` (not even through `std`): both accept a CSL style as inline bytes. `@key` references still render with typst's built-in styles.
- A template set cannot use the names `/brand.json`, `/content.json` or `/logo.*`.
