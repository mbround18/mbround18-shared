//! Optional application database: `PgStore` with the embedded migrations in `./migrations`,
//! registered as the hard health check `postgres`.

use mbr_config::StartError;
use mbr_config::types::DatabaseConfig;
use mbr_store_postgres::{Migrator, PgStore, StoreError, migrate};
use secrecy::ExposeSecret as _;

/// `./migrations`, re-embedded whenever a file changes (`build.rs`). The same static works with
/// `#[mbr_store_postgres::sqlx::test(migrator = "MIGRATOR")]`.
pub static MIGRATOR: Migrator = migrate!();

/// Connect to Postgres and migrate when `database` names a `postgres://` URL. SQLite URLs (used
/// by the auth store) and `None` yield `Ok(None)`: this store is Postgres-only.
///
/// # Errors
/// [`StartError::Other`] for a configuration problem (`app_role`, TLS downgrade, migration drift);
/// [`StartError::Dependency`] when the server cannot be reached.
pub async fn connect(database: Option<&DatabaseConfig>) -> Result<Option<PgStore>, StartError> {
    let Some(cfg) = database else {
        return Ok(None);
    };
    let is_postgres = cfg
        .url
        .expose_secret()
        .split_once(':')
        .is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("postgres") || scheme.eq_ignore_ascii_case("postgresql")
        });
    if !is_postgres {
        return Ok(None);
    }
    PgStore::builder(cfg.clone())
        .migrator(&MIGRATOR)
        .connect()
        .await
        .map(Some)
        .map_err(|e| match e {
            StoreError::Config(_) | StoreError::MigrationDrift { .. } => StartError::other(e),
            other => StartError::dependency("postgres", other),
        })
}
