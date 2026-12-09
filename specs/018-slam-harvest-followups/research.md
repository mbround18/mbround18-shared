# Research: slam-usa Harvest Follow-ups

## R1 — mbr-typst inputs replace slam's Brand and proto types
- **Decision:** The public inputs are:
  - `TemplateSet { files: BTreeMap<String, String>, entries: BTreeMap<String, String>, version: String }`. `entries` maps a caller document type to its entry file.
  - `Brand { name, palette: BTreeMap<String, Color>, logo: Option<Logo { bytes, format: Png|Svg|Jpeg }>, fonts: Vec<FontFamily { name, faces: Vec<Bytes> }> }`.
  - `content: &serde_json::Value`.

  Brand and content reach the template as the virtual files `/brand.json` and `/content.json`, which the template reads with `json(...)`, the same channel slam used. The logo is the virtual file `/logo.<ext>`. Slam's `Kind`, `Audience`, `Content` blocks and `Assets` are not ported.
- **Rationale:** FR-010 asks for data in, not types. Virtual JSON files keep the template interface slam proved and keep the crate free of a content schema.
- **Alternatives:**
  - Typed `sys.inputs`. Rejected because it is strings only, and nested content would need double encoding.
  - A trait for content. Rejected as over-engineered for JSON.

## R2 — The sandbox
- **Decision:** The crate's `World` behaves as follows:
  - `source` and `file` serve only `TemplateSet.files` and the virtual brand, content and logo files.
  - Any package import (`@preview/...`) gets `PackageError::NotFound`.
  - Any other path gets `FileError::NotFound`.
  - `font` serves the bundled Inter faces followed by the brand's fonts. System fonts are never searched.
  - `today` returns the caller's `Options.timestamp` date.
- **Rationale:** FR-012. This is slam's `refuse()` design; no host path is ever resolved.

## R3 — Determinism and limits
- **Decision:**
  - `Options { timestamp: jiff::Timestamp (required), ident: String, max_pages: Option<usize>, timeout: Option<Duration>, png: Option<PngOptions { pixel_per_pt }> }`.
  - The PDF gets `ident: Smart::Custom(ident)` and `timestamp` from the options. There is no wall clock anywhere.
  - The page cap is checked after layout and gives `RenderError::TooManyPages { limit, got }`.
  - The time cap runs compilation on a scoped worker thread. On expiry it returns `RenderError::Timeout { limit }`. The thread is abandoned, and typst's own loop and recursion limits make it end.
- **Rationale:**
  - FR-011 and FR-016.
  - typst 0.15 has no cancellation hook. Its built-in limits ("loop seems to be infinite" at 10,000 iterations, and the call-depth limit) bound the abandoned work, so a time cap through a thread is safe.
- **Alternatives:** Running a subprocess per render. Rejected as heavy for a library, and it would add I/O.

## R4 — SOPS check language and delivery
- **Decision:**
  - Ship it as `@mbround18/k8s-sops-check`, written in plain ESM JavaScript with JSDoc types (`allowJs` + `checkJs`, so `tsc --noEmit` still type-checks it), with `"bin": { "k8s-sops-check": "./src/cli.js" }` and a `#!/usr/bin/env node` shebang. The tests stay TypeScript under Vitest.
  - Consumers add `github:mbround18/mbround18-shared#<tag>&path:packages/k8s-sops-check` and run `pnpm exec k8s-sops-check`.
  - `templates/k8s` CI runs it through `make k8s-check` (`node packages/k8s-sops-check/src/cli.js`).
- **Rationale:**
  - FR-024: installable without cloning, by the same git-path mechanism as every other shared TS package.
  - Not `.ts`: Node strips types natively, but refuses to for files under `node_modules` (`ERR_UNSUPPORTED_NODE_MODULES_TYPE_STRIPPING`, verified on Node 26), which is exactly where a git-path install puts the bin. JSDoc keeps the type checking with no build step and no dependency. A test runs a copy of the package from under a temp `node_modules/`.
  - It has no dependencies.
  - The 34 slam tests carry over, converted to Vitest.
- **Alternatives:** A Rust binary in `apps/`. Rejected; see the plan's Complexity Tracking.

## R5 — SOPS check configuration and the template example file
- **Decision:**
  - The flags `--protected-kinds a,b,c` and `--prune-marker KEY`. The defaults are slam's values (FR-025).
  - Files ending in `.example` are templates. They are exempt from rules 1–3 but still read for rule 5, since a Secret manifest is never acceptable even as an example.
  - `templates/k8s` gains `.sops.yaml` with a documented example age recipient, so rule 4 has a set to compare against. Its example secret file holds placeholders only.
- **Rationale:** Without the `.example` exemption, `templates/k8s/secrets/__APP__.sops.env.example` would fail rule 1, and the shipped template must pass (SC-007).

## R6 — Telemetry merge without breaking current users
- **Decision:**
  - Port slam's modules as new subpath exports. `.`, `./browser` and `./faro` keep every export and signature (FR-030).
  - `optedOut()` stays. The new consent module treats an opted-out visitor as having granted no optional categories (FR-032).
  - `createTelemetry(ports, { definition, signal: "logs" | "traces", storagePrefix, ... })` uses `signal: "logs"` by default. The logs path reuses the existing `otlpLogs` encoder for its record shape, and slam's span encoder becomes `signal: "traces"` (FR-035).
  - slam's `definition.json` is not shipped, because it is slam's site. The test fixture defines an invented site.
  - `checkDefinition(def)` validates a definition: unique ids, no attribute outside the known keys, a non-empty list version.
- **Rationale:** SC-002 requires zero code changes in shadow-run. Adding subpaths cannot change what existing imports resolve to.

## R7 — Fonts
- **Decision:**
  - Bundle Inter Regular and Inter Bold (SIL OFL 1.1) with `OFL.txt`, through `include_bytes!`.
  - Do not enable `typst-assets` fonts. They include DejaVu, which is under the Bitstream Vera licence, not OFL.
  - Do not bundle slam's Fredoka or DotGothic16, which are part of slam's brand.
- **Rationale:** FR-013 and SC-006.
- **Check:** A test asserts that every file in `fonts/` is a `.ttf` with a matching OFL entry.

## R8 — New dependencies vetted by deny
- **Decision:**
  - Add the `typst*` crates at `=0.15.1` to `[workspace.dependencies]` and run `make deny` before writing any code that uses them. If they need any exception (a licence such as `Unicode-3.0`, or a duplicate), stop and report (SC-006).
  - Add `web-vitals` as an optional peer of `web-telemetry`. pnpm audit runs in `make web-check`.
- **Rationale:** This is the same gate as 017 R9.
