//! [`PgAnnotationStore`] and [`MIGRATOR`] (feature `postgres`).

use chrono::{DateTime, Utc};
use mbr_tenancy::{BoxFuture, PersonId, PersonalData, SubjectRef, TenancyError, TenantId};
use sqlx::migrate::Migrator;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};

use crate::{AnnotationStore, Annotations, AnnotationsError, FollowUp, KIND, Result, TagSet};

/// The crate's migrations (`1505_mbr_annotations.sql`). Run alone or copy into your own chain;
/// the SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store)`
fn store(e: sqlx::Error) -> AnnotationsError {
    AnnotationsError::Store(e.to_string())
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(tenancy)`
fn tenancy(e: sqlx::Error) -> TenancyError {
    TenancyError::Store(e.to_string())
}

fn annotations(subject: SubjectRef, r: &PgRow) -> Annotations {
    Annotations {
        subject,
        tags: r.get("tags"),
        note: r.get("note"),
        follow_up: FollowUp {
            done_at: r.get("done_at"),
        },
    }
}

/// [`AnnotationStore`] on `mbr_tag_sets` and `mbr_annotations`, also a `PersonalData` source
/// for subjects of kind `person`. Cheap to clone.
#[derive(Debug, Clone)]
pub struct PgAnnotationStore {
    pool: PgPool,
}

impl PgAnnotationStore {
    /// A store over `pool`; the tables must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl AnnotationStore for PgAnnotationStore {
    async fn tag_set(&self, tenant: TenantId, subject_kind: &str) -> Result<Option<TagSet>> {
        let row =
            sqlx::query("SELECT tags FROM mbr_tag_sets WHERE tenant = $1 AND subject_kind = $2")
                .bind(tenant.0)
                .bind(subject_kind)
                .fetch_optional(&self.pool)
                .await
                .map_err(store)?;
        Ok(row.map(|r| TagSet {
            tenant,
            subject_kind: subject_kind.to_owned(),
            tags: r.get("tags"),
        }))
    }

    async fn put_tag_set(&self, set: TagSet) -> Result<()> {
        set.validate()?;
        sqlx::query(
            "INSERT INTO mbr_tag_sets (tenant, subject_kind, tags) VALUES ($1, $2, $3) \
             ON CONFLICT (tenant, subject_kind) DO UPDATE SET tags = EXCLUDED.tags",
        )
        .bind(set.tenant.0)
        .bind(&set.subject_kind)
        .bind(&set.tags)
        .execute(&self.pool)
        .await
        .map_err(store)?;
        Ok(())
    }

    async fn get(&self, tenant: TenantId, subject: &SubjectRef) -> Result<Option<Annotations>> {
        let row = sqlx::query(
            "SELECT tags, note, done_at FROM mbr_annotations \
             WHERE tenant = $1 AND subject_kind = $2 AND subject_id = $3",
        )
        .bind(tenant.0)
        .bind(&subject.kind)
        .bind(&subject.id)
        .fetch_optional(&self.pool)
        .await
        .map_err(store)?;
        Ok(row.map(|r| annotations(subject.clone(), &r)))
    }

    async fn put(&self, tenant: TenantId, a: Annotations, now: DateTime<Utc>) -> Result<()> {
        sqlx::query(
            "INSERT INTO mbr_annotations \
             (tenant, subject_kind, subject_id, tags, note, done_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (tenant, subject_kind, subject_id) DO UPDATE SET \
             tags = EXCLUDED.tags, note = EXCLUDED.note, done_at = EXCLUDED.done_at, \
             updated_at = EXCLUDED.updated_at",
        )
        .bind(tenant.0)
        .bind(&a.subject.kind)
        .bind(&a.subject.id)
        .bind(&a.tags)
        .bind(&a.note)
        .bind(a.follow_up.done_at)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(store)?;
        Ok(())
    }
}

impl PgAnnotationStore {
    async fn export_now(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> mbr_tenancy::Result<Vec<serde_json::Value>> {
        let subject = SubjectRef::person(person);
        let rows = sqlx::query(
            "SELECT tags, note, done_at FROM mbr_annotations \
             WHERE tenant = $1 AND subject_kind = $2 AND subject_id = $3",
        )
        .bind(tenant.0)
        .bind(&subject.kind)
        .bind(&subject.id)
        .fetch_all(&self.pool)
        .await
        .map_err(tenancy)?;
        rows.iter()
            .map(|r| {
                serde_json::to_value(annotations(subject.clone(), r))
                    .map_err(|e| TenancyError::Store(e.to_string()))
            })
            .collect()
    }

    async fn delete_now(&self, tenant: TenantId, person: PersonId) -> mbr_tenancy::Result<u64> {
        let done = sqlx::query(
            "DELETE FROM mbr_annotations \
             WHERE tenant = $1 AND subject_kind = 'person' AND subject_id = $2",
        )
        .bind(tenant.0)
        .bind(person.to_string())
        .execute(&self.pool)
        .await
        .map_err(tenancy)?;
        Ok(done.rows_affected())
    }

    async fn purge_now(&self, tenant: TenantId, cutoff: DateTime<Utc>) -> mbr_tenancy::Result<u64> {
        let done = sqlx::query("DELETE FROM mbr_annotations WHERE tenant = $1 AND updated_at < $2")
            .bind(tenant.0)
            .bind(cutoff)
            .execute(&self.pool)
            .await
            .map_err(tenancy)?;
        Ok(done.rows_affected())
    }
}

impl PersonalData for PgAnnotationStore {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        Box::pin(self.export_now(tenant, person))
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(self.delete_now(tenant, person))
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(self.purge_now(tenant, cutoff))
    }
}
