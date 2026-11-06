-- mbr-events-outbox 0001: the transactional outbox table.
-- State is derived: pending (sent_at IS NULL AND failed_at IS NULL), sent, failed.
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

-- The relay's claim query: pending rows in creation order, cheap to scan.
CREATE INDEX IF NOT EXISTS mbr_outbox_pending_idx
    ON mbr_outbox (next_attempt_at, created_at)
    WHERE sent_at IS NULL AND failed_at IS NULL;

-- purge_sent_before(cutoff).
CREATE INDEX IF NOT EXISTS mbr_outbox_sent_at_idx
    ON mbr_outbox (sent_at)
    WHERE sent_at IS NOT NULL;
