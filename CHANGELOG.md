# Changelog

All notable changes to this repository are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions are git tags shared by every crate and package.

## [Unreleased]

### Added
- `mbr-config`: `NAME`/`NAME_FILE`/`NAME_BASE64` secret resolution over injectable `Lookup` + `FileReader`, figment `Loader` (defaults < TOML < `PREFIX_SECTION__KEY` env < CLI) with validation, standard clap arg groups (listen, static files, telemetry, database, TLS), `check-config` subcommand body with redacted TOML output, `StartError`/`Exit` with exit codes 0/1/2/3. `example-service` wires it and gains `check-config`. Guide: `docs/guides/config.md`.
- Workspace foundation: Cargo + pnpm workspaces, toolchain pin (1.99.1 / edition 2024), lint, deny and fmt policy, Makefile with `gc`, CI with SHA-pinned actions, cargo-chef distroless Dockerfile template, `xtask llms` generator with drift check, `example-service` placeholder.
