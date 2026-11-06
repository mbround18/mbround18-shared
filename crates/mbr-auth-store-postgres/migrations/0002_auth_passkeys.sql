-- mbr-auth-store-postgres 0002: passkeys and recovery codes.
-- No foreign key to auth_users: credentials may be registered before the directory row exists;
-- UserDirectory::remove cascades in one transaction instead.

CREATE TABLE auth_passkeys (
    credential_id     BYTEA PRIMARY KEY,
    user_id           TEXT        NOT NULL,
    nickname          TEXT        NOT NULL,
    public_key        JSONB       NOT NULL,
    sign_count        BIGINT      NOT NULL CHECK (sign_count >= 0),
    counter_supported BOOLEAN     NOT NULL,
    transports        TEXT[]      NOT NULL DEFAULT '{}',
    backup_eligible   BOOLEAN     NOT NULL,
    backup_state      BOOLEAN     NOT NULL,
    aaguid            UUID,
    created_at        TIMESTAMPTZ NOT NULL,
    last_used_at      TIMESTAMPTZ,
    cloned_at         TIMESTAMPTZ
);

CREATE INDEX auth_passkeys_user ON auth_passkeys (user_id, created_at);

CREATE TABLE auth_recovery_codes (
    code_hash  TEXT PRIMARY KEY CHECK (length(code_hash) = 64),
    user_id    TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);

CREATE INDEX auth_recovery_codes_user ON auth_recovery_codes (user_id);
