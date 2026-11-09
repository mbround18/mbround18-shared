-- Encounter capture (encounters): a copy of `crates/mbr-encounters/migrations/1503_mbr_encounters.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
-- mbr-encounters 1503: encounters (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_encounters (
    id           uuid        PRIMARY KEY,
    tenant       uuid        NOT NULL,
    context_kind text        NOT NULL,
    context_id   text        NOT NULL,
    raw          text,
    reading      jsonb,
    person       uuid,
    occurred_at  timestamptz NOT NULL,
    ended_at     timestamptz,
    recorded_by  uuid,
    created_at   timestamptz NOT NULL,
    updated_at   timestamptz NOT NULL
);
-- One encounter per scanned code per context (FR-305). Not partial: NULLs are distinct, so
-- typed encounters (raw IS NULL) never collide, and ON CONFLICT can infer a plain index.
CREATE UNIQUE INDEX IF NOT EXISTS mbr_encounters_raw
    ON mbr_encounters (tenant, context_kind, context_id, raw);
CREATE INDEX IF NOT EXISTS mbr_encounters_person
    ON mbr_encounters (tenant, person, occurred_at);
CREATE INDEX IF NOT EXISTS mbr_encounters_member
    ON mbr_encounters (tenant, recorded_by, occurred_at);
CREATE INDEX IF NOT EXISTS mbr_encounters_context
    ON mbr_encounters (tenant, context_kind, context_id, occurred_at);
CREATE INDEX IF NOT EXISTS mbr_encounters_created
    ON mbr_encounters (tenant, created_at);
