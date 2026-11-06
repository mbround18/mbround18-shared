-- mbr-auth-store-sqlite 0002: passkeys and recovery codes.
-- No foreign key to auth_users: credentials may be registered before the directory row exists;
-- UserDirectory::remove cascades in one transaction instead.

CREATE TABLE auth_passkeys (
    credential_id     BLOB PRIMARY KEY,
    user_id           TEXT    NOT NULL,
    nickname          TEXT    NOT NULL,
    public_key        TEXT    NOT NULL,
    sign_count        INTEGER NOT NULL CHECK (sign_count >= 0),
    counter_supported INTEGER NOT NULL CHECK (counter_supported IN (0, 1)),
    transports        TEXT    NOT NULL,
    backup_eligible   INTEGER NOT NULL CHECK (backup_eligible IN (0, 1)),
    backup_state      INTEGER NOT NULL CHECK (backup_state IN (0, 1)),
    aaguid            TEXT,
    created_at        INTEGER NOT NULL,
    last_used_at      INTEGER,
    cloned_at         INTEGER
);

CREATE INDEX auth_passkeys_user ON auth_passkeys (user_id, created_at);

CREATE TABLE auth_recovery_codes (
    code_hash  TEXT PRIMARY KEY CHECK (length(code_hash) = 64),
    user_id    TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    used_at    INTEGER
);

CREATE INDEX auth_recovery_codes_user ON auth_recovery_codes (user_id);
