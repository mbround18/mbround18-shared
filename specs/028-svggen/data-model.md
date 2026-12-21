# Data model: svggen

All public structs are `#[non_exhaustive]` with builders, so fields can be added later without breaking callers.

## SvgRequest

| Field | Type | Rules |
|---|---|---|
| `prompt` | `String` | 1–4,000 characters after trimming, or `invalid_request` |
| `width`, `height` | `u32` | 16–4,096; become the view box and the preview size |
| `style` | `Vec<String>` | style hints ("flat", "line art", "isometric"); up to 8 |
| `seed` | `Option<u64>` | passed to the image generator (trace) and to the model where the provider supports it |
| `route` | `RouteOptions` | `Author { rounds: 1..=8 (default 3) }` or `Trace { palette: 2..=64 (default 16), detail: Low \| Medium \| High (default Medium) }` |
| `policy` | `PolicyMode` | `Repair` (default) or `Strict` |
| `outline_text` | `bool` | convert text to paths (needs `render`) |
| `run_label` | `String` | for spans and logs, as in the image port |

## SvgRevision

`svg: SvgDocument`, `instruction: String` (1–2,000 characters), `rounds` (default 1).

## SvgDocument

A newtype over `String` that can only be built by `VectorPolicy::check`. So every `SvgDocument` in the crate has passed the check. `as_str()`, `into_string()`, `len()`.

## VectorImage (the result)

| Field | Type |
|---|---|
| `svg` | `SvgDocument` |
| `preview_png` | `Option<Bytes>`: present with `render` |
| `provenance` | `Provenance` |

## Provenance

`route` (`author` or `trace`), `models` (the author, critic or image model labels), `rounds` (a list of `RoundRecord`: number, score, parse ok, bytes), `best_round`, `seed_used`, `removed` (`Vec<Removed>`), `trace` (palette, detail level actually used, path count).

## Removed

`kind` (`element`, `attribute`, `css`, `reference`), `name` (such as `image`, `onload`, `@import`), `count`.

## VectorPolicy

`mode`, `max_bytes`, `max_elements`, `max_depth`, `max_paths`, and the allow-lists (fixed; not configurable, to keep "vector only" a guarantee). `check(&str) -> Result<(SvgDocument, Vec<Removed>), SvgError>`.

## Messages for the model port (`author`)

`Message { role: System | User | Assistant, parts: Vec<Part> }`, `Part::Text(String) | Part::Png(Bytes)`.

## State of an authoring run

```text
start → write (round 1) → check → render → critique → [revise → check → render → critique]* → best round
                       ↘ parse error → retry once → failed round
any step ← cancel: stop, return Cancelled
```
