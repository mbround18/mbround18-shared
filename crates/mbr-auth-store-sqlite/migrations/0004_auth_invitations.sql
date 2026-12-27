-- mbr-auth-store-sqlite 0004 (047): invitations. The primary key is what keeps a user to one.
-- No foreign key to auth_users: an invited person isn't a user until they redeem.

CREATE TABLE auth_invitations (
    user_id    TEXT PRIMARY KEY,
    token_hash TEXT    NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    identity   TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE INDEX auth_invitations_expiry ON auth_invitations (expires_at);
