# Quickstart: validating 015

Prerequisites: the repo toolchain, Docker (for `integration`), wasm-pack and pnpm (for WASM and web).

1. **Cores alone (SC-007)**: `for c in mbr-tenancy mbr-codes mbr-people mbr-encounters mbr-gatherings mbr-annotations mbr-export; do cargo test -p $c; done`. Each passes with default features.
2. **No database in the default build**: `make deps-check` (asserts no sqlx without `postgres`).
3. **Fixtures through WASM (SC-001)**: `make capture-wasm-test` runs `wasm-pack test --node` for codes, people, encounters, annotations and export, then the `@mbround18/capture` vitest suite.
4. **Postgres adapters**: `make integration` includes the capture stores: the same raw twice gives one encounter and `again: true`; two typed encounters give two; `delete_person` removes encounters and annotations.
5. **Example**: `cargo run -p example-service`, then:
   - `curl -s -XPOST localhost:8080/api/capture/encounters -H 'content-type: application/json' -H 'Idempotency-Key: k1' -d '{"raw":"299987$AAIW1126$Michael$Bruno$Acme","occurred_at":"2030-01-01T00:00:00Z"}'` → 201, name `Michael Bruno`, `occurred_at` clamped to now.
   - the same body with `Idempotency-Key: k2` → `again: true`.
   - `curl -s localhost:8080/api/capture/export.csv` → header `met_at,name,company,...`, CRLF.
6. **Browser**: `make e2e` runs the Playwright area `capture` (fake scan source: name shown before the server answers, a repeat within 5 s ignored, a tag chip saved, CSV download defused).
