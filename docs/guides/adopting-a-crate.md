# Adopting a crate

Every crate and package in this repository is listed in [`llms.txt`](../../llms.txt) with a one-line purpose; [`llms-full.txt`](../../llms-full.txt) carries the full fragment for each (purpose, when not to use, features, environment, a wiring example and the test adapter). Paste either file into your assistant's context and ask it to wire the crate in.

## Rust

Pin to a tag. Tags move only through `CHANGELOG.md`.

```toml
[dependencies]
mbr-config = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
mbr-store-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["migrate"] }
```

- Adapters (Postgres, NATS, S3, Redis, …) are cargo features; the core crate always compiles without them.
- Every core crate ships an in-memory adapter (`Memory*`) for tests, so your unit tests never need a container.
- Secrets are `secrecy::SecretString`; read them with `expose_secret()` at the boundary only.

## TypeScript

Packages are consumed as workspace or git dependencies, not from npm:

```json
"dependencies": { "@mbround18/api-client": "github:mbround18/mbround18-shared#v0.4.0&path:packages/api-client" }
```

## Upgrading

Read the `Unreleased` and tagged sections of `CHANGELOG.md`; breaking changes list the migration step next to the entry. Bump the tag, run your tests.

## Reporting gaps

If a crate's fragment is unclear, fix `crates/<name>/llms.md` and run `make llms`; the generated files are checked in CI.
