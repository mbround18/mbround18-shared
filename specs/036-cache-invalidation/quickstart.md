# Quickstart: validating mbr-cache-local (036)

## Core, no database

```sh
cargo test -p mbr-cache-local --all-features
```

What the tests show:
- **`guard`**: every ordering of ticket, local forget, remote forget, clear and fill, on a fake clock. A value read before a forget or a clear is never stored, and one read after is stored (US2, SC-002). Old tickets are refused.
- **`bounds`**: an entry misses at exactly its lifetime, the cache never exceeds `max_entries`, expired entries go first and then the oldest (US3).
- **`replicas`**: two caches on the mem bus share forgets (US1). A gap clears every attached cache. A dropped message is bounded by the lifetime. Bad payloads are counted and ignored. With no transport, the cache works locally (US4).
- **`no_keys`**: captured spans, logs and metric labels contain no key and no digest (SC-005).

## Postgres

```sh
cargo test -p mbr-feed-postgres --features invalidations,integration --test invalidations
```

What the tests show:
- The conformance suite passes against `PgInvalidations`.
- Two hubs on one database: a forget on one is applied by the other within 100 ms (SC-001).
- Killing the listener with `pg_terminate_backend`: the cache clears on reconnect.
- With the pool closed, `forget` returns `AnnounceError` and the local entry is still gone.

Containers carry the label `org.mbround18.shared=test`; `make clean-house` removes them.

## By hand

Run the guide's example in two terminals against one database:
1. Call it in both, so each caches the value.
2. Revoke in one.
3. The other's next call reads the database again.
