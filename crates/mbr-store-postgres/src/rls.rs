//! Row-level security by user: run a transaction as one user, so a policy on
//! `current_setting('app.current_user_id', true)` shows that user's rows only.
//!
//! The table and its policy stay in the app's own migrations:
//!
//! ```sql
//! ALTER TABLE user_credentials ENABLE ROW LEVEL SECURITY;
//! ALTER TABLE user_credentials FORCE ROW LEVEL SECURITY;
//! CREATE POLICY own_rows ON user_credentials
//!     USING (user_id = current_setting('app.current_user_id', true))
//!     WITH CHECK (user_id = current_setting('app.current_user_id', true));
//! ```
//!
//! The app role must not own the table and must not have `BYPASSRLS`.

use sqlx::{PgConnection, Postgres, Transaction};
use tracing::{Instrument as _, info_span};

use crate::{PgStore, Result, ResultExt as _, StoreError};

/// The setting a policy reads: `current_setting('app.current_user_id', true)`.
pub const CURRENT_USER_SETTING: &str = "app.current_user_id";

/// Sets [`CURRENT_USER_SETTING`] to `user_id` until the enclosing transaction ends.
///
/// Both the name and the value are bound parameters. Call this on a `Transaction`: outside
/// one, the setting is gone after the statement.
///
/// # Errors
/// [`StoreError::Config`] for an empty `user_id`, sent nowhere; classified statement errors.
pub async fn set_current_user(conn: &mut PgConnection, user_id: &str) -> Result<()> {
    if user_id.is_empty() {
        return Err(StoreError::Config(
            "the current user id for row-level security is empty".into(),
        ));
    }
    let span = info_span!("db.rls", db.system = "postgresql", db.operation = "SELECT");
    async {
        sqlx::query("SELECT set_config($1, $2, true)")
            .bind(CURRENT_USER_SETTING)
            .bind(user_id)
            .execute(conn)
            .await
            .classify()?;
        Ok(())
    }
    .instrument(span)
    .await
}

impl PgStore {
    /// [`PgStore::begin`], then [`set_current_user`]: every statement in the transaction runs
    /// as `user_id` for row-level security. Commit or roll back as usual; the setting ends
    /// with the transaction.
    ///
    /// # Errors
    /// As [`PgStore::begin`] and [`set_current_user`].
    pub async fn begin_as(&self, user_id: &str) -> Result<Transaction<'static, Postgres>> {
        if user_id.is_empty() {
            return Err(StoreError::Config(
                "the current user id for row-level security is empty".into(),
            ));
        }
        let mut tx = self.begin().await?;
        set_current_user(&mut tx, user_id).await?;
        Ok(tx)
    }
}
