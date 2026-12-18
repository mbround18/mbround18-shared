# Storing credentials users bring themselves

Some features need a credential that belongs to one user: an API key, a session cookie or an OAuth token. The server reads it back later to call a third party on that user's behalf. This guide covers three things:

- sealing such credentials with `mbr-seal`, so a stored value is useless outside its owner's row;
- rotating the key that protects them;
- keeping each user's rows to themselves in Postgres with row-level security and `mbr-store-postgres`.

## 1. The key-encryption key

Every credential is sealed under its own random data key, and that data key is wrapped by the **master key**, a 32-byte key-encryption key. The master key is loaded once at start-up by `KeyRing::from_env()`:

| Source | Variable |
|---|---|
| A SOPS-encrypted env file, decrypted into the environment at deploy time | `MASTER_KEY=<64 hex characters>` |
| A mounted secret file, such as a Kubernetes `Secret` (mode 0400 or 0600) | `MASTER_KEY_FILE=/run/secrets/master-key` |
| Base64, where hex is awkward | `MASTER_KEY_BASE64=…` |

Generate a key with `openssl rand -hex 32`, then add it to the SOPS file:

```sh
sops set deploy/prod.env.sops '["MASTER_KEY"]' "\"$(openssl rand -hex 32)\""
```

The key never goes into Postgres, and the database never sees a plaintext credential. Encryption and decryption happen in the application.

## 2. Sealing a credential to its owner

```rust
use mbr_seal::{KeyRing, RecordBinding, SecretString, Sealer, masked_hint};

let sealer = Sealer::builder(KeyRing::from_env()?).build(); // once at start-up

let binding = RecordBinding {
    table: "user_credentials",
    id: "dndbeyond",          // the credential's kind, or its row id
    tenant: Some(&user_id),   // the owner
    schema_version: 1,
};
let blob = sealer.seal_secret(&binding, &SecretString::from(cookie_from_form))?;
// store `blob` (bytea) and `masked_hint(..)` (text, for the Connections page)

let cookie: SecretString = sealer.open_secret(&binding, &blob)?; // in the job that needs it
```

The binding is authenticated with the data. If a blob is opened with a different owner, kind, table or key, it fails with `SealError::Tampered`. A value copied onto another user's row is therefore useless.

`SecretString`:

- has a redacted `Debug`, and no `Display` or `Serialize`;
- zeroises its memory when dropped.

Call `expose_secret()` only at the point where the third-party request is built.

`masked_hint` returns `••••` plus at most the last 4 characters, and never more than a quarter of the credential. It is safe to store and show.

## 3. Rotating the key

1. Generate a new key. Deploy it as `MASTER_KEY` with `MASTER_KEY_VERSION` increased by one, and keep the old key as `MASTER_KEY_V<old>`.
2. Old values keep opening. New values are sealed under the new version.
3. Run a sweep. For each row where `Sealer::key_version(&blob)? != sealer.ring().primary_version()`, store `sealer.rewrap(&binding, &blob)?`. Only the wrapped data key changes; the credential is never decrypted to disk or re-encrypted.
4. When no row carries the old version, remove `MASTER_KEY_V<old>`.

A blob in an unknown format, or one naming a key version the ring does not hold, is refused (`Malformed` or `UnknownKeyVersion`). It is never guessed at.

## 4. Row-level security

Owner binding stops a copied value from opening. Row-level security stops a request for one user from reading another user's rows at all. Put the table and its policy in your app's migrations, which run as the owner:

```sql
CREATE TABLE user_credentials (
    user_id    text  NOT NULL,
    kind       text  NOT NULL,
    blob       bytea NOT NULL,
    hint       text  NOT NULL,
    PRIMARY KEY (user_id, kind)
);
ALTER TABLE user_credentials ENABLE ROW LEVEL SECURITY;
ALTER TABLE user_credentials FORCE ROW LEVEL SECURITY;
CREATE POLICY own_rows ON user_credentials
    USING      (user_id = current_setting('app.current_user_id', true))
    WITH CHECK (user_id = current_setting('app.current_user_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON user_credentials TO app;
```

The app role (`DATABASE_APP_ROLE`, `app` in the templates) must:

- not own the table: owners skip policies unless they are forced, and `FORCE` covers that case too;
- not have `BYPASSRLS` or `SUPERUSER`. Check with `SELECT rolbypassrls, rolsuper FROM pg_roles WHERE rolname = 'app'`.

Then run each user's work in a transaction begun for them:

```rust
let mut tx = store.begin_as(&user_id).await?;   // sets app.current_user_id until commit/rollback
let row = sqlx::query_as::<_, (Vec<u8>,)>("SELECT blob FROM user_credentials WHERE kind = $1")
    .bind("dndbeyond")
    .fetch_optional(&mut *tx)
    .await
    .classify()?;
tx.commit().await.classify()?;
```

The setting is local to the transaction, so a pooled connection never carries one user's id into the next request. A transaction that sets no user sees no rows: `current_setting(…, true)` is `NULL`, and `NULL = user_id` is never true.

A background job that works for several users begins one transaction per user. An administrative task that really needs every row should run as a separate role with `BYPASSRLS`, never as the serving role.
