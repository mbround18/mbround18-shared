//! T077: fathom keel's `users`/`sessions` copied onto the shared tables keep resolving.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_auth_core::Session;
use mbr_auth_core::{Role, TokenHash, UserId};
use mbr_auth_core::{SessionStore, UserDirectory};
use mbr_auth_store_postgres::{PgAuthStore, testing};
use secrecy::SecretString;

const FIXTURE: &str = include_str!("fixtures/keel_sessions.sql");
const ISSUER: &str = "https://kc.example/realms/fathom";

fn hash(cookie: &str) -> TokenHash {
    TokenHash::of(&SecretString::from(cookie.to_owned()))
}

async fn count(pool: &sqlx::PgPool, table: &str) -> i64 {
    // Test-only; `table` is one of two literals below.
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn session(store: &PgAuthStore, cookie: &str) -> Option<Session> {
    SessionStore::find(store, &hash(cookie)).await.unwrap()
}

#[tokio::test]
async fn keel_rows_resolve_after_the_compat_migration() {
    let store = testing::fresh_store().await.expect("postgres");
    sqlx::raw_sql(FIXTURE).execute(store.pool()).await.unwrap();

    store.migrate_from_fathom_keel().await.unwrap();
    let users = count(store.pool(), "auth_users").await;
    let sessions = count(store.pool(), "auth_sessions").await;
    assert_eq!(users, 5, "every keel user, disabled included");
    assert_eq!(sessions, 4, "disabled and expired sessions are left behind");
    // Idempotent: a second run copies nothing and fails nothing.
    store.migrate_from_fathom_keel().await.unwrap();
    assert_eq!(count(store.pool(), "auth_users").await, users);
    assert_eq!(count(store.pool(), "auth_sessions").await, sessions);

    // The owner's cookie hash is the same string keel stored (sha256 hex), so the pinned
    // CSRF derivation on top of it is stable too.
    let owner_hash = hash("keel-owner-current");
    assert_eq!(
        owner_hash.as_str(),
        "7993c8f2b93e6ddb7bb738f4169696961feb0aebb1bf70f9c0c2cbac1ddfd581"
    );
    assert_eq!(
        owner_hash.csrf_token(),
        "04470205dad8222b77b726d4327fe2feed741300e66386c0575213030c83f968"
    );
    let owner = SessionStore::find(&store, &owner_hash)
        .await
        .unwrap()
        .expect("owner session");
    let owner_id: UserId = format!("{ISSUER}#owner-sub").parse().unwrap();
    assert_eq!(owner.user_id, owner_id);
    assert_eq!(owner.identity.subject, "owner-sub");
    assert_eq!(owner.identity.issuer, ISSUER);
    assert_eq!(owner.identity.email.as_deref(), Some("olive@example.com"));
    assert_eq!(owner.identity.display_name.as_deref(), Some("Olive Owner"));
    assert_eq!(owner.identity.primary_role(), Some(Role::Owner));
    assert!(owner.identity.has_role(Role::User));
    assert_eq!(owner.provider, "oidc");
    assert_eq!(owner.authz_epoch, 2);
    assert!(owner.refresh_token.is_none());
    assert!(owner.idle_expires_at > owner.last_seen, "fresh idle window");
    assert_eq!(store.authz_epoch(&owner_id).await.unwrap(), 2);

    // Epoch honoured: the stale session is copied with its old epoch, so the manager ends it.
    let stale = session(&store, "keel-owner-stale")
        .await
        .expect("stale session copied");
    assert_eq!(stale.authz_epoch, 1);
    assert!(stale.authz_epoch < store.authz_epoch(&owner_id).await.unwrap());

    let admin = session(&store, "keel-admin").await.unwrap();
    assert_eq!(admin.identity.primary_role(), Some(Role::Admin));
    assert!(admin.identity.email.is_none());
    let user = session(&store, "keel-user").await.unwrap();
    assert!(admin.identity.has_role(Role::Admin));
    assert_eq!(user.identity.primary_role(), Some(Role::User));
    assert!(!user.identity.has_role(Role::Admin));

    assert!(session(&store, "keel-disabled").await.is_none());
    assert!(session(&store, "keel-expired").await.is_none());

    // The directory knows every user, including the disabled one (passkeys still attach).
    let disabled: UserId = format!("{ISSUER}#disabled-sub").parse().unwrap();
    assert!(
        UserDirectory::find(&store, &disabled)
            .await
            .unwrap()
            .is_some()
    );
    let idle: UserId = format!("{ISSUER}#idle-sub").parse().unwrap();
    let ida = UserDirectory::find(&store, &idle).await.unwrap().unwrap();
    assert_eq!(ida.display_name.as_deref(), Some("Ida Idle"));
    assert_eq!(store.sessions_for_user(&idle).await.unwrap().len(), 0);
}
