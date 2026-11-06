//! [`SchemaHarness`]: run a test against a throwaway schema on a shared database.

use std::fmt;

use mbr_store_core::Result;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnection, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection as _};
use tracing::warn;

use crate::pg::session_setup;
use crate::{PgStore, ResultExt as _};

/// A schema named `mbr_test_<hex>` created as the owner role, a pool whose connections
/// `SET search_path` to it (after the store's `SET ROLE`), and a `Drop` that schedules
/// `DROP SCHEMA … CASCADE`.
pub struct SchemaHarness {
    schema: String,
    pool: PgPool,
    store: PgStore,
}

impl SchemaHarness {
    /// Create the schema and a small pool pointed at it.
    ///
    /// # Errors
    /// The owner connection fails or the schema cannot be created.
    pub async fn new(store: &PgStore) -> Result<Self> {
        let schema = format!(
            "mbr_test_{}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        );
        let mut owner = PgConnection::connect_with(&store.owner_opts)
            .await
            .classify()?;
        sqlx::query(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
            .execute(&mut owner)
            .await
            .classify()?;
        if let Some(role) = &store.app_role {
            sqlx::query(AssertSqlSafe(format!(
                "GRANT USAGE, CREATE ON SCHEMA {schema} TO {role}"
            )))
            .execute(&mut owner)
            .await
            .classify()?;
            sqlx::query(AssertSqlSafe(format!(
                "ALTER DEFAULT PRIVILEGES IN SCHEMA {schema} GRANT ALL PRIVILEGES ON TABLES TO {role}"
            )))
            .execute(&mut owner)
            .await
            .classify()?;
            sqlx::query(AssertSqlSafe(format!(
                "ALTER DEFAULT PRIVILEGES IN SCHEMA {schema} GRANT ALL PRIVILEGES ON SEQUENCES TO {role}"
            )))
            .execute(&mut owner)
            .await
            .classify()?;
        }
        drop(owner.close().await);

        let role = store.app_role.clone();
        let timeout = store.statement_timeout;
        let path = schema.clone();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .test_before_acquire(true)
            .after_connect(move |conn, _meta| {
                session_setup(conn, role.clone(), timeout, Some(path.clone()))
            })
            .connect_with(store.app_opts.clone())
            .await
            .classify()?;
        Ok(Self {
            schema,
            pool,
            store: store.clone(),
        })
    }

    /// The schema name.
    #[must_use]
    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// Pool whose connections run inside the schema as the app role.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Run `m` inside the schema as the owner role (`_sqlx_migrations` lands in the schema too).
    ///
    /// # Errors
    /// As `PgStore::migrate_with`.
    pub async fn migrate(&self, m: &Migrator) -> Result<()> {
        let mut owner = PgConnection::connect_with(&self.store.owner_opts)
            .await
            .classify()?;
        session_setup(&mut owner, None, None, Some(self.schema.clone()))
            .await
            .classify()?;
        let outcome = m.run(&mut owner).await.classify();
        drop(owner.close().await);
        outcome
    }

    /// Drop the schema now instead of on `Drop`.
    ///
    /// # Errors
    /// The owner connection fails.
    pub async fn teardown(self) -> Result<()> {
        let mut me = self;
        let schema = std::mem::take(&mut me.schema);
        me.pool.close().await;
        drop_schema(&me.store, &schema).await
    }
}

async fn drop_schema(store: &PgStore, schema: &str) -> Result<()> {
    if schema.is_empty() {
        return Ok(());
    }
    let mut owner = PgConnection::connect_with(&store.owner_opts)
        .await
        .classify()?;
    sqlx::query(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&mut owner)
        .await
        .classify()?;
    drop(owner.close().await);
    Ok(())
}

impl Drop for SchemaHarness {
    fn drop(&mut self) {
        let schema = std::mem::take(&mut self.schema);
        if schema.is_empty() {
            return;
        }
        let store = self.store.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Err(e) = drop_schema(&store, &schema).await {
                    warn!(schema, error = %e, "schema harness cleanup failed");
                }
            });
        } else {
            warn!(
                schema,
                "schema harness dropped outside a runtime; schema leaked"
            );
        }
    }
}

impl fmt::Debug for SchemaHarness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemaHarness")
            .field("schema", &self.schema)
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}
