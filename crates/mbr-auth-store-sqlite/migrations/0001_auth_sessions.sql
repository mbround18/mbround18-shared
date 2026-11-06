-- mbr-auth-store-sqlite 0001: users, authorization epochs, sessions, challenges.
-- Timestamps are INTEGER unix milliseconds; JSON is TEXT (specs/006-auth/data-model.md §11.2).

CREATE TABLE auth_users (
    user_id    TEXT PRIMARY KEY,
    identity   TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE auth_user_epochs (
    user_id     TEXT PRIMARY KEY,
    authz_epoch INTEGER NOT NULL DEFAULT 0 CHECK (authz_epoch >= 0),
    updated_at  INTEGER NOT NULL
);

CREATE TABLE auth_sessions (
    token_hash      TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
    user_id         TEXT    NOT NULL,
    identity        TEXT    NOT NULL,
    provider        TEXT    NOT NULL,
    scope           TEXT    NOT NULL CHECK (scope IN ('full', 'credential_management')),
    created_at      INTEGER NOT NULL,
    last_seen       INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL,
    idle_expires_at INTEGER NOT NULL,
    authz_epoch     INTEGER NOT NULL CHECK (authz_epoch >= 0),
    refresh_token   TEXT
);

CREATE INDEX auth_sessions_user_created ON auth_sessions (user_id, created_at);
CREATE INDEX auth_sessions_expiry ON auth_sessions (MIN(expires_at, idle_expires_at));

CREATE TABLE auth_challenges (
    id         TEXT PRIMARY KEY,
    kind       TEXT    NOT NULL CHECK (kind IN ('oidc_login', 'passkey_register', 'passkey_login')),
    user_id    TEXT,
    payload    TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE INDEX auth_challenges_expiry ON auth_challenges (expires_at);
