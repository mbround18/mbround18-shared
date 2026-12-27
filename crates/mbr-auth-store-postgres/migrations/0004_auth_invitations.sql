-- mbr-auth-store-postgres 0004 (047): invitations. The primary key is what keeps a user to one.
-- No foreign key to auth_users: an invited person isn't a user until they redeem.

CREATE TABLE auth_invitations (
    user_id    TEXT PRIMARY KEY,
    token_hash TEXT        NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    identity   JSONB       NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX auth_invitations_expiry ON auth_invitations (expires_at);
