//! What can go wrong.

/// Why a sign-in or a token request failed.
///
/// No message contains a token, a code or anything else secret, so all of them can be shown and
/// logged.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NativeAuthError {
    /// The host's address is neither `https` nor `http` on this computer.
    #[error("the host must be https, or http on this computer")]
    InsecureOrigin,
    /// Nobody has signed in to this host and resource from this folder.
    #[error("not signed in yet")]
    NeverSignedIn,
    /// The sign-in was revoked, has run out, or its file can't be read. Sign in again.
    #[error("no longer signed in")]
    NoLongerSignedIn,
    /// The host couldn't be reached, is busy or is in trouble. The sign-in is kept: try later.
    #[error("the host is unreachable: {0}")]
    Unreachable(String),
    /// The host said no, or gave an answer that makes no sense. The sign-in is kept.
    #[error("the host refused: {0}")]
    Refused(String),
    /// The host's metadata names an issuer or an endpoint on another origin.
    #[error("the host's metadata points to another origin")]
    ForeignEndpoint,
    /// The host doesn't let programs register themselves.
    #[error("the host doesn't let programs register themselves")]
    RegistrationClosed,
    /// The browser came back with an answer from another issuer, or without one.
    #[error("the answer to the sign-in came from another issuer")]
    WrongIssuer,
    /// The person declined.
    #[error("the sign-in was declined")]
    Declined,
    /// Nobody finished the sign-in within 10 minutes.
    #[error("the sign-in took too long")]
    TimedOut,
    /// The folder or the loopback port couldn't be used.
    #[error("couldn't use the token folder or a local port: {0}")]
    Io(#[from] std::io::Error),
}

/// The crate's result.
pub type Result<T, E = NativeAuthError> = std::result::Result<T, E>;
