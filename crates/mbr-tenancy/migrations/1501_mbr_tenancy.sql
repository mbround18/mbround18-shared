-- mbr-tenancy 1501: tenants and their members (spec 015). Idempotent.
CREATE TABLE IF NOT EXISTS mbr_tenant (
    id               uuid     PRIMARY KEY,
    name             text     NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    retention_months smallint CHECK (retention_months IS NULL OR retention_months >= 0)
);

CREATE TABLE IF NOT EXISTS mbr_tenant_member (
    tenant  uuid NOT NULL REFERENCES mbr_tenant (id) ON DELETE CASCADE,
    user_id text NOT NULL CHECK (char_length(user_id) BETWEEN 1 AND 400),
    role    text NOT NULL CHECK (role IN ('viewer', 'member', 'owner')),
    PRIMARY KEY (tenant, user_id)
);
