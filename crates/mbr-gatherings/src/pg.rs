//! [`PgGatheringStore`] and [`MIGRATOR`] (feature `postgres`).

use mbr_tenancy::TenantId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::migrate::Migrator;
use sqlx::types::Json;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::store::other_tenant;
use crate::{Gathering, GatheringStore, GatheringsError, Place, Result};

/// The crate's migrations (`1504_mbr_gatherings.sql`). Run alone or copy into your own chain;
/// the SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

/// Upsert and list statements for one table; the upsert never moves an id between tenants.
struct Table {
    upsert: &'static str,
    list: &'static str,
}

const GATHERINGS: Table = Table {
    upsert: "INSERT INTO mbr_gatherings (id, tenant, body) VALUES ($1, $2, $3) \
             ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body \
             WHERE mbr_gatherings.tenant = EXCLUDED.tenant",
    list: "SELECT body FROM mbr_gatherings WHERE tenant = $1 \
           ORDER BY body->>'name' COLLATE \"C\", id",
};

const PLACES: Table = Table {
    upsert: "INSERT INTO mbr_places (id, tenant, body) VALUES ($1, $2, $3) \
             ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body \
             WHERE mbr_places.tenant = EXCLUDED.tenant",
    list: "SELECT body FROM mbr_places WHERE tenant = $1 \
           ORDER BY body->>'name' COLLATE \"C\", id",
};

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store)`
fn store(e: sqlx::Error) -> GatheringsError {
    GatheringsError::Store(e.to_string())
}

/// [`GatheringStore`] on `mbr_gatherings` and `mbr_places` (JSON bodies, re-checked on read).
/// Cheap to clone.
#[derive(Debug, Clone)]
pub struct PgGatheringStore {
    pool: PgPool,
}

impl PgGatheringStore {
    /// A store over `pool`; the tables must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn upsert<T: Serialize + Sync>(
        &self,
        table: &Table,
        id: Uuid,
        tenant: TenantId,
        body: &T,
    ) -> Result<()> {
        let done = sqlx::query(table.upsert)
            .bind(id)
            .bind(tenant.0)
            .bind(Json(body))
            .execute(&self.pool)
            .await
            .map_err(store)?;
        if done.rows_affected() == 0 {
            return Err(other_tenant());
        }
        Ok(())
    }

    async fn list<T: DeserializeOwned + Send + Unpin + 'static>(
        &self,
        table: &Table,
        tenant: TenantId,
    ) -> Result<Vec<T>> {
        let rows = sqlx::query(table.list)
            .bind(tenant.0)
            .fetch_all(&self.pool)
            .await
            .map_err(store)?;
        rows.into_iter()
            .map(|r| r.try_get::<Json<T>, _>("body").map(|j| j.0).map_err(store))
            .collect()
    }
}

impl GatheringStore for PgGatheringStore {
    async fn put_gathering(&self, g: Gathering) -> Result<()> {
        g.validate()?;
        self.upsert(&GATHERINGS, g.id.0, g.tenant, &g).await
    }

    async fn gatherings(&self, tenant: TenantId) -> Result<Vec<Gathering>> {
        let all: Vec<Gathering> = self.list(&GATHERINGS, tenant).await?;
        all.into_iter().map(|g| g.validate().map(|()| g)).collect()
    }

    async fn put_place(&self, p: Place) -> Result<()> {
        p.validate()?;
        self.upsert(&PLACES, p.id.0, p.tenant, &p).await
    }

    async fn places(&self, tenant: TenantId) -> Result<Vec<Place>> {
        let all: Vec<Place> = self.list(&PLACES, tenant).await?;
        all.into_iter().map(|p| p.validate().map(|()| p)).collect()
    }
}
