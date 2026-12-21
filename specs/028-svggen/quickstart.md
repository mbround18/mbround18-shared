# Quickstart: validating svggen

## 1. Core, offline (CI)

```bash
cargo nextest run -p mbr-svggen --all-features
```

Expected:
- the policy corpus passes: every hostile sample (`<image>`, data URLs, `<foreignObject>`, `<script>`, `on*` handlers, external `href`, CSS `url()` and `@import`, `<animate>`/`<set>` on `href`, entities and DTDs) is repaired or refused, and every clean sample comes back unchanged in meaning;
- the testkit suite passes for `MemSvgGenerator`, for `AuthorGenerator` with a scripted fake model, and for `TraceGenerator` with `MemImageGenerator`;
- the authoring loop returns the best round, retries a parse failure once, and stops on cancel;
- tracing respects the palette size and the path caps.

## 2. Trace an existing picture (local, no model)

Trace the spike 025 stills at Low and Medium. Expected for each: vector only, SSIM ≥ 0.8 against the source at Medium (SC-003), under 5 s (SC-004) and under 1 MB (SC-006).

## 3. Trace from a description (GPU, Z-Image)

`TraceGenerator` over the local Z-Image generator, on the ten-prompt set. Expected: ten vector-only SVGs, with the still's time plus a few seconds each.

## 4. Author (a model provider)

`AuthorGenerator` with one provider, on the ten-prompt set, 3 rounds. Set the key in `.env` (never in the repo). Expected: ten vector-only SVGs under 200 KB, each in under 60 s (SC-004), and three revisions on one of them that keep the untouched groups (US3).

## 5. Browser agreement (Playwright, manual)

Render the step 3 and 4 results in Chromium and with `resvg` at 1024 px, and compare by SSIM (≥ 0.95, FR-003). Open five in Inkscape (SC-005).

## 6. Owner rating

Show both routes' results in a gallery like spike 025's, and rate "looks finished" from 1 to 5. The authoring route averages 3.5 or more (SC-002).
