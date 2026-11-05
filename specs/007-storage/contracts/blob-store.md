# Contract: BlobStore and Presign

Every adapter (`MemoryBlobStore`, `FsBlobStore`, `S3BlobStore`, `Prefixed<S>`) must pass `blob_store_conformance!`, which checks exactly these rules.

## Keys

`BlobKey::new(s)` accepts UTF-8 strings that are non-empty, ≤ 1024 bytes, contain no NUL, no `..` segment, no empty segment (`a//b`), no leading `/`, no trailing `/`. Rejections are `BlobError::InvalidKey(reason)` and happen before any I/O. Adapters receive only validated keys; `list`/`delete_prefix` take a raw `&str` prefix that must satisfy the same rules except it may be empty or end with `/`.

## Operations

| Op | Semantics | Errors |
|---|---|---|
| `put(key, body, opts)` | Replaces the object atomically: a concurrent `get` sees either the old or the new object, never a partial one. `opts.if_none_match = true` → create-only; existing key → `AlreadyExists`. Returns `BlobMeta` with `size` equal to bytes written and `content_type` echoed from `opts`. | `AlreadyExists`, `TooLarge`, `Unavailable`, `Other` |
| `get(key)` | `Ok(None)` when missing. `Blob.meta.size` equals body length. | `Unavailable`, `Other` |
| `get_range(key, a..b)` | Bytes `[a, b)` clamped to object size; `a >= size` → empty body with `meta.size` = object size. `Ok(None)` when missing. | as `get` |
| `head(key)` | `Ok(None)` when missing. Same `size`, `content_type`, `etag` as the `put` return value. | as `get` |
| `delete(key)` | Idempotent: deleting a missing key is `Ok(())`. | `Unavailable`, `Other` |
| `list(prefix, continuation, limit)` | Lexicographic by key; `limit` honoured (`items.len() <= limit`); `continuation` is opaque and adapter-specific; `None` continuation means exhausted. Objects whose key equals the prefix are included. `common_prefixes` may be empty (adapters are not required to fold directories). | `Unavailable`, `Other` |
| `copy(from, to)` | Server-side where possible; `from` missing → `NotFound`; overwrites `to`. | `NotFound`, … |
| `delete_prefix(prefix)` | Returns count deleted; `0` when nothing matched; must be safe for prefixes with ≥ 10 000 objects (adapter batches). | |

`etag` is adapter-specific (S3 etag, fs weak etag, memory sha256); the suite only checks it is `Some` after `put` and changes after a `put` with different content.

## Body

`Body::Bytes` and `Body::Stream` are both accepted by every adapter. `Body::Stream` with `size_hint: None` must work (S3 switches to multipart). Adapters must not buffer the whole stream in memory when `size_hint` exceeds 16 MiB.

## Presign (capability)

Only `S3BlobStore` and `MemoryBlobStore` (returning `memory://<key>?exp=<ts>` for tests) implement it.

- `presign_get(key, ttl)` / `presign_put(key, ttl, opts)`: URL valid for `ttl` (≤ 7 days, otherwise `BlobError::Config`); signed for `S3_PUBLIC_ENDPOINT` when configured, else the internal endpoint.
- `upload_ticket(key, ttl, constraints)`: wraps `presign_put`; `constraints` are returned to the caller for post-upload verification, not enforced by the signature (research R5).
- **URL scrubbing**: any error path that might carry a URL passes it through `scrub_url(url) -> "<scheme>://<host>/<path>"` dropping the query string. The conformance suite for Presign triggers an error with a presigned URL in play and asserts the signature parameter name `X-Amz-Signature` does not appear in `Display` or `Debug` of the error.

## Health

Each adapter implements `HealthCheck`: memory → `Up`; fs → root exists, is a directory, is writable (`Down("blob_fs: <reason>")` otherwise); s3 → `list(prefix, limit 1)` within 2 s (`Down("s3: unavailable")`).

## Spans

`blob.put`, `blob.get`, `blob.get_range`, `blob.head`, `blob.delete`, `blob.list`, `blob.copy`, `blob.delete_prefix`, `blob.presign` with attributes `blob.system` (`memory`|`fs`|`s3`), `blob.key` (only when `tracing` level is debug), `blob.size`. Never record URLs or credentials.

## Filesystem specifics (`mbr-blob-fs`)

- Data path `<root>/<key>`; temp file `<root>/<dir>/.<name>.<random>.tmp`; write → `fsync(file)` → `rename` → `fsync(dir)`.
- Directory mode 0700, file mode 0600 by default (`cfg(unix)`); the temp file is created with the final mode.
- `write_once`: `put` on an existing key → `AlreadyExists` regardless of `if_none_match`; the temp+rename path uses `rename` only after a `create_new` check and `renameat2(RENAME_NOREPLACE)` is not required (small race documented).
- Sidecar `<path>.mbrmeta` for `content_type`/`cache_control`; keys ending in `.mbrmeta` are rejected as `InvalidKey`.
- Path escape test: keys `../x`, `a/../../x`, `/etc/passwd`, `a\0b` are rejected; symlinked subdirectories pointing outside the root are rejected after canonicalisation.

## S3 specifics (`mbr-blob-s3`)

- ≤ 16 MiB known size → single `put_opts`; otherwise `WriteMultipart` with 8 MiB parts, 4 in flight, aborted on error.
- `object_store::Error::NotFound` → `Ok(None)` for `get`/`head`, `NotFound` for `copy`; `AlreadyExists`/`Precondition` → `AlreadyExists`; `Generic`/`Timeout`/connection errors → `Unavailable`.
- `PutOptions.content_type` → `Attribute::ContentType`; `cache_control` → `Attribute::CacheControl`; `if_none_match` → `PutMode::Create`.
- `ensure_bucket(create)`: without `bucket-admin` only `create = false` is supported (missing bucket → `Config`); with it, HeadBucket/CreateBucket/PutBucketCors via `aws-sigv4` + `reqwest`. `apply_cors` default rule set when `None` is passed: origins from `S3_CORS_ORIGINS` (comma list), methods `GET, PUT, HEAD`, headers `*`, expose `ETag`, max age 3600.
