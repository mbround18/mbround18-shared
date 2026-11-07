# Contract: Resumable Upload Protocol (`mbr-resumable`, feature `axum`)

Offroad's protocol (spec decision 2), unchanged on the wire except for `scope` in `start`.
Mounted by the app under any prefix (examples use `/api/uploads`). All error bodies are
`application/problem+json` from `mbr-errors`.

## Wiring

```rust
let uploads = Uploads::builder(staging_dir, BlobStoreSink::new(blob_store))
    .chunk_size(1 << 20)
    .build()?;
let app = Router::new().nest("/api/uploads", mbr_resumable::router(uploads.clone()));
tokio::spawn(uploads.clone().sweep_every(Duration::from_secs(3600)));
```

`router(uploads)` takes an optional `.authorize(|parts: &Parts, scope: &str| -> Result<(), ApiError>)`
via `RouterOptions`; the default allows every scope (the app's auth layer still applies).

## Endpoints

| Method + path | Request | Success | Errors |
|---|---|---|---|
| `POST /` | JSON `{ scope, name, size, modified }` | `200` `UploadStatus` | 400 invalid name/scope/size, 400 empty file, 403 from `authorize`, 502 store |
| `GET /{id}` | — | `200` `UploadStatus` | 404 |
| `PUT /{id}/chunks/{n}` | body: raw bytes (`application/octet-stream`), header `x-crc32: <8 hex>` | `204` | 400 `n ≥ chunks`, 400 wrong length, 400 CRC mismatch, 400 missing/invalid `x-crc32`, 404 |
| `POST /{id}/complete` | — | `200` `UploadStatus` (`state` is `storing` or `done`) | 400 `missing chunks: 3, 7, …` (≤ 20 listed), 404 |

`UploadStatus`:

```json
{ "id": "3f1c…(24 hex)", "key": "sema-2026/IMG_0042.jpg", "storedKey": "sema-2026/IMG_0042.jpg",
  "size": 5242880, "chunkSize": 1048576, "chunks": 5, "state": "receiving",
  "error": null, "skipped": false, "received": [0, 1, 3] }
```

Rules:
- `start` is idempotent: the id is `upload_id("{scope}/{name}", size, modified, chunk_size)`; if
  an upload with that id exists, its status is returned. Before creating one, `start` also looks
  for the ids at every other allowed chunk size and resumes the first found at its own size.
- If the store already has `storedKey` at the same `size`, the upload is created `Done` with
  `skipped: true` and nothing is staged.
- `PUT` body limit is `chunk_size + 64 KiB`; anything larger is 413 before reading.
- A good chunk is written to `<n>.part.tmp`, `sync_data`, renamed to `<n>.part`. Re-sending a
  chunk that is already present with the same CRC is a 204 no-op.
- `complete` sets `Storing` and returns; the join and store run in a spawned task (`put_file`
  up to `store_attempts`, sleeping 2/4/8/16 s). Clients poll `GET /{id}` every 1500 ms while
  `storing`.
- Metrics (FR-061): `upload_bytes_total` counted per accepted chunk; spans
  `resumable.start|chunk|complete|store` with `outcome`.

## Client obligations (implemented by `@mbround18/offline`)

1. `start` → if `skipped` or `done`, finish (delete the device copy).
2. Send chunks not in `received`, smallest file first, parallel within the limiter, each with
   `x-crc32` and an `AbortSignal` from `chunkTimeoutMs`.
3. `complete`; poll `status` while `storing`; on `done` delete the device copy; on `failed` the
   item is `failed` with `error` and `retry(uid)` calls `complete` again.
