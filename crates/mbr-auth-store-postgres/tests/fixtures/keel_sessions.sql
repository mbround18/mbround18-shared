-- fathom keel `users`/`sessions` as of migrations 0001_identity + 0002_session_recovering,
-- reduced to the columns the compat migration reads. Session ids are lowercase hex
-- sha256(cookie) for the cookies named in tests/keel_compat.rs.
CREATE TABLE users (
    id            uuid PRIMARY KEY,
    issuer        text NOT NULL,
    subject       text NOT NULL,
    display_name  text NOT NULL,
    email         text,
    instance_role text NOT NULL CHECK (instance_role IN ('owner', 'admin', 'user')),
    authz_epoch   bigint NOT NULL DEFAULT 1,
    disabled_at   timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    role_source   text,
    idp_role      text,
    UNIQUE (issuer, subject)
);

CREATE TABLE sessions (
    id           text PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    authz_epoch  bigint NOT NULL,
    verified_at  timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    recovering   boolean NOT NULL DEFAULT false
);

INSERT INTO users (id, issuer, subject, display_name, email, instance_role, authz_epoch, disabled_at, created_at) VALUES
  ('00000000-0000-0000-0000-000000000001', 'https://kc.example/realms/fathom', 'owner-sub',    'Olive Owner', 'olive@example.com', 'owner', 2, NULL, now() - interval '30 days'),
  ('00000000-0000-0000-0000-000000000002', 'https://kc.example/realms/fathom', 'admin-sub',    'Adam Admin',  NULL,                'admin', 1, NULL, now() - interval '20 days'),
  ('00000000-0000-0000-0000-000000000003', 'https://kc.example/realms/fathom', 'user-sub',     'Uma User',    'uma@example.com',   'user',  1, NULL, now() - interval '10 days'),
  ('00000000-0000-0000-0000-000000000004', 'https://kc.example/realms/fathom', 'disabled-sub', 'Dan Disabled', NULL,               'user',  1, now() - interval '1 day', now() - interval '5 days'),
  ('00000000-0000-0000-0000-000000000005', 'https://kc.example/realms/fathom', 'idle-sub',     'Ida Idle',    NULL,                'user',  1, NULL, now() - interval '2 days');

INSERT INTO sessions (id, user_id, authz_epoch, verified_at, created_at, last_seen_at, expires_at) VALUES
  -- keel-owner-current: epoch matches the user
  ('7993c8f2b93e6ddb7bb738f4169696961feb0aebb1bf70f9c0c2cbac1ddfd581', '00000000-0000-0000-0000-000000000001', 2, now(), now() - interval '2 hours', now() - interval '5 minutes', now() + interval '7 days'),
  -- keel-owner-stale: issued before the user's epoch bump
  ('3428ef3af590a47e8a4b1d72fd3d31aa844ee43f20f0d9c7a161c58ada8f541c', '00000000-0000-0000-0000-000000000001', 1, now(), now() - interval '3 days', now() - interval '3 days', now() + interval '4 days'),
  -- keel-admin
  ('7c3b7fd919bab5f384bfbf934d102d8a7ef7018c76d6745bf6a32abbe99f478a', '00000000-0000-0000-0000-000000000002', 1, now(), now() - interval '1 hour', now() - interval '1 minute', now() + interval '7 days'),
  -- keel-user
  ('c685bd68802873d73d08d83e1f9853594e45c78f5efaa69018f95e4912ec502c', '00000000-0000-0000-0000-000000000003', 1, NULL, now() - interval '1 hour', now() - interval '1 minute', now() + interval '7 days'),
  -- keel-disabled: user is disabled, must not be copied
  ('25a0485c6bfaed6265eb378703800f036afa15ebefba6ea450d7d93789cae2b8', '00000000-0000-0000-0000-000000000004', 1, now(), now() - interval '1 hour', now() - interval '1 minute', now() + interval '7 days'),
  -- keel-expired: already past expires_at, must not be copied
  ('4639d5a605ea403fed215b114c06fa197221ea865ef22a359c509d416889a44a', '00000000-0000-0000-0000-000000000003', 1, now(), now() - interval '10 days', now() - interval '9 days', now() - interval '1 hour');
