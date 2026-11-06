-- fathom keel -> mbr-auth-store-postgres (specs/006-auth, US7).
--
-- Copies keel's `users` and `sessions` rows onto the shared `auth_users`, `auth_user_epochs`
-- and `auth_sessions` tables so cookies issued before the migration keep resolving. Run it
-- after the embedded migrations have created the auth_* tables (`PgAuthStore::connect`), as a
-- role that can read keel's tables; `PgAuthStore::migrate_from_fathom_keel` does exactly this.
--
-- Idempotent: every insert is ON CONFLICT DO NOTHING, so re-running it (or running it on every
-- start during the transition) is safe. keel's own tables are left in place: `passkeys`,
-- `api_tokens` and the audit log still reference `users`. Drop `sessions` once the old binary
-- is gone.
--
-- Shape mapping
--   users.issuer || '#' || users.subject        -> user_id (mbr_auth_core::UserId)
--   users.instance_role 'owner'|'admin'|'user'  -> identity.roles ["owner","user"] | ["admin","user"] | ["user"]
--                                                  (ClaimsConfig::keycloak(): every member is also a user)
--   sessions.id (lowercase hex sha256(cookie))  -> auth_sessions.token_hash (same hash, same cookie)
--   sessions.last_seen_at                       -> last_seen; idle_expires_at = now() + 30 min
--                                                  (keel had no idle timeout: every migrated session
--                                                  gets one idle window from the moment of migration)
--   sessions.authz_epoch / users.authz_epoch    -> copied as-is; stale sessions stay stale
--   disabled users (disabled_at not null)       -> sessions not copied; the user row is copied
--                                                  so passkeys and recovery codes still resolve
--   provider 'oidc', scope 'full', refresh_token NULL

INSERT INTO auth_users (user_id, identity, created_at, updated_at)
SELECT u.issuer || '#' || u.subject,
       jsonb_build_object(
           'subject', u.subject,
           'issuer', u.issuer,
           'email', u.email,
           'display_name', u.display_name,
           'roles', CASE u.instance_role
                        WHEN 'owner' THEN '["owner", "user"]'::jsonb
                        WHEN 'admin' THEN '["admin", "user"]'::jsonb
                        ELSE '["user"]'::jsonb
                    END,
           'claims', '{}'::jsonb),
       u.created_at,
       now()
FROM users u
ON CONFLICT (user_id) DO NOTHING;

INSERT INTO auth_user_epochs (user_id, authz_epoch, updated_at)
SELECT u.issuer || '#' || u.subject, GREATEST(u.authz_epoch, 0), now()
FROM users u
ON CONFLICT (user_id) DO NOTHING;

INSERT INTO auth_sessions (token_hash, user_id, identity, provider, scope, created_at, last_seen,
                           expires_at, idle_expires_at, authz_epoch, refresh_token)
SELECT s.id,
       u.issuer || '#' || u.subject,
       jsonb_build_object(
           'subject', u.subject,
           'issuer', u.issuer,
           'email', u.email,
           'display_name', u.display_name,
           'roles', CASE u.instance_role
                        WHEN 'owner' THEN '["owner", "user"]'::jsonb
                        WHEN 'admin' THEN '["admin", "user"]'::jsonb
                        ELSE '["user"]'::jsonb
                    END,
           'claims', '{}'::jsonb),
       'oidc',
       'full',
       s.created_at,
       s.last_seen_at,
       s.expires_at,
       now() + interval '30 minutes',
       GREATEST(s.authz_epoch, 0),
       NULL
FROM sessions s
JOIN users u ON u.id = s.user_id
WHERE u.disabled_at IS NULL
  AND s.expires_at > now()
  AND length(s.id) = 64
ON CONFLICT (token_hash) DO NOTHING;
