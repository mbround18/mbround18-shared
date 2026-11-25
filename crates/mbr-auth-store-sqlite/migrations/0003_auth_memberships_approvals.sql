-- mbr-auth-store-sqlite 0003 (016): service-assigned memberships and approval challenge kinds.
-- SQLite cannot alter a CHECK constraint, so auth_challenges is rebuilt. Challenges are
-- short-lived; rows in flight are copied across.

ALTER TABLE auth_users ADD COLUMN assigned TEXT NOT NULL DEFAULT '{}';

CREATE TABLE auth_challenges_new (
    id         TEXT PRIMARY KEY,
    kind       TEXT    NOT NULL CHECK (kind IN (
        'oidc_login', 'passkey_register', 'passkey_login', 'passkey_approval', 'approval_window'
    )),
    user_id    TEXT,
    payload    TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

INSERT INTO auth_challenges_new (id, kind, user_id, payload, created_at, expires_at)
    SELECT id, kind, user_id, payload, created_at, expires_at FROM auth_challenges;

DROP TABLE auth_challenges;
ALTER TABLE auth_challenges_new RENAME TO auth_challenges;
CREATE INDEX auth_challenges_expiry ON auth_challenges (expires_at);
