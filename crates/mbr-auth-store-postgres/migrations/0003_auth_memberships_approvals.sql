-- mbr-auth-store-postgres 0003 (016): service-assigned memberships and approval challenge kinds.

ALTER TABLE auth_users ADD COLUMN assigned JSONB NOT NULL DEFAULT '{}'::jsonb;

ALTER TABLE auth_challenges DROP CONSTRAINT IF EXISTS auth_challenges_kind_check;
ALTER TABLE auth_challenges ADD CONSTRAINT auth_challenges_kind_check CHECK (kind IN (
    'oidc_login', 'passkey_register', 'passkey_login', 'passkey_approval', 'approval_window'
));
