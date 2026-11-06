-- Transactional outbox: a copy of `crates/mbr-events-outbox/migrations/0001_mbr_outbox.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
CREATE TABLE IF NOT EXISTS mbr_outbox (
    id              uuid        PRIMARY KEY,
    subject         text        NOT NULL,
    headers         jsonb       NOT NULL DEFAULT '{}'::jsonb,
    payload         bytea       NOT NULL,
    created_at      timestamptz NOT NULL,
    next_attempt_at timestamptz NOT NULL,
    attempts        integer     NOT NULL DEFAULT 0,
    sent_at         timestamptz,
    failed_at       timestamptz,
    last_error      text,
    CONSTRAINT mbr_outbox_terminal CHECK (sent_at IS NULL OR failed_at IS NULL)
);

CREATE INDEX IF NOT EXISTS mbr_outbox_pending_idx
    ON mbr_outbox (next_attempt_at, created_at)
    WHERE sent_at IS NULL AND failed_at IS NULL;

CREATE INDEX IF NOT EXISTS mbr_outbox_sent_at_idx
    ON mbr_outbox (sent_at)
    WHERE sent_at IS NOT NULL;
