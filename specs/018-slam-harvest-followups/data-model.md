# Data Model: slam-usa Harvest Follow-ups

## mbr-typst

| Entity | Fields | Rules |
|---|---|---|
| `TemplateSet` | `files: BTreeMap<String, String>`, `entries: BTreeMap<String, String>`, `version: String` | Paths are absolute virtual paths (`/main.typ`). Each entry value must be a key of `files`, or `new` fails with `RenderError::Template`. `version` is a non-empty string. |
| `Brand` | `name: String`, `palette: BTreeMap<String, Color>`, `logo: Option<Logo>`, `fonts: Vec<FontFamily>` | A palette key is `[a-z0-9-]+`. `Color` is parsed from `#rrggbb`. |
| `Logo` | `bytes: Vec<u8>`, `format: LogoFormat { Png, Jpeg, Svg }` | An unsupported or undecodable logo is reported as `RenderError::Asset { path: "/logo.*" }` and is never ignored silently. |
| `FontFamily` | `name: String`, `faces: Vec<Vec<u8>>` | A face that fails to parse gives `RenderError::Font { family }`. |
| `Options` | `timestamp: jiff::Timestamp`, `ident: String`, `max_pages: Option<usize>`, `timeout: Option<Duration>`, `png: Option<PngOptions>` | `timestamp` is required, which is what makes the output deterministic. |
| `PngOptions` | `pixel_per_pt: f32` (default 1.0) | Must be in `0.25..=8.0`. |
| `Rendered` | `pdf: Vec<u8>`, `pages: Vec<String>` (the text of each page), `images: Vec<Vec<u8>>` (PNG, empty unless asked for), `sha256: [u8; 32]`, `fallbacks: Vec<String>` | `fallbacks` lists the fonts substituted for missing glyphs. |
| `RenderError` (`#[non_exhaustive]`) | `Template { file, line, message }`, `Data { path, message }`, `Font { family }`, `Asset { path }`, `TooManyPages { limit, got }`, `Timeout { limit }`, `UnknownDocument(String)` | `Display` never contains content values (FR-015). |

## @mbround18/k8s-sops-check

| Entity | Fields | Rules |
|---|---|---|
| `Finding` | `rule: 1..=8`, `file: string`, `message: string` | `message` names keys, kinds or object ids only, never a value (FR-023). |
| `CheckOptions` | `root: string`, `recipients: Set<string> \| null` (from `<root>/.sops.yaml`), `protectedKinds: Set<string>`, `pruneMarker: string` | The defaults are slam's protected kinds and `kustomize.toolkit.fluxcd.io/prune`. |
| Exit code | `0` ok, `1` findings, `2` usage or I/O error | FR-022 |

## @mbround18/web-telemetry (new modules)

| Entity | Fields | Rules |
|---|---|---|
| `Definition` | `listVersion: string`, `categories: Category[]`, `dataPoints: DataPoint[]` | A category is `essential` (always on) or optional. Ids are unique. `checkDefinition` returns a list of problems, and an empty list means valid. |
| `DataPoint` | `event: string`, `attributes: string[]`, `category: string` | A record whose event is not in the definition, or whose attribute is not in that data point's `attributes`, is dropped before buffering (FR-031). |
| `ConsentChoice` | `granted: string[]`, `method: "banner" \| "settings" \| "signal" \| "opt-out"`, `listVersion: string`, `at: number` (epoch ms from the clock port) | It is stored under `${storagePrefix}consent`. A stored `listVersion` different from the definition's means the visitor is asked again. GPC or DNT means no optional categories until the visitor chooses (FR-032). |
| `TelemetryRecord` | `event`, `attributes` (allowed and scrubbed), `time`, `visitId`, `pageId`, plus `traceId`/`spanId` when `signal` is `"traces"` | |
| `Buffer` | `capacity` (default 500), `batch` (default 50), `flushMs` (default 10,000) | When full, the oldest record is dropped. A flush happens at `batch` records, after `flushMs` and on `pagehide` (FR-034). |
| Transport state | `open` → `closed` | It closes for the rest of the page view on 404, 429 or a network error (FR-037). |
