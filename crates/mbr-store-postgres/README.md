# mbr-store-postgres

sqlx Postgres (and SQLite) adapter: hardened pool, error classification, advisory locks, keyset paging and a SKIP LOCKED job queue.

```toml
[dependencies]
mbr-store-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.1" }
```

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Spec: [`specs/007-storage`](../../specs/007-storage/spec.md).

## Beyond the pool

| Module | What it gives you |
|---|---|
| `paging::fetch_page(exec, base_sql, &["created_at", "id"], cursor, limit, keyset_of)` | Keyset paging on Postgres **and** SQLite: your `SELECT` becomes a subquery, the cursor a row-value predicate `(created_at, id) > ($1, $2)`, and `LIMIT limit + 1` decides `next_cursor`. Keysets are tuples of up to four bindable values; a tampered cursor is `StoreError::InvalidCursor` before any query. |
| `lock::advisory_xact_lock(&mut tx, lock::key_for("tenant", id))` | `pg_advisory_xact_lock` on a transaction: two transactions on one key serialise, commit or rollback releases it. `key_for` hashes `namespace || 0x00 || id` with SHA-256 so features never share a key by accident. |
| `store.begin_as(user_id)` / `rls::set_current_user(&mut tx, user_id)` | A transaction where `app.current_user_id` is set until it ends, so a `FORCE ROW LEVEL SECURITY` policy on `current_setting('app.current_user_id', true)` shows that user's rows only. The policy lives in your migrations; see [`docs/guides/user-secrets.md`](../../docs/guides/user-secrets.md). |
| `jobs::PgJobQueue::new(pool)` | The `mbr-store-core` `JobQueue` port over `mbr_jobs` (`jobs::JOBS_MIGRATION`; copy it into your migrations). `claim` is one `UPDATE … WHERE id = (SELECT … FOR UPDATE SKIP LOCKED) RETURNING`, so N workers never share a job; `fail` bumps `attempts` and applies `Backoff` in SQL. `with_clock(pool, FakeClock)` makes leases and backoff testable; `with_table("name")` validates the identifier. |

```rust
let page = fetch_page(store.pool(), "SELECT id, created_at, title FROM posts WHERE author = $1", &["created_at", "id"],
                      cursor.as_ref(), Limit::clamp(req.limit, 50, 500), |p| (p.created_at, p.id)).await?;

let mut tx = store.begin().await?;
advisory_xact_lock(&mut tx, key_for("invoice", &invoice_id)).await?;
// ... exclusive section ...
tx.commit().await.classify()?;

let jobs: PgJobQueue<EmailJob> = PgJobQueue::new(store.pool().clone());
jobs.enqueue("email", EmailJob { to }, None).await?;
while let Some(job) = jobs.claim(&["email"], Duration::from_secs(60)).await? {
    match send(&job.payload).await {
        Ok(()) => jobs.complete(job.id).await?,
        Err(e) => jobs.fail(job.id, Backoff::default(), &e.to_string()).await?,
    }
}
```
