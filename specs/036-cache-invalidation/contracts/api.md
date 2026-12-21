# Public API: mbr-cache-local (036)

```rust
let cache: Arc<LocalCache<TokenHash, Grant>> = LocalCache::builder("mcp_grants")
    .ttl(Duration::from_secs(5))
    .max_entries(10_000)
    .salt(Salt::from_env("MBR_CACHE_MCP_GRANTS_SALT")?)   // or Salt::from_file, Salt::from_bytes
    .clock(FakeClock::new())                               // tests; SystemClock by default
    .build()?;

// The usual way to fill: ticket before the read, fill after it.
let grant = cache.get_or_load(&hash, || store.grant(&hash)).await?;   // E from the loader

// The same, by hand.
if let Some(g) = cache.get(&hash) { return Ok(g); }
let ticket = cache.ticket(&hash);
let g = store.grant(&hash).await?;
cache.fill(ticket, g.clone());            // -> Filled::{Stored, Refused}

// Ending something.
cache.forget(&hash).await?;               // local now; Err(AnnounceError) if the announce failed
cache.forget_many(&hashes).await?;        // one or more payloads under the limit
cache.clear();                            // local only

// Replicas.
let transport = PgInvalidations::new(pool.clone(), &hub);   // mbr-feed-postgres, feature invalidations
let _handle = attach(&cache, transport).await?;             // AttachHandle; Err(AttachError::NoSalt) without a salt

cache.metrics();                          // Arc<CacheMetrics>
```

## Traits

```rust
pub trait CacheKey { fn key_bytes(&self) -> Cow<'_, [u8]>; }
// Implemented for str, String, [u8], Vec<u8>, [u8; N], u64, i64, Uuid (feature uuid), and (A, B) tuples.

pub trait Invalidations: Send + Sync + 'static {
    fn announce(&self, namespace: &str, payload: String) -> impl Future<Output = Result<(), AnnounceError>> + Send;
    fn subscribe(&self, namespace: &str) -> impl Future<Output = Result<Receiver<Received>, AnnounceError>> + Send;
}

pub enum Received { Payload(String), Gap }   // #[non_exhaustive]; the cache parses and checks payloads
```

## Features

| Feature | Adds |
|---|---|
| `mem` | `MemInvalidations::pair()` and `::bus()`, plus `.drop_next()`, `.fail_next()`, `.gap()` and `.inject()` for tests |
| `testkit` | `testkit::invalidations_conformance(&a, &b, gap).await` |
| `otel` | Instruments `mbr_cache.hits`, `.misses`, `.forgets_local`, `.forgets_remote`, `.refused_fills`, `.clears`, `.evictions`, `.bad_payloads`, each labelled `cache=<name>` |
| `uuid` | `CacheKey` for `uuid::Uuid` |

## Errors

- **`AnnounceError`** (`#[non_exhaustive]`): `Transport(String)` and `TooLarge`.
- **`ConfigError`** (`#[non_exhaustive]`): `Name`, `Ttl`, `MaxEntries`, `MaxLoadTime`, `Missing` and `Salt`.
- **`AttachError`** (`#[non_exhaustive]`): `NoSalt`, `AlreadyAttached` and `Subscribe(AnnounceError)`.

None of the messages contains a key or a digest.

## Telemetry

Two spans:
- `cache.announce`, with `cache`, `count` and `outcome`.
- `cache.receive`, with `cache`, `kind` (`forget`, `gap` or `bad`) and `count`.

No key or digest appears in either.
