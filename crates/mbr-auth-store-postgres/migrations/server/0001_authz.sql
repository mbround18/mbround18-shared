-- mbr-auth-server (spec 033): clients, pending requests, grants, codes and tokens.
-- Every secret is stored only as its SHA-256 hash. Tracked in `_sqlx_migrations_authz`.

CREATE TABLE authz_clients (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    redirect_uris TEXT[] NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('dynamic', 'metadata_document')),
    created_at    TIMESTAMPTZ NOT NULL
);

CREATE TABLE authz_requests (
    id         TEXT PRIMARY KEY,
    client_id  TEXT NOT NULL,
    data       JSONB NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX authz_requests_expires ON authz_requests (expires_at);
CREATE INDEX authz_requests_client ON authz_requests (client_id);

CREATE TABLE authz_grants (
    id           TEXT PRIMARY KEY,
    subject      TEXT NOT NULL,
    client_id    TEXT NOT NULL,
    scopes       TEXT[] NOT NULL,
    resource     TEXT NOT NULL,
    extra        JSONB NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL,
    last_used_at TIMESTAMPTZ NOT NULL,
    ended_at     TIMESTAMPTZ,
    end_reason   TEXT
);
CREATE INDEX authz_grants_active ON authz_grants (subject, client_id, resource) WHERE ended_at IS NULL;
CREATE INDEX authz_grants_client ON authz_grants (client_id);
CREATE INDEX authz_grants_ended ON authz_grants (ended_at) WHERE ended_at IS NOT NULL;

CREATE TABLE authz_codes (
    hash        TEXT PRIMARY KEY,
    grant_id    TEXT NOT NULL,
    data        JSONB NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ
);
CREATE INDEX authz_codes_grant ON authz_codes (grant_id);
CREATE INDEX authz_codes_expires ON authz_codes (expires_at);

CREATE TABLE authz_tokens (
    hash       TEXT PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('access', 'refresh')),
    grant_id   TEXT NOT NULL,
    scopes     TEXT[] NOT NULL,
    expires_at TIMESTAMPTZ,
    rotated_at TIMESTAMPTZ
);
CREATE INDEX authz_tokens_grant ON authz_tokens (grant_id);
CREATE INDEX authz_tokens_expires ON authz_tokens (expires_at) WHERE kind = 'access';
