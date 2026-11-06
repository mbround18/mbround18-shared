//! Transaction-scoped advisory locks: serialise work on one logical key without a row to lock.

use sha2::{Digest as _, Sha256};
use sqlx::PgConnection;
use tracing::{Instrument as _, info_span};

use crate::{Result, ResultExt as _};

/// Take `pg_advisory_xact_lock(key)` on `conn`, blocking until it is free.
///
/// The lock is released when the enclosing transaction commits or rolls back; outside a transaction it is released
/// immediately, so always call this on a `Transaction`.
///
/// # Errors
/// Classified connection or statement errors.
pub async fn advisory_xact_lock(conn: &mut PgConnection, key: i64) -> Result<()> {
    let span = info_span!(
        "db.advisory_lock",
        db.system = "postgresql",
        db.operation = "SELECT"
    );
    async {
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(key)
            .execute(conn)
            .await
            .classify()?;
        Ok(())
    }
    .instrument(span)
    .await
}

/// A stable 64-bit lock key for `id` inside `namespace`.
///
/// The first eight bytes (big-endian) of `sha256(namespace || 0x00 || id)`. Different namespaces never collide on purpose; the hash
/// keeps unrelated features from sharing a key by accident.
#[must_use]
pub fn key_for(namespace: &str, id: &str) -> i64 {
    let mut hasher = Sha256::new();
    hasher.update(namespace.as_bytes());
    hasher.update([0u8]);
    hasher.update(id.as_bytes());
    let digest = hasher.finalize();
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(head)
}

#[cfg(test)]
mod tests {
    use super::key_for;

    #[test]
    fn key_for_is_stable_and_namespaced() {
        assert_eq!(key_for("tenant", "42"), key_for("tenant", "42"));
        assert_ne!(key_for("tenant", "42"), key_for("invoice", "42"));
        assert_ne!(key_for("tenant", "42"), key_for("tenant", "43"));
        // The separator matters: ("a", "bc") and ("ab", "c") differ.
        assert_ne!(key_for("a", "bc"), key_for("ab", "c"));
    }
}
