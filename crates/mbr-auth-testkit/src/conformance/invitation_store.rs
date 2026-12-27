//! `invitation_store_conformance!`: the contract of `specs/047-passkey-invitations`.

use std::time::{Duration, SystemTime};

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{Identity, Invitation, InvitationStore, Role, StoreError, TokenHash};
use mbr_testkit::{Clock as _, FakeClock};

use super::DebugDump;
use super::session_store::identity;

/// Every port an invitation-store adapter must implement.
pub trait InvitationAdapter: InvitationStore + UserDirectory + DebugDump {}
impl<T: InvitationStore + UserDirectory + DebugDump> InvitationAdapter for T {}

const HOUR: Duration = Duration::from_hours(1);

fn unwrap<T>(r: Result<T, StoreError>) -> T {
    r.unwrap_or_else(|e| panic!("store error: {e:?}"))
}

fn invitation(identity: &Identity, token: &str, now: SystemTime) -> Invitation {
    Invitation {
        token_hash: TokenHash::of_str(token),
        identity: identity.clone(),
        created_at: now,
        expires_at: now + HOUR,
    }
}

async fn redeem<S: InvitationAdapter>(store: &S, token: &str, now: SystemTime) -> Option<Identity> {
    unwrap(store.redeem(&TokenHash::of_str(token), now).await)
}

/// Redeeming adds the user, and works once.
pub async fn redeem_once<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let alice = identity("alice");
    unwrap(store.replace(&invitation(&alice, "a", now)).await);
    assert_eq!(unwrap(store.find(&alice.user_id()).await), None);
    assert_eq!(redeem(store, "unknown", now).await, None);
    assert_eq!(redeem(store, "a", now).await, Some(alice.clone()));
    assert_eq!(unwrap(store.find(&alice.user_id()).await), Some(alice));
    assert_eq!(redeem(store, "a", now).await, None);
}

/// Of eight simultaneous redemptions, one wins.
pub async fn redeem_race<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    unwrap(
        store
            .replace(&invitation(&identity("alice"), "a", now))
            .await,
    );
    let r = tokio::join!(
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
        redeem(store, "a", now),
    );
    let won = [r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7]
        .into_iter()
        .flatten()
        .count();
    assert_eq!(won, 1);
}

/// A second invitation for one user replaces the first and leaves other users' alone.
pub async fn replace_per_user<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let (alice, bob) = (identity("alice"), identity("bob"));
    for i in [
        invitation(&alice, "a1", now),
        invitation(&bob, "b", now),
        invitation(&alice, "a2", now),
    ] {
        unwrap(store.replace(&i).await);
    }
    assert_eq!(redeem(store, "a1", now).await, None);
    assert_eq!(redeem(store, "a2", now).await, Some(alice));
    assert_eq!(redeem(store, "b", now).await, Some(bob));
}

/// An invitation ends at `expires_at`, and the sweep deletes only ended ones.
pub async fn expiry_and_sweep<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let bob = identity("bob");
    unwrap(
        store
            .replace(&invitation(&identity("alice"), "a", now))
            .await,
    );
    unwrap(store.replace(&invitation(&bob, "b", now + HOUR)).await);
    let end = now + HOUR;
    assert_eq!(redeem(store, "a", end).await, None, "ends at expires_at");
    assert_eq!(unwrap(InvitationStore::sweep(store, end).await), 1);
    assert_eq!(unwrap(InvitationStore::sweep(store, end).await), 0);
    assert_eq!(redeem(store, "b", end).await, Some(bob));
}

/// A withdrawn invitation is gone.
pub async fn withdraw<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let alice = identity("alice");
    assert!(!unwrap(store.withdraw(&alice.user_id()).await));
    unwrap(store.replace(&invitation(&alice, "a", now)).await);
    assert!(unwrap(store.withdraw(&alice.user_id()).await));
    assert_eq!(redeem(store, "a", now).await, None);
}

/// Removing a user drops their invitation, whether or not they were a user yet.
pub async fn user_remove_cascades<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let alice = identity("alice");
    unwrap(store.replace(&invitation(&alice, "a1", now)).await);
    assert!(!unwrap(store.remove(&alice.user_id()).await), "not a user");
    assert_eq!(redeem(store, "a1", now).await, None);
    unwrap(store.upsert(&alice).await);
    unwrap(store.replace(&invitation(&alice, "a2", now)).await);
    assert!(unwrap(store.remove(&alice.user_id()).await));
    assert_eq!(redeem(store, "a2", now).await, None);
    assert_eq!(unwrap(store.find(&alice.user_id()).await), None);
}

/// A known user keeps the identity they have: an old invitation can't restore a lost role.
pub async fn known_user_is_unchanged<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let mut current = identity("alice");
    current.roles.clear();
    let mut invited = current.clone();
    invited.roles.insert(Role::Admin);
    unwrap(store.replace(&invitation(&invited, "a", now)).await);
    unwrap(store.upsert(&current).await);
    assert_eq!(redeem(store, "a", now).await, Some(current.clone()));
    assert_eq!(unwrap(store.find(&current.user_id()).await), Some(current));
}

/// Two users can't share a token.
pub async fn token_is_unique<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    unwrap(
        store
            .replace(&invitation(&identity("alice"), "a", now))
            .await,
    );
    assert!(matches!(
        store.replace(&invitation(&identity("bob"), "a", now)).await,
        Err(StoreError::Conflict)
    ));
}

/// The store holds the hash and never the token.
pub async fn no_plaintext_token<S: InvitationAdapter>(store: &S, clock: &FakeClock) {
    let token = "plain-invitation-token";
    unwrap(
        store
            .replace(&invitation(&identity("alice"), token, clock.now()))
            .await,
    );
    let dump = store.debug_dump().await;
    assert!(
        dump.contains("alice"),
        "the dump covers invitations: {dump}"
    );
    assert!(!dump.contains(token));
}

/// Generate the invitation-store conformance suite as `mod $name`.
#[macro_export]
macro_rules! invitation_store_conformance {
    ($name:ident, $factory:expr) => {
        mod $name {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__invitation_store_tests! {
                $factory;
                redeem_once, redeem_race, replace_per_user, expiry_and_sweep, withdraw,
                user_remove_cascades, known_user_is_unchanged, token_is_unique,
                no_plaintext_token
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __invitation_store_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
            async fn $test() {
                let clock = $crate::FakeClock::new(
                    ::std::time::UNIX_EPOCH + ::std::time::Duration::from_secs(1_700_000_000),
                );
                let store = $crate::__ready!(($factory).await);
                $crate::conformance::invitation_store::$test(&store, &clock).await;
            }
        )+
    };
}
