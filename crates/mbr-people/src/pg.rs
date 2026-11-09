//! [`PgPersonStore`] and [`MIGRATOR`] (feature `postgres`).

use chrono::{DateTime, Utc};
use mbr_codes::CodeId;
use mbr_tenancy::{BoxFuture, PersonId, PersonalData, TenancyError, TenantId};
use serde::{Deserialize, Serialize};
use sqlx::migrate::Migrator;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool, Row as _};
use uuid::Uuid;

use crate::{FieldValue, PeopleError, Person, PersonStore, Result};

/// The crate's migrations (`1502_mbr_people.sql`). Run alone or copy into your own chain; the
/// SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store)`
fn store(e: sqlx::Error) -> PeopleError {
    PeopleError::Store(e.to_string())
}

#[derive(Default, Serialize, Deserialize)]
struct Fields {
    name: Option<FieldValue>,
    organization: Option<FieldValue>,
    email: Option<FieldValue>,
    phone: Option<FieldValue>,
}

macro_rules! columns {
    () => {
        "id, tenant, fields, code_ids, aliases, created_at, updated_at"
    };
}

fn person(r: &PgRow) -> Person {
    let Json(f): Json<Fields> = r.get("fields");
    let Json(code_ids): Json<Vec<CodeId>> = r.get("code_ids");
    let aliases: Vec<Uuid> = r.get("aliases");
    Person {
        id: PersonId(r.get("id")),
        tenant: TenantId(r.get("tenant")),
        name: f.name,
        organization: f.organization,
        email: f.email,
        phone: f.phone,
        code_ids,
        aliases: aliases.into_iter().map(PersonId).collect(),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

fn fields(p: &Person) -> Json<Fields> {
    Json(Fields {
        name: p.name.clone(),
        organization: p.organization.clone(),
        email: p.email.clone(),
        phone: p.phone.clone(),
    })
}

/// The person with this id or alias, on an open connection or transaction.
///
/// # Errors
/// `Store` when the query fails.
pub async fn get_in(
    conn: &mut PgConnection,
    tenant: TenantId,
    id: PersonId,
) -> Result<Option<Person>> {
    let row = sqlx::query(concat!(
        "SELECT ",
        columns!(),
        " FROM mbr_people WHERE tenant = $1 AND (id = $2 OR $2 = ANY (aliases))"
    ))
    .bind(tenant.0)
    .bind(id.0)
    .fetch_optional(conn)
    .await
    .map_err(store)?;
    Ok(row.as_ref().map(person))
}

/// The person holding `code`, on an open connection or transaction.
///
/// # Errors
/// `Store` when the query fails.
pub async fn find_by_code_in(
    conn: &mut PgConnection,
    tenant: TenantId,
    code: &CodeId,
) -> Result<Option<Person>> {
    let row = sqlx::query(concat!(
        "SELECT ",
        columns!(),
        " FROM mbr_people WHERE id = \
         (SELECT person FROM mbr_person_codes WHERE tenant = $1 AND issuer = $2 AND code_id = $3)"
    ))
    .bind(tenant.0)
    .bind(&code.issuer)
    .bind(&code.id)
    .fetch_optional(conn)
    .await
    .map_err(store)?;
    Ok(row.as_ref().map(person))
}

async fn claim_codes(conn: &mut PgConnection, p: &Person) -> Result<()> {
    sqlx::query("DELETE FROM mbr_person_codes WHERE person = $1")
        .bind(p.id.0)
        .execute(&mut *conn)
        .await
        .map_err(store)?;
    for c in &p.code_ids {
        let owner: Uuid = sqlx::query_scalar(
            "INSERT INTO mbr_person_codes (tenant, issuer, code_id, person) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (tenant, issuer, code_id) DO UPDATE SET person = mbr_person_codes.person \
             RETURNING person",
        )
        .bind(p.tenant.0)
        .bind(&c.issuer)
        .bind(&c.id)
        .bind(p.id.0)
        .fetch_one(&mut *conn)
        .await
        .map_err(store)?;
        if owner != p.id.0 {
            return Err(PeopleError::CodeTaken {
                issuer: c.issuer.clone(),
                id: c.id.clone(),
            });
        }
    }
    Ok(())
}

/// Insert a new person on an open transaction, claiming its code ids. Roll back on error.
///
/// # Errors
/// `CodeTaken` when another person holds one of its code ids; `Store` when a query fails.
pub async fn insert_in(conn: &mut PgConnection, p: &Person) -> Result<()> {
    sqlx::query(concat!(
        "INSERT INTO mbr_people (",
        columns!(),
        ") VALUES ($1, $2, $3, $4, $5, $6, $7)"
    ))
    .bind(p.id.0)
    .bind(p.tenant.0)
    .bind(fields(p))
    .bind(Json(&p.code_ids))
    .bind(p.aliases.iter().map(|a| a.0).collect::<Vec<_>>())
    .bind(p.created_at)
    .bind(p.updated_at)
    .execute(&mut *conn)
    .await
    .map_err(store)?;
    claim_codes(conn, p).await
}

/// Replace a person on an open transaction. Roll back on error.
///
/// # Errors
/// `NotFound` when it does not exist in its tenant; `CodeTaken`; `Store`.
pub async fn update_in(conn: &mut PgConnection, p: &Person) -> Result<()> {
    let n = sqlx::query(
        "UPDATE mbr_people SET fields = $3, code_ids = $4, aliases = $5, created_at = $6, updated_at = $7 \
         WHERE id = $1 AND tenant = $2",
    )
    .bind(p.id.0)
    .bind(p.tenant.0)
    .bind(fields(p))
    .bind(Json(&p.code_ids))
    .bind(p.aliases.iter().map(|a| a.0).collect::<Vec<_>>())
    .bind(p.created_at)
    .bind(p.updated_at)
    .execute(&mut *conn)
    .await
    .map_err(store)?
    .rows_affected();
    if n == 0 {
        return Err(PeopleError::NotFound(p.id.0.to_string()));
    }
    claim_codes(conn, p).await
}

/// [`PersonStore`] and [`PersonalData`] on `mbr_people`, `mbr_person_codes` and
/// `mbr_person_dismissed`. Cheap to clone.
#[derive(Debug, Clone)]
pub struct PgPersonStore {
    pool: PgPool,
}

impl PgPersonStore {
    /// A store over `pool`; the tables must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// The pool, for callers that open their own transaction around `insert_in` and friends.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }
}

impl PersonStore for PgPersonStore {
    async fn get(&self, tenant: TenantId, id: PersonId) -> Result<Option<Person>> {
        let mut conn = self.pool.acquire().await.map_err(store)?;
        get_in(&mut conn, tenant, id).await
    }

    async fn find_by_code(&self, tenant: TenantId, code: &CodeId) -> Result<Option<Person>> {
        let mut conn = self.pool.acquire().await.map_err(store)?;
        find_by_code_in(&mut conn, tenant, code).await
    }

    async fn insert(&self, person: Person) -> Result<()> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        insert_in(&mut tx, &person).await?;
        tx.commit().await.map_err(store)
    }

    async fn update(&self, person: Person) -> Result<()> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        update_in(&mut tx, &person).await?;
        tx.commit().await.map_err(store)
    }

    async fn list(&self, tenant: TenantId) -> Result<Vec<Person>> {
        let rows = sqlx::query(concat!(
            "SELECT ",
            columns!(),
            " FROM mbr_people WHERE tenant = $1 ORDER BY created_at, id"
        ))
        .bind(tenant.0)
        .fetch_all(&self.pool)
        .await
        .map_err(store)?;
        Ok(rows.iter().map(person).collect())
    }

    async fn merge(
        &self,
        tenant: TenantId,
        keep: PersonId,
        other: PersonId,
        now: DateTime<Utc>,
    ) -> Result<Person> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let k = get_in(&mut tx, tenant, keep)
            .await?
            .ok_or_else(|| PeopleError::NotFound(keep.0.to_string()))?;
        let o = get_in(&mut tx, tenant, other)
            .await?
            .ok_or_else(|| PeopleError::NotFound(other.0.to_string()))?;
        let other_row = o.id;
        let merged = crate::merge(k, o, now)?;
        sqlx::query("DELETE FROM mbr_people WHERE id = $1 AND tenant = $2")
            .bind(other_row.0)
            .bind(tenant.0)
            .execute(&mut *tx)
            .await
            .map_err(store)?;
        update_in(&mut tx, &merged).await?;
        tx.commit().await.map_err(store)?;
        Ok(merged)
    }

    async fn dismiss(&self, tenant: TenantId, a: PersonId, b: PersonId) -> Result<()> {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        sqlx::query("INSERT INTO mbr_person_dismissed (tenant, a, b) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
            .bind(tenant.0)
            .bind(a.0)
            .bind(b.0)
            .execute(&self.pool)
            .await
            .map_err(store)?;
        Ok(())
    }

    async fn dismissed(&self, tenant: TenantId) -> Result<Vec<(PersonId, PersonId)>> {
        let rows =
            sqlx::query("SELECT a, b FROM mbr_person_dismissed WHERE tenant = $1 ORDER BY a, b")
                .bind(tenant.0)
                .fetch_all(&self.pool)
                .await
                .map_err(store)?;
        Ok(rows
            .iter()
            .map(|r| (PersonId(r.get("a")), PersonId(r.get("b"))))
            .collect())
    }
}

impl PersonalData for PgPersonStore {
    fn kind(&self) -> &'static str {
        "person"
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        Box::pin(async move {
            let p = self.get(tenant, person).await?;
            p.map(|p| serde_json::to_value(p).map_err(|e| TenancyError::Store(e.to_string())))
                .into_iter()
                .collect()
        })
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(store)?;
            let n = sqlx::query(
                "DELETE FROM mbr_people WHERE tenant = $1 AND (id = $2 OR $2 = ANY (aliases))",
            )
            .bind(tenant.0)
            .bind(person.0)
            .execute(&mut *tx)
            .await
            .map_err(store)?
            .rows_affected();
            sqlx::query(
                "DELETE FROM mbr_person_dismissed WHERE tenant = $1 AND (a = $2 OR b = $2)",
            )
            .bind(tenant.0)
            .bind(person.0)
            .execute(&mut *tx)
            .await
            .map_err(store)?;
            tx.commit().await.map_err(store)?;
            Ok(n)
        })
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(async move {
            let n = sqlx::query("DELETE FROM mbr_people WHERE tenant = $1 AND created_at < $2")
                .bind(tenant.0)
                .bind(cutoff)
                .execute(&self.pool)
                .await
                .map_err(store)?
                .rows_affected();
            Ok(n)
        })
    }
}
