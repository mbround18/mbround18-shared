//! `__require_feature_<kind>!()`: what `#[auth_providers]` expands to for each declared kind,
//! so a kind whose adapter feature is off fails to compile with a clear message.

macro_rules! gate {
    ($name:ident, $feature:literal, $msg:literal) => {
        #[cfg(feature = $feature)]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! $name {
            () => {};
        }
        #[cfg(not(feature = $feature))]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! $name {
            () => {
                ::core::compile_error!($msg);
            };
        }
    };
}

gate!(
    __require_feature_oidc,
    "oidc",
    "provider `oidc` needs the `oidc` feature of mbr-auth-providers"
);
gate!(
    __require_feature_google,
    "oidc",
    "provider `google` needs the `oidc` feature of mbr-auth-providers"
);
gate!(
    __require_feature_github,
    "github",
    "provider `github` needs the `github` feature of mbr-auth-providers"
);
gate!(
    __require_feature_discord,
    "discord",
    "provider `discord` needs the `discord` feature of mbr-auth-providers"
);
gate!(
    __require_feature_passkeys,
    "passkeys",
    "passkeys declared but the `passkeys` feature of mbr-auth-providers is off"
);
