# Storage, persistence, caching and messaging patterns across the sibling Rust repos

Extracted 2026-11-05 from `~/development/*`. Source material for the storage/events/blob/seal specs.

## Version skew to settle
- sqlx: 0.9 in finops, gh-audit, nats-map, offroad, fathom; 0.8 in slam-usa.
- async-nats: 0.50 in gh-audit, nats-map; 0.38 in slam-usa.
- sha2 0.10 vs 0.11; redis 0.27 and 1.4 both in viki; chacha20poly1305 0.10/0.11.

## 1. sqlx
| Repo | Pool / connect | Migrations | Tests |
|---|---|---|---|
| slam-usa | `libs/store/src/lib.rs:43` connect(Option<&str>), max 10, acquire 5s | per-service `migrations/`, `static MIGRATIONS` + build.rs | `#[sqlx::test(migrations=...)]` |
| finops | `crates/finops-store/src/lib.rs:32` connect_as_app (after_connect SET ROLE finops_app); open() migrates as owner | 0001..0011 | `#[sqlx::test(migrator = ...)]` |
| fathom | `apps/keel/server/src/db.rs:33-57` migrate as owner (1 conn), connect() after_connect set role keel_app | 13 files | per-test schema via search_path |
| gh-audit | `crates/knock-knock/src/db.rs:5` max 5, inline migrate | root migrations | none |
| offroad | `apps/showcase-admin/src/db.rs:8` | one file | none |
| nats-map | `crates/natsmap-store/src/lib.rs:43-79` SQLite WAL, in_memory() 1 conn | 0001_init | in-memory |

- Runtime `query`/`query_as` everywhere (no DB at build time). No tx helper; `pool.begin()` 40+ sites in fathom.
- Error classification x3: slam `api_error` (SQLSTATE 23514|23502|23503|23505|22P02|22007 → 400), finops `store_error` (23505|23503 → Conflict, else Unavailable), nats-map `db_err`.
- finops `lock_household` pg_advisory_xact_lock; `jobs.rs:189` FOR UPDATE SKIP LOCKED job queue behind `JobQueue` port with `MemoryJobQueue` fake.
- Owner/app role split (finops, fathom): migrate as owner over 1 conn, then serving pool with `SET ROLE`; never leak URL in errors.
- Duplicates: 13 copies of `build.rs` rerun-if-changed=migrations; "migrate up to version N" test helper ×4; `SELECT 1` readiness ping ×3.
- Reference: slam `libs/store` (connect/migrate/ping/ready_check/api_error + `cursor.rs` keyset pagination); finops/fathom for role split; fathom per-test schema harness.

### Encryption at rest (3 XChaCha20-Poly1305 impls)
- finops `crates/finops-crypto`: `version(1)||nonce(24)||ct`, `RecordBinding{id,household_id,table,schema_version}` AAD, Zeroizing output, per-table subkeys, blind indexes, hash chain, chunked stream, injected RandomSource.
- fathom `apps/keel/server/src/seal.rs`: envelope (per-item data key wrapped by master key from `--master-key-file`, mode 0400 enforced), `"KS1"||wrap_nonce||wrapped_dk||nonce||ct`, AAD bound.
- viki `crates/db/src/security.rs:54-130`: `v1:<b64 nonce>:<b64 ct>`, NO AAD, copy-pasted twice.

## 2. MongoDB
- bopomofo `crates/store-mongo`: `MongoStores::connect(uri)` 5s server selection, db from URI, idempotent indexes incl TTL; typed private doc structs; RPITIT ports in `crates/accounts/src/ports.rs:37-104`; fakes modules; ordered cascade-delete list; `#[ignore]` tests needing MONGODB_URI; clap `env = "MONGODB_URI"`.
- slam devbot `tools/devbot/src/store.rs`: `enum Store { Mongo{..}, Memory{..} }` enum dispatch, ping at connect.

## 3. Diesel
- viki `crates/db`: r2d2 pool with `DB_POOL_*` env knobs, embed_migrations, RLS helpers, `TestDb` per-test database; free functions per module; sync pool from async (blocking risk).
- lyre: `static POOL: LazyLock<PgPool>`, panics on missing env.
- Duplicate: Postgres LISTEN/NOTIFY via raw tokio_postgres loop in viki `notify.rs` and lyre `listener.rs`.

## 4. Object storage / blobs
- slam `libs/objectstore` (~3.2k lines, rusty-s3+reqwest): enum Store{S3,Memory}; from_env(S3_ENDPOINT/ACCESS_KEY/SECRET_KEY/PUBLIC_ENDPOINT); put/put_file/get/stream/stream_range/download_to/head/delete/copy/exists/list_prefix/delete_prefix; presigned upload_ticket; ensure_bucket/cors/expiry; multipart 8MiB; BucketPrefix 63-char; strips presigned URLs from errors.
- offroad `crates/showcase-object-store` (object_store 0.14): s3_bucket/dir_bucket, PrefixStore, `attributes(key)` content-type/cache-control; ports `Source`/`Cache` RPITIT; InMemory for tests; content-addressed media_id.
- finops `blobs.rs` DirBlobStore write-once temp+create_new+rename, modes 0700/0600.
- valheim-muninn `crates/json-file` write_atomic; `crates/redb-store`.
- Duplicate: atomic temp-then-rename ×4; two S3 clients; sha256/blake3 file hashing; `hex::encode(Sha256::digest)` token hashing ×2.

## 5. Redis (viki)
- `ConnectionManager` in AppState but `Client::open` per request in 3 places; cache-aside GET/SET_EX 300; list job queue LPUSH/BLPOP; `SET NX EX` dedupe locks and webhook idempotency with in-memory fallback; key naming `viki:<area>:<sub>:<id>`; tower_governor custom KeyExtractor on identity; health PING → degraded not 503.

## 6. NATS / JetStream
- slam `libs/bus`: `connect_client` passes creds via ConnectOptions (URL creds ignored by async-nats!); `enum Bus{JetStream,Memory}` with recorded Published + set_failing + subject_matches; `ensure_stream_spec` widening, file storage, 120s dup window; publish sets Nats-Msg-Id, awaits PubAck; **transactional outbox** (`outbox.rs`: OUTBOX_SQL, write_audit in tx, relay_once, spawn_relay, RelayWaker, health); KV leases; feature switches from KV.
- **Consumer loop copy-pasted 7×** in slam (MAX_DELIVER/RETRY_DELAY/ACK_WAIT, Disposition{Ack,Retry,DeadLetter}, pull consumer recreate loop, dead-letter `*.dead`).
- gh-audit: 3× identical stream decl; durable pull consumers with attempt-indexed BACKOFF table, Term on permanent errors; inline fallback when NATS_URL unset.
- nats-map `crates/natsmap-nats`: ConnectionManager with ArcSwap, `CredentialSpec{Creds,NKey,Token,UserPassFile,UserPass,None}`, reconnect cap 4s, drain 5s, watch channel state; testcontainers nats:2-alpine -js harness.
- No generic envelope anywhere.

## 7. Abstraction styles
- RPITIT ports + generics + fakes in core (finops, bopomofo, offroad, valheim).
- `trait_variant` + `dynosaur` (nats-map `natsmap-core/src/ports.rs`) — most principled async-trait+dyn answer.
- Enum dispatch Real|Memory (slam).
- Free functions over pool (viki, lyre, gh-audit, fathom).
- `Clock` port defined 3× (finops, nats-map, valheim).

## 8. Health
- slam `health_router_with(check)` + `ready_check(pool)`; fathom select 1 → 503; viki JSON per backend w/ degraded; nats-map watch<bool> ready flag; others static ok. Nobody probes NATS.

## 9. Config
- slam `Settings::from_env`; nats-map figment defaults<file<env<CLI + validate; clap env w/ hide_env_values; `*_FILE` convention (finops, gh-audit `env_or_file`, viki `env_var` NAME/NAME_FILE/NAME_BASE64); fathom SecretString.

## Recommended split (agent's recommendation)
store-core, store-postgres (+sqlite), store-mongo, blob-core/blob-s3/blob-fs, seal, events-core/events-nats/events-outbox, cache-redis, config-env, health.
Order of value: events-nats consumer loop → store-postgres → config-env → seal → blob → mongo/redis.
