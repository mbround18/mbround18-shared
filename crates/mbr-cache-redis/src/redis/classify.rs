//! `RedisError` → `CacheError` (`contracts/error-classification.md`).

use redis::{ErrorKind, RedisError, ServerErrorKind};

use crate::CacheError;

/// Map a driver error onto the port's variants.
///
/// Transport failures (I/O, timeouts, dropped or refused connections, cluster redirections,
/// `TRYAGAIN`, `LOADING`, `MASTERDOWN`) become `Unavailable`; authentication and client
/// configuration problems become `Config` with a fixed message; anything else is `Other`.
/// No variant carries the URL or a key.
#[must_use]
pub fn classify(e: RedisError) -> CacheError {
    if e.is_io_error()
        || e.is_timeout()
        || e.is_connection_dropped()
        || e.is_connection_refusal()
        || e.is_cluster_error()
    {
        return CacheError::unavailable(format!("redis: {}", kind_name(&e)));
    }
    match e.kind() {
        ErrorKind::Server(
            ServerErrorKind::TryAgain | ServerErrorKind::BusyLoading | ServerErrorKind::MasterDown,
        ) => CacheError::unavailable(format!("redis: {}", kind_name(&e))),
        ErrorKind::AuthenticationFailed => CacheError::Config("redis authentication failed".into()),
        ErrorKind::InvalidClientConfig => {
            CacheError::Config("invalid redis client configuration".into())
        }
        _ => CacheError::other(e),
    }
}

/// Short, value-free name of the error kind (`Io`, `Server(TryAgain)`, …).
fn kind_name(e: &RedisError) -> String {
    if e.is_timeout() {
        return "timeout".into();
    }
    format!("{:?}", e.kind())
}
