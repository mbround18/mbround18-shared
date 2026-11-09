-- Encounter capture (people): a copy of `crates/mbr-people/migrations/1502_mbr_people.sql`.
-- Adopters with their own migration chain copy the file rather than running the crate's
-- `MIGRATOR`, because every sqlx migrator shares `_sqlx_migrations` and version numbers.
-- mbr-people 1502: people, their strong keys and dismissed merge suggestions (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_people (
    id         uuid        PRIMARY KEY,
    tenant     uuid        NOT NULL,
    fields     jsonb       NOT NULL DEFAULT '{}'::jsonb,
    code_ids   jsonb       NOT NULL DEFAULT '[]'::jsonb,
    aliases    uuid[]      NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL
);
CREATE INDEX IF NOT EXISTS mbr_people_tenant_created ON mbr_people (tenant, created_at);
CREATE INDEX IF NOT EXISTS mbr_people_aliases ON mbr_people USING gin (aliases);

-- One owner per code id per tenant (FR-108): the primary key is the uniqueness rule.
CREATE TABLE IF NOT EXISTS mbr_person_codes (
    tenant  uuid NOT NULL,
    issuer  text NOT NULL,
    code_id text NOT NULL,
    person  uuid NOT NULL REFERENCES mbr_people (id) ON DELETE CASCADE,
    PRIMARY KEY (tenant, issuer, code_id)
);

CREATE TABLE IF NOT EXISTS mbr_person_dismissed (
    tenant uuid NOT NULL,
    a      uuid NOT NULL,
    b      uuid NOT NULL,
    PRIMARY KEY (tenant, a, b)
);
