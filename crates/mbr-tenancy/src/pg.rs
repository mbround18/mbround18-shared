//! [`PgTenantStore`] and [`MIGRATOR`] (feature `postgres`).

use sqlx::migrate::Migrator;
use sqlx::{PgPool, Row as _};

use crate::{Member, Result, RetentionPolicy, Role, TenancyError, Tenant, TenantId, TenantStore};

/// The crate's migrations (`1501_mbr_tenancy.sql`). Run alone or copy into your own chain; the
/// SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store)`
fn store(e: sqlx::Error) -> TenancyError {
    TenancyError::Store(e.to_string())
}

const fn role_text(r: Role) -> &'static str {
    match r {
        Role::Viewer => "viewer",
        Role::Member => "member",
        Role::Owner => "owner",
    }
}

fn role_of(s: &str) -> Result<Role> {
    match s {
        "viewer" => Ok(Role::Viewer),
        "member" => Ok(Role::Member),
        "owner" => Ok(Role::Owner),
        other => Err(TenancyError::Store(format!("unknown role {other}"))),
    }
}

/// [`TenantStore`] on `mbr_tenant` and `mbr_tenant_member`. Cheap to clone.
#[derive(Debug, Clone)]
pub struct PgTenantStore {
    pool: PgPool,
}

impl PgTenantStore {
    /// A store over `pool`; the tables must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl TenantStore for PgTenantStore {
    async fn put_tenant(&self, t: Tenant) -> Result<()> {
        sqlx::query(
            "INSERT INTO mbr_tenant (id, name, retention_months) VALUES ($1, $2, $3) \
             ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, retention_months = EXCLUDED.retention_months",
        )
        .bind(t.id.0)
        .bind(&t.name)
        .bind(t.retention.months.map(|m| i16::try_from(m).unwrap_or(i16::MAX)))
        .execute(&self.pool)
        .await
        .map_err(store)?;
        Ok(())
    }

    async fn tenant(&self, id: TenantId) -> Result<Option<Tenant>> {
        let row = sqlx::query("SELECT name, retention_months FROM mbr_tenant WHERE id = $1")
            .bind(id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(store)?;
        Ok(row.map(|r| {
            let months: Option<i16> = r.get("retention_months");
            Tenant {
                id,
                name: r.get("name"),
                retention: RetentionPolicy {
                    months: months.and_then(|m| u16::try_from(m).ok()),
                },
            }
        }))
    }

    async fn put_member(&self, m: Member) -> Result<()> {
        sqlx::query(
            "INSERT INTO mbr_tenant_member (tenant, user_id, role) VALUES ($1, $2, $3) \
             ON CONFLICT (tenant, user_id) DO UPDATE SET role = EXCLUDED.role",
        )
        .bind(m.tenant.0)
        .bind(&m.user)
        .bind(role_text(m.role))
        .execute(&self.pool)
        .await
        .map_err(store)?;
        Ok(())
    }

    async fn member(&self, tenant: TenantId, user: &str) -> Result<Option<Member>> {
        let row =
            sqlx::query("SELECT role FROM mbr_tenant_member WHERE tenant = $1 AND user_id = $2")
                .bind(tenant.0)
                .bind(user)
                .fetch_optional(&self.pool)
                .await
                .map_err(store)?;
        row.map(|r| {
            Ok(Member {
                tenant,
                user: user.to_owned(),
                role: role_of(r.get("role"))?,
            })
        })
        .transpose()
    }

    async fn members(&self, tenant: TenantId) -> Result<Vec<Member>> {
        let rows = sqlx::query(
            "SELECT user_id, role FROM mbr_tenant_member WHERE tenant = $1 ORDER BY user_id",
        )
        .bind(tenant.0)
        .fetch_all(&self.pool)
        .await
        .map_err(store)?;
        rows.into_iter()
            .map(|r| {
                Ok(Member {
                    tenant,
                    user: r.get("user_id"),
                    role: role_of(r.get("role"))?,
                })
            })
            .collect()
    }
}
