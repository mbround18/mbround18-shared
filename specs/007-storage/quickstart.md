# Quickstart: Storage, Blobs, Sealing and Cache

```toml
# Cargo.toml — pick what you need; defaults are minimal
mbr-store-postgres = { git = "...", tag = "v0.x" }                       # feature "postgres" on by default
mbr-blob-core      = { git = "...", tag = "v0.x" }
mbr-blob-fs        = { git = "...", tag = "v0.x" }                       # or mbr-blob-s3
mbr-seal           = { git = "...", tag = "v0.x" }
[dev-dependencies]
mbr-store-testkit  = { git = "...", tag = "v0.x" }
mbr-blob-core      = { git = "...", tag = "v0.x", features = ["mem"] }
```
```rust
// build.rs:  mbr_store_postgres::migrations_build_script!();
static MIGRATOR: mbr_store_postgres::sqlx::migrate::Migrator = mbr_store_postgres::migrate!();
let store = PgStore::builder(db_args.into_config()?).migrator(&MIGRATOR).connect().await?; // migrates as owner, serves as app role
let blobs = FsBlobStore::builder("/var/lib/app/blobs").open().await?;                      // swap for S3BlobStore::connect(S3Config::from_env()?)
let sealer = Sealer::builder(KeyRing::from_env()?).build();                                // MASTER_KEY[_FILE|_BASE64]
let health = HealthChecks::new().hard("postgres", store.clone()).hard("blobs", blobs.clone()).finish();
let ct = sealer.seal(&RecordBinding { table: "users", id: &id, tenant: None, schema_version: 1 }, &pt)?;
```

Tests: `mbr_store_testkit::blob_store_conformance!(|| async { MemoryBlobStore::new() });` — no containers. Container suites: `make test-integration` (Docker required; everything is `#[ignore]` otherwise).

TLS is required for non-loopback Postgres/Mongo/Redis; opt out with `.danger_plaintext(true)` on the `PgStore` builder, `MongoConfig` or `RedisConfig` (`S3_ALLOW_HTTP=true` for an `http://` S3 endpoint). Guide: `docs/guides/storage.md`.
