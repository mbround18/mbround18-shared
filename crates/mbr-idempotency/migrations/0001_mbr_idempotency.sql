-- mbr-idempotency 0001: one row per (principal, Idempotency-Key).
-- state 0 = in flight (leased_until set), 1 = done (status, headers, body set).
CREATE TABLE IF NOT EXISTS mbr_idempotency (
    principal    text        NOT NULL,
    key          text        NOT NULL,
    fingerprint  bytea       NOT NULL,
    state        smallint    NOT NULL,
    status       smallint,
    headers      jsonb,
    body         bytea,
    leased_until timestamptz,
    expires_at   timestamptz NOT NULL,
    PRIMARY KEY (principal, key),
    CONSTRAINT mbr_idempotency_state CHECK (state IN (0, 1))
);

-- sweep(now): DELETE ... WHERE expires_at <= now.
CREATE INDEX IF NOT EXISTS mbr_idempotency_expires_at_idx ON mbr_idempotency (expires_at);
