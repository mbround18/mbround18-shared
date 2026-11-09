-- Encounter capture (gatherings): a copy of `crates/mbr-gatherings/migrations/1504_mbr_gatherings.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
-- mbr-gatherings 1504: gatherings and places as checked JSON bodies (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_gatherings (
    id     uuid  PRIMARY KEY,
    tenant uuid  NOT NULL,
    body   jsonb NOT NULL
);

CREATE INDEX IF NOT EXISTS mbr_gatherings_tenant ON mbr_gatherings (tenant);

CREATE TABLE IF NOT EXISTS mbr_places (
    id     uuid  PRIMARY KEY,
    tenant uuid  NOT NULL,
    body   jsonb NOT NULL
);

CREATE INDEX IF NOT EXISTS mbr_places_tenant ON mbr_places (tenant);
