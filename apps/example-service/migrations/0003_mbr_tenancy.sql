-- Encounter capture (tenancy): a copy of `crates/mbr-tenancy/migrations/1501_mbr_tenancy.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
-- mbr-tenancy 1501: tenants and their members (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_tenants (
    id               uuid     PRIMARY KEY,
    name             text     NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    retention_months smallint CHECK (retention_months IS NULL OR retention_months >= 0)
);

CREATE TABLE IF NOT EXISTS mbr_members (
    tenant  uuid NOT NULL REFERENCES mbr_tenants (id) ON DELETE CASCADE,
    user_id text NOT NULL CHECK (char_length(user_id) BETWEEN 1 AND 400),
    role    text NOT NULL CHECK (role IN ('viewer', 'member', 'owner')),
    PRIMARY KEY (tenant, user_id)
);
