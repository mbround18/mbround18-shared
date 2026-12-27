//! Authentication core: the ports every adapter implements and the pure logic they share.
//!
//! Nothing here speaks HTTP or SQL. Sessions, identities, CSRF decisions, PKCE, token hashing,
//! passkey and recovery-code ports live here; `mbr-auth-axum` and the `mbr-auth-store-*` crates
//! adapt them to a transport and a database. See `specs/006-auth/data-model.md` §1.
//!
//! ```
//! use mbr_auth_core::token::{TokenHash, random_token};
//! use mbr_testkit::FakeRandom;
//!
//! let rng = FakeRandom::from_seed(7);
//! let token = random_token(&rng);
//! let hash = TokenHash::of(&token);
//! assert_eq!(hash.as_str().len(), 64);
//! assert_eq!(hash.csrf_token().len(), 64);
//! ```

#![forbid(unsafe_code)]

pub mod challenge;
pub mod claims;
pub mod csrf;
mod ct;
mod error;
pub mod identity;
pub mod invitation;
pub mod memberships;
pub mod passkeys;
pub mod pkce;
pub mod provider;
pub mod recovery;
pub mod requirement;
mod secret_serde;
pub mod session;
pub mod token;

pub use challenge::{
    Challenge, ChallengeKind, ChallengeStore, DynChallengeStore, SharedChallengeStore,
};
pub use claims::{Claims, ClaimsConfig, MembershipMapping, RoleMapping};
pub use csrf::{CsrfConfig, CsrfError, RequestParts};
pub use ct::ct_eq;
pub use error::{AuthError, Result, StoreError};
pub use identity::{Identity, Role, UserId, VerifiedIdentity};
pub use invitation::{
    DynInvitationStore, Invitation, InvitationStore, Invitations, IssuedInvitation,
    SharedInvitationStore,
};
pub use memberships::{
    DEFAULT_MEMBERSHIP_CAP, GroupPath, InvalidGroupPath, Memberships, RoleScope, ScopedRole,
};
pub use passkeys::{CredentialId, PasskeyCredential, PasskeyStore};
pub use provider::{
    DynIdentityProvider, IdentityProvider, PendingLogin, RefreshError, SharedProvider,
};
pub use recovery::{RecoveryCode, RecoveryCodeStore, RecoveryCodes};
pub use requirement::{Denial, DenialKind, Requirement};
pub use session::{
    DynSessionStore, DynUserDirectory, EndReason, Session, SessionEvent, SessionManager,
    SessionPolicy, SessionScope, SessionStore, SharedSessionStore, SharedUserDirectory,
    UserDirectory,
};
pub use token::TokenHash;

#[cfg(feature = "mem")]
pub use session::mem::MemoryAuthStore;
