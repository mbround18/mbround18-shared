-- mbr-auth-store-postgres 0001: users, authorization epochs, sessions, challenges.
-- specs/006-auth/data-model.md §11.

CREATE TABLE auth_users (
    user_id    TEXT PRIMARY KEY,
    identity   JSONB       NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE auth_user_epochs (
    user_id     TEXT PRIMARY KEY,
    authz_epoch BIGINT      NOT NULL DEFAULT 0 CHECK (authz_epoch >= 0),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE auth_sessions (
    token_hash      TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
    user_id         TEXT        NOT NULL,
    identity        JSONB       NOT NULL,
    provider        TEXT        NOT NULL,
    scope           TEXT        NOT NULL CHECK (scope IN ('full', 'credential_management')),
    created_at      TIMESTAMPTZ NOT NULL,
    last_seen       TIMESTAMPTZ NOT NULL,
    expires_at      TIMESTAMPTZ NOT NULL,
    idle_expires_at TIMESTAMPTZ NOT NULL,
    authz_epoch     BIGINT      NOT NULL CHECK (authz_epoch >= 0),
    refresh_token   TEXT
);

CREATE INDEX auth_sessions_user_created ON auth_sessions (user_id, created_at);
CREATE INDEX auth_sessions_expiry ON auth_sessions (LEAST(expires_at, idle_expires_at));

CREATE TABLE auth_challenges (
    id         TEXT PRIMARY KEY,
    kind       TEXT        NOT NULL CHECK (kind IN ('oidc_login', 'passkey_register', 'passkey_login')),
    user_id    TEXT,
    payload    JSONB       NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX auth_challenges_expiry ON auth_challenges (expires_at);
