# Test ledger: slam-usa Harvest Follow-ups

Every slam test is accounted for here: ported (with its new name), rewritten or dropped with a reason (SC-001).

## mbr-typst (SLAM `libs/typst/tests/render.rs`, 13 tests)

| slam | new | notes |
|---|---|---|
| every_kind_renders_for_every_audience_marked_dated_and_reproducible | render.rs the_fixture_renders_a_dated_reproducible_pdf_with_its_title_in_the_text | kinds, audiences and marking dropped (slam policy) |
| deck_is_16_by_9_with_one_page_per_slide | render.rs page_size_comes_from_the_template | ported |
| the_ident_is_the_only_identity_in_the_bytes | render.rs the_ident_and_timestamp_are_the_only_identity_in_the_bytes | ported |
| a_bulletin_that_needs_two_pages_is_too_long | render.rs max_pages_refuses_a_longer_document | ported |
| a_fifty_page_report_renders_quickly | render.rs a_fifty_page_document_renders_within_budget | ported |
| images_render_from_provided_asset_bytes_with_their_source_note | render.rs the_brand_logo_is_served_at_its_virtual_path | assets are now the brand logo only |
| a_template_that_replaces_the_page_furniture_is_refused | dropped | marking and page furniture were slam policy |
| a_font_the_brand_does_not_carry_is_a_font_error | render.rs a_font_the_brand_does_not_carry_is_a_font_error | ported |
| templates_cannot_reach_files_packages_or_the_clock | sandbox.rs a_package_import_is_refused, a_host_file_is_refused, today_is_the_options_timestamp_in_any_offset | split in three |
| a_template_cannot_claim_the_crate_namespace | render.rs a_template_cannot_claim_the_virtual_data_paths | ported |
| the_template_set_carries_every_kind | render.rs template_set_entries_must_name_its_files_and_documents_must_exist | kinds became caller documents |
| png_previews_are_one_per_page_sized_by_density_and_reproducible | render.rs png_output_is_one_image_per_page_sized_by_density_and_reproducible | ported |
| png_previews_enforce_the_same_rules_as_pdfs | render.rs png_output_enforces_the_same_rules_and_a_density_range | the PNG page cap is now an error, not truncation |

New, with no slam counterpart: render (a_syntax_error_reports_its_file_and_line, a_content_shape_the_template_cannot_use_reports_its_json_pointer, error_display_never_contains_content_values, brand_fonts_are_served_after_the_bundled_ones_and_bad_faces_are_refused), sandbox (an_unknown_virtual_path_is_refused, the_virtual_files_are_served, an_undecodable_logo_is_an_asset_error, csl_and_xml_files_are_refused_by_the_template_set, system_fonts_are_never_loaded), determinism (5), fonts (2), span (1) and one doctest.

## @mbround18/k8s-sops-check (SLAM `scripts/k8s-sops-check.test.ts`, 34 tests)

| slam | new | notes |
|---|---|---|
| one passing file per format, to the recipients in .sops.yaml | check.test.ts › passing › one passing file per format, to the recipients in .sops.yaml | Calls `checkFiles` directly; the exit codes are covered in cli.test.ts |
| before the first ciphertext: no .sops.yaml and no .sops file passes | check.test.ts › passing › before the first ciphertext: no .sops.yaml and no .sops file passes | ported |
| a ConfigMap with data, and a Secret YAML with neither data nor stringData, pass | check.test.ts › passing › a ConfigMap with data, and a Secret YAML with neither data nor stringData, pass | The ConfigMap's value is the planted marker |
| rule 1: a file under secrets/ without the .sops infix | check.test.ts › rule 1 › a file under secrets/ without the .sops infix | ported |
| rule 1: at any depth | check.test.ts › rule 1 › at any depth | Path made generic |
| rule 2: a dotenv file without SOPS metadata | check.test.ts › rule 2 › a dotenv file without SOPS metadata | ported |
| rule 2: a dotenv file that does not parse | check.test.ts › rule 2 › a dotenv file that does not parse | ported |
| rule 2: a JSON file that does not parse | check.test.ts › rule 2 › a JSON file that does not parse | ported |
| rule 2: a JSON file without a sops object | check.test.ts › rule 2 › a JSON file without a sops object | Marker planted |
| rule 2: a binary file without SOPS metadata | check.test.ts › rule 2 › a binary file without SOPS metadata | ported |
| rule 2: SOPS metadata without a MAC | check.test.ts › rule 2 › SOPS metadata without a MAC | Marker planted |
| rule 3: one dotenv value that is not ENC[…] | check.test.ts › rule 3 › one dotenv value that is not ENC[…] | ported |
| rule 3: an empty dotenv value passes, since sops has nothing to encrypt | check.test.ts › rule 3 › an empty dotenv value passes, since sops has nothing to encrypt | ported |
| rule 3: an empty JSON string passes, a whitespace one does not | check.test.ts › rule 3 › an empty JSON string passes, a whitespace one does not | ported |
| rule 3: a plaintext dotenv comment | check.test.ts › rule 3 › a plaintext dotenv comment | ported |
| rule 3: one JSON leaf that is not ENC[…] | check.test.ts › rule 3 › one JSON leaf that is not ENC[…] | ported |
| rule 3: a JSON leaf that is a number, not a string | check.test.ts › rule 3 › a JSON leaf that is a number, not a string | ported |
| rule 3: binary data that is not ENC[…] | check.test.ts › rule 3 › binary data that is not ENC[…] | ported |
| rule 4: one recipient missing | check.test.ts › rule 4 › one recipient missing | ported |
| rule 4: one recipient extra | check.test.ts › rule 4 › one recipient extra | ported |
| rule 4: one recipient replaced, so the count still matches | check.test.ts › rule 4 › one recipient replaced, so the count still matches | ported |
| rule 4: a .sops file with no .sops.yaml to compare against | check.test.ts › rule 4 › a .sops file with no .sops.yaml to compare against | ported |
| rule 5: a kind: Secret YAML with data: | check.test.ts › rule 5 › a kind: Secret YAML with data: | ported |
| rule 5: a kind: Secret YAML with stringData:, as the second document | check.test.ts › rule 5 › a kind: Secret YAML with stringData:, as the second document | ported |
| rule 6: a kustomization lists the remote resource ${scheme}… (loop ×4) | check.test.ts › rule 6 › a kustomization lists the remote resource ${scheme}… (×4) | Loop kept: https, http, git@, github.com |
| rule 6: a remote component, quoted, in a nested kustomization | check.test.ts › rule 6 › a remote component, quoted, in a nested kustomization | ported |
| every rule at once: each named with its file, no value printed | check.test.ts › output › every rule at once: each named with its file, no value printed | ported |
| render: every data kind carrying the prune opt-out passes, beside other kinds | render.test.ts › every data kind carrying the prune opt-out passes, beside other kinds | Calls `checkRender` directly |
| rule 7: a ${kind} without kustomize.toolkit.fluxcd.io/prune: disabled (loop ×4) | render.test.ts › rule 7 › a ${kind} without kustomize.toolkit.fluxcd.io/prune: disabled (×4) | Loop kept; object names made generic |
| rule 7: the annotation under labels, or with another value, does not count | render.test.ts › rule 7 › the annotation under labels, or with another value, does not count | ported |
| rule 7: a kind named Cluster from another API group is not a data kind | render.test.ts › rule 7 › a kind named Cluster from another API group is not a data kind | ported |
| rule 8: a render containing a Namespace, once the environment has dropped it | render.test.ts › rule 8 › a render containing a Namespace, once the environment has dropped it | ported |
| rule 8 not yet on: a Namespace must still carry the prune opt-out | render.test.ts › rule 8 › not yet on: a Namespace must still carry the prune opt-out | ported |
| render: an unreadable file or a missing environment is an argument error | cli.test.ts › render mode › exit 2 for an unreadable file, a missing environment or extra arguments | Rewritten as a CLI test; now also covers `--render ENV` with no file and an extra argument |

New: cli.test.ts (exit codes, argument errors, the bin run from under node_modules) and the configurable protected kinds and prune marker.

## @mbround18/web-telemetry (SLAM `packages/telemetry/test/*`, 161 test runs, 71 of them scrub vectors)

Baseline before porting: the existing `index` (8), `browser` (14) and `faro` (2) tests, 24 in all, which are not edited and still pass. After: 180 tests in 8 files.

### definition.test.ts (17 → 16)

| slam | new | notes |
|---|---|---|
| the shipped definition passes every rule | the fixture definition passes checkDefinition | rewritten against an invented fixture |
| versions are read from the file | dropped | slam's definition.json is not shipped; listVersion is covered by the fixture tests |
| every attribute key and span name appears in exactly one data point (+ 2 broken duplicates) | each event is in exactly one data point (+ broken duplicate) | data points are keyed by event; an attribute key may appear in several |
| the typed attribute keys and span names are exactly the file's | eventNames / attributeKeys return the fixture's lists | rewritten |
| ids match ^[a-z_]{2,32}$; broken: capital, digit, one letter or 33 letters | same rules on category ids | ported |
| categories appear in the order baseline, remember, usage, device…; broken: out of order | the essential category comes first | slam's fixed order became "essential first" |
| broken: a category with no points, or with 11; broken: no categories, or 7 | 1–6 categories, 1–10 points each | ported |
| exactly one category has optional:false; broken: none, or two | exactly one category is essential (+ broken) | `optional:false` renamed `essential:true` |
| categoriesFor('console') drops publicOnly points | dropped | publicOnly and the console are slam-only |
| dataPointsFor names a category's points in order | ported | |
| remember alone needs a lasting id; search alone is public only | dropped | slam-only data-point flags |

### consent.test.ts (25 → 20)

| slam | new | notes |
|---|---|---|
| keys slam-usa:privacy and slam-usa:visitor | consentKey is `${prefix}consent` | no visitor key |
| privacy saved as { v:1, listVersion, categories, madeAt, how } | saved as {granted, method, listVersion, at} | new shape |
| no stored value and no signal: no choice | ported | |
| "Agree" turns on every optional category; "Customize" sets each | choiceFor with "all", "none" and ids | ported |
| stored listVersion differs; listChanged false; unreadable value never read as Agree; a store whose get throws | ported | 4 tests |
| a browser privacy signal is treated as Disagree; a stale or unreadable value with a signal reads as the signal | defaultGranted / decide with GPC, DNT and optedOut | ported, plus a defaults-argument test |
| how: 'signal' is never written | saveConsent never writes method "signal" | ported |
| signed-in staff tracked with every optional category on | dropped | staff subject is slam-only |
| decide returns a fresh array each time | ported | |
| storage refused → set returns false; a store whose set throws is refused | saveConsent returns false | ported |
| 7 visitor-record tests | dropped | the visitor-id store is slam-only; the core keeps no lasting id |
| saving a choice never deletes the privacy key | saving a choice never removes the consent key | ported |
| a clock that runs backwards gives 0 days since the last visit | dropped | belonged to the visitor store |

New: allowed() always includes the essential category; optionalCategories; listChanged edge cases.

### core.test.ts (40 → 38)

| slam | new | notes |
|---|---|---|
| traceparent is 00-<32hex>-<16hex>-01 | the record handle's traceparent | ported against record() |
| the request span is a client span | record with kind "client" and a parent → traces shape | rewritten |
| request outcomes: http_error, network_error, aborted | failed records get status 2 / severity ERROR | no request() wrapper |
| records before start() stay in memory; sent once on; dropped on {on:false} | dropped | start/pending gating is slam-only; consent applies at once |
| buffer: 500 records at most, the newest dropped | buffer full drops the oldest and counts it | changed by design |
| flush every 10 s (2); at most one request in flight; no retry | ported, plus a flushMs option test | |
| flush(true) hands the sink final | pageHidden() sends final batches | order [false, true, true] |
| a 429, 404 or network error stops sending (×2) | ported | |
| error dedupe slam.error.count | error() dedupe → error.count | key made neutral |
| errors are scrubbed | ported | |
| request() runs run untouched when the core throws | dropped | no wrapper; "never throws" has its own test |
| 5 click tests | describeControl tests | a pure function; the site records the click |
| ui.click is the parent of requests within 2 s | dropped | callers pass {parent} |
| views: first a load, later navigate, each a new trace | dropped | the site records page.view |
| every span carries tab id, build, subject and categories | `common` attributes on every record | subject dropped |
| encoder rejects keys outside the categories; categories apply at once; encode() drops names and keys | allowlist, revocation purge and encode-filter tests | ported |
| usage adds the sequence; search scrubbed; console never sends it | text is scrubbed before buffering | slam's search/console rules dropped |
| OTLP/JSON: one resource, scope @slam/telemetry | scope @mbround18/web-telemetry; logs match otlpLogs; traces shape | split per signal |
| 5 staff/visitor re-marking tests | dropped | subject is slam-only |
| consent() records consent.choice | consent() saves and applies the choice | no consent.choice record |
| load() records page.load; leaves out missing timings | adapters/browser navigationTimings | moved |
| leave() is usage only; leave() before any view | dropped | slam-only page.leave |

### browser.test.ts (8 → 10)

Sink statuses, network error, sendBeacon final with fallback, refused storage, privacy signals, crypto random, flushOnPageHide and vitals: ported to `adapters/browser.test.ts`. New: browserPorts wiring, `dev`, navigationTimings.

### scrub.test.ts (4 definitions, 71 runs → 72)

The vectors' shape, example-domain-only fixtures, each vector and idempotence: ported, with `scrub-vectors.json` carried over (`slam.example.com` → `www.example.com`, 7 places). New: scrubUrl's `{keep, routes}` options.

## SC-002: an existing user, unchanged

2026-12-08: in a scratch clone of shadow-run (c8728b4), `apps/web`'s `@mbround18/web-telemetry` dependency pointed at this branch's `packages/web-telemetry`. `pnpm install` and `pnpm --filter ./apps/web build` (graphql-codegen, `tsc -b`, vite build) passed with no code changes. shadow-run has no telemetry tests of its own. Nothing was committed to shadow-run.

## T045: batch gate

2026-12-08, on b73a9dc: `make web-check` and `make k8s-check` pass. `make check` passes every step (fmt, lint, test, deny, llms-check, deps-check, bindings-check, wasm-check) except `templates-check`, which fails identically on `main` (3a1c291 added the `e2e-a11y` job to `ci.yml` but not `templates/ci.yml`); the v0.3.0 release PR fixes that drift.
