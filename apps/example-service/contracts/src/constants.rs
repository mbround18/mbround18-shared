//! Values the frontend reads from `@mbround18/contracts` (`generated-ts/constants.ts`).

/// The largest page a list query returns.
pub const MAX_PAGE_SIZE: u32 = 100;

/// The session cookie `mbr-auth-axum` sets for the example service over HTTPS.
///
/// It is `__Host-` plus the default base name `session`; loopback HTTP drops the prefix. It is
/// `HttpOnly`: scripts cannot read it, tests and tooling can look for it.
pub const SESSION_COOKIE_NAME: &str = "__Host-session";
