//! Process-wide rustls crypto provider: `aws-lc-rs`, installed once.

/// Install `aws-lc-rs` as the rustls default crypto provider; a no-op if one is already installed
/// or the `tls` feature is off.
///
/// `serve` and `spawn` call this, so a service that terminates TLS elsewhere (a client, a
/// database driver) never races two providers.
#[cfg_attr(not(feature = "tls"), allow(clippy::missing_const_for_fn))]
pub fn install_crypto_provider() {
    #[cfg(feature = "tls")]
    {
        // `install_default` fails only when a provider is already installed, which is fine.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    }
}
