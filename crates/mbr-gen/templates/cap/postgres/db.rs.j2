//! Postgres: `PgStore` with the embedded migrations in `./migrations`, registered as the hard
//! health check `postgres`.

use mbr_config::StartError;
use mbr_config::args::DatabaseArgs;
use mbr_store_postgres::{Migrator, PgStore, StoreError, migrate};

/// `./migrations`, re-embedded whenever a file changes (`build.rs`).
pub(crate) static MIGRATOR: Migrator = migrate!();

/// Connect to `DATABASE_URL` (or `DATABASE_URL_FILE`) and migrate.
///
/// # Errors
///
/// [`StartError::Other`] for a configuration problem or migration drift;
/// [`StartError::Dependency`] when the server cannot be reached.
pub(crate) async fn connect(args: DatabaseArgs) -> Result<PgStore, StartError> {
    let cfg = args.into_config().map_err(StartError::other)?;
    PgStore::builder(cfg)
        .migrator(&MIGRATOR)
        .connect()
        .await
        .map_err(|e| match e {
            StoreError::Config(_) | StoreError::MigrationDrift { .. } => StartError::other(e),
            other => StartError::dependency("postgres", other),
        })
}
