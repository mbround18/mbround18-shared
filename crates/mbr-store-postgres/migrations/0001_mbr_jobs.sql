-- Leased job queue table used by `mbr_store_postgres::jobs::PgJobQueue` (default table `mbr_jobs`).
-- Copy this file into your own `migrations/` directory (renaming the table if you pass a custom
-- one to `PgJobQueue::with_table`) so it is versioned with the rest of your schema.
CREATE TABLE IF NOT EXISTS mbr_jobs (
    id           UUID PRIMARY KEY,
    kind         TEXT        NOT NULL,
    payload      JSONB       NOT NULL,
    attempts     INTEGER     NOT NULL DEFAULT 0,
    available_at TIMESTAMPTZ NOT NULL,
    leased_until TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    last_error   TEXT
);

CREATE INDEX IF NOT EXISTS mbr_jobs_claimable
    ON mbr_jobs (kind, available_at)
    WHERE completed_at IS NULL;
