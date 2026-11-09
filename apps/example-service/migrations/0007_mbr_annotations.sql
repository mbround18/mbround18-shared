-- Encounter capture (annotations): a copy of `crates/mbr-annotations/migrations/1505_mbr_annotations.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
-- mbr-annotations 1505: tag sets and annotations on any subject (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_tag_sets (
    tenant       uuid   NOT NULL,
    subject_kind text   NOT NULL CHECK (subject_kind ~ '^[a-z][a-z0-9_]{0,31}$'),
    tags         text[] NOT NULL DEFAULT '{}',
    PRIMARY KEY (tenant, subject_kind)
);

CREATE TABLE IF NOT EXISTS mbr_annotations (
    tenant       uuid        NOT NULL,
    subject_kind text        NOT NULL CHECK (subject_kind ~ '^[a-z][a-z0-9_]{0,31}$'),
    subject_id   text        NOT NULL CHECK (char_length(subject_id) BETWEEN 1 AND 200),
    tags         text[]      NOT NULL DEFAULT '{}',
    note         text        CHECK (note IS NULL OR char_length(note) BETWEEN 1 AND 4000),
    done_at      timestamptz,
    updated_at   timestamptz NOT NULL,
    PRIMARY KEY (tenant, subject_kind, subject_id)
);

CREATE INDEX IF NOT EXISTS mbr_annotations_updated_at ON mbr_annotations (tenant, updated_at);
