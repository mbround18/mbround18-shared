# Changelog

All notable changes to this repository are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions are git tags shared by every crate and package.

## [Unreleased]

### Added
- `mbr-errors`: `ApiError` with simple or RFC 9457 problem-details bodies, exactly-once logging with `error.kind`, task-local `request_id::scope`, `From` impls for `serde_json`, `sqlx`, `reqwest`, axum rejections and an async-graphql `ErrorExtensions` + `classify`. Guide: `docs/guides/errors.md`.
- `mbr-health`: `HealthCheck` trait with object-safe `DynHealthCheck`, `HealthChecks` registry (hard/soft, per-check timeout, panic isolation, `health.check` spans), `Report` text/JSON, `Readiness` flags with `max_cycle_age`, `testkit::assert_check_contract`, and (feature `axum`) `health_router` for `/healthz`, `/health/live`, `/readyz`, `/health/ready`. Guide: `docs/guides/health.md`.
- `mbr-testkit`: `Clock`/`RandomSource` traits with `SystemClock`/`OsRandom` and deterministic `FakeClock`/`FakeRandom`.
- `mbr-testkit-http`: `oneshot`/`send_json`/`get_json`/`get_bytes`, `RequestBuilderExt`, real-port `spawn`, `capture_logs`; re-exports `mbr-testkit`. `example-service` gains `app()` with `health_router` and `GET /api/boom`, tested in memory.
- `mbr-config`: `NAME`/`NAME_FILE`/`NAME_BASE64` secret resolution over injectable `Lookup` + `FileReader`, figment `Loader` (defaults < TOML < `PREFIX_SECTION__KEY` env < CLI) with validation, standard clap arg groups (listen, static files, telemetry, database, TLS), `check-config` subcommand body with redacted TOML output, `StartError`/`Exit` with exit codes 0/1/2/3. `example-service` wires it and gains `check-config`. Guide: `docs/guides/config.md`.
- Workspace foundation: Cargo + pnpm workspaces, toolchain pin (1.99.1 / edition 2024), lint, deny and fmt policy, Makefile with `gc`, CI with SHA-pinned actions, cargo-chef distroless Dockerfile template, `xtask llms` generator with drift check, `example-service` placeholder.
