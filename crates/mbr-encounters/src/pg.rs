//! [`PgEncounterStore`] and [`MIGRATOR`] (feature `postgres`).

use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use mbr_codes::Reading;
use mbr_idempotency::{Created, idempotent_insert};
use mbr_tenancy::{
    BoxFuture, ContextRef, EncounterId, MemberId, PersonId, PersonalData, TenancyError, TenantId,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgPool, Row as _};

use crate::{Encounter, EncounterStore, EncountersError, Recorded, Result, Window};

/// The crate's migrations (`1503_mbr_encounters.sql`). Run alone or copy into your own chain;
/// the SQL is idempotent.
pub static MIGRATOR: Migrator = mbr_store_postgres::migrate!();

#[allow(clippy::needless_pass_by_value)] // used as `map_err(store)`
fn store(e: sqlx::Error) -> EncountersError {
    EncountersError::Store(e.to_string())
}

macro_rules! columns {
    () => {
        "id, tenant, context_kind, context_id, raw, reading, person, occurred_at, ended_at, \
         recorded_by, created_at, updated_at"
    };
}

const COLUMNS: [&str; 12] = [
    "id",
    "tenant",
    "context_kind",
    "context_id",
    "raw",
    "reading",
    "person",
    "occurred_at",
    "ended_at",
    "recorded_by",
    "created_at",
    "updated_at",
];

/// Insert, or the existing row for the same scanned code in the same context.
static INSERT_RAW: LazyLock<String> = LazyLock::new(|| {
    idempotent_insert(
        "mbr_encounters",
        &COLUMNS,
        &["tenant", "context_kind", "context_id", "raw"],
    )
    .unwrap_or_default()
});

/// Insert, or the existing row with the same id (a typed encounter sent twice).
static INSERT_ID: LazyLock<String> =
    LazyLock::new(|| idempotent_insert("mbr_encounters", &COLUMNS, &["id"]).unwrap_or_default());

struct Row(Encounter);

impl<'r> FromRow<'r, PgRow> for Row {
    fn from_row(r: &'r PgRow) -> std::result::Result<Self, sqlx::Error> {
        let reading: Option<Json<Reading>> = r.try_get("reading")?;
        let person: Option<uuid::Uuid> = r.try_get("person")?;
        let member: Option<uuid::Uuid> = r.try_get("recorded_by")?;
        Ok(Self(Encounter {
            id: EncounterId(r.try_get("id")?),
            tenant: TenantId(r.try_get("tenant")?),
            context: ContextRef {
                kind: r.try_get("context_kind")?,
                id: r.try_get("context_id")?,
            },
            raw: r.try_get("raw")?,
            reading: reading.map(|Json(r)| r),
            person: person.map(PersonId),
            occurred_at: r.try_get("occurred_at")?,
            ended_at: r.try_get("ended_at")?,
            recorded_by: member.map(MemberId),
            created_at: r.try_get("created_at")?,
            updated_at: r.try_get("updated_at")?,
        }))
    }
}

async fn fetch_in(
    conn: &mut PgConnection,
    id: EncounterId,
    lock: bool,
) -> Result<Option<Encounter>> {
    let sql = if lock {
        concat!(
            "SELECT ",
            columns!(),
            " FROM mbr_encounters WHERE id = $1 FOR UPDATE"
        )
    } else {
        concat!("SELECT ", columns!(), " FROM mbr_encounters WHERE id = $1")
    };
    let row: Option<Row> = sqlx::query_as(sql)
        .bind(id.0)
        .fetch_optional(conn)
        .await
        .map_err(store)?;
    Ok(row.map(|Row(e)| e))
}

/// Record an encounter on an open connection or transaction: the [`EncounterStore::record`]
/// rules, with the same `again` answers as the mem store.
///
/// # Errors
/// `Invalid("id")` when the id belongs to another tenant; `Store` when a query fails.
pub async fn record_in(conn: &mut PgConnection, e: &Encounter) -> Result<Recorded> {
    if let Some(existing) = fetch_in(conn, e.id, false).await? {
        if existing.tenant != e.tenant {
            return Err(EncountersError::Invalid {
                field: "id",
                reason: "already exists".into(),
            });
        }
        return Ok(Recorded {
            encounter: existing,
            again: true,
        });
    }
    let sql: &'static str = if e.raw.is_some() {
        INSERT_RAW.as_str()
    } else {
        INSERT_ID.as_str()
    };
    let created: Created<Row> = sqlx::query_as(sql)
        .bind(e.id.0)
        .bind(e.tenant.0)
        .bind(&e.context.kind)
        .bind(&e.context.id)
        .bind(&e.raw)
        .bind(e.reading.as_ref().map(Json))
        .bind(e.person.map(|p| p.0))
        .bind(e.occurred_at)
        .bind(e.ended_at)
        .bind(e.recorded_by.map(|m| m.0))
        .bind(e.created_at)
        .bind(e.updated_at)
        .fetch_one(&mut *conn)
        .await
        .map_err(store)?;
    let Row(encounter) = created.value;
    if encounter.tenant != e.tenant {
        return Err(EncountersError::Invalid {
            field: "id",
            reason: "already exists".into(),
        });
    }
    Ok(Recorded {
        encounter,
        again: created.again,
    })
}

/// Apply `f` to the encounter, locked, and write back its end time, person and `updated_at`.
async fn edit_in(
    conn: &mut PgConnection,
    tenant: TenantId,
    id: EncounterId,
    f: impl FnOnce(&mut Encounter) -> Result<()> + Send,
) -> Result<Encounter> {
    let mut e = fetch_in(conn, id, true)
        .await?
        .filter(|e| e.tenant == tenant)
        .ok_or_else(|| EncountersError::NotFound(id.to_string()))?;
    f(&mut e)?;
    sqlx::query(
        "UPDATE mbr_encounters SET ended_at = $3, person = $4, updated_at = $5 \
         WHERE id = $1 AND tenant = $2",
    )
    .bind(e.id.0)
    .bind(e.tenant.0)
    .bind(e.ended_at)
    .bind(e.person.map(|p| p.0))
    .bind(e.updated_at)
    .execute(&mut *conn)
    .await
    .map_err(store)?;
    Ok(e)
}

/// Link an encounter to a person (or unlink it) on an open transaction.
///
/// # Errors
/// `NotFound` when it does not exist in `tenant`; `Store`.
pub async fn relink_in(
    conn: &mut PgConnection,
    tenant: TenantId,
    id: EncounterId,
    person: Option<PersonId>,
    now: DateTime<Utc>,
) -> Result<Encounter> {
    edit_in(conn, tenant, id, |e| {
        e.person = person;
        e.updated_at = now;
        Ok(())
    })
    .await
}

/// [`EncounterStore`] and [`PersonalData`] on `mbr_encounters`. Cheap to clone.
///
/// With [`Self::with_outbox`] (feature `outbox`), each new encounter and each edit also
/// enqueues an `EncounterEvent` in the same transaction; run `mbr_events_outbox::MIGRATOR`
/// too.
#[derive(Debug, Clone)]
pub struct PgEncounterStore {
    pool: PgPool,
    #[cfg(feature = "outbox")]
    outbox: bool,
}

impl PgEncounterStore {
    /// A store over `pool`; the table must exist (see [`MIGRATOR`]).
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self {
            pool,
            #[cfg(feature = "outbox")]
            outbox: false,
        }
    }

    /// Also enqueue `encounter.recorded` and `encounter.updated` in the outbox.
    #[cfg(feature = "outbox")]
    #[must_use]
    pub const fn with_outbox(mut self) -> Self {
        self.outbox = true;
        self
    }

    /// The pool, for callers that open their own transaction around [`record_in`].
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    #[cfg(feature = "outbox")]
    pub(crate) async fn emit(
        &self,
        conn: &mut PgConnection,
        event: Option<crate::EncounterEvent>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        if let (true, Some(ev)) = (self.outbox, event) {
            mbr_events_outbox::Outbox::enqueue(conn, &ev.envelope(at))
                .await
                .map_err(|e| EncountersError::Store(e.to_string()))?;
        }
        Ok(())
    }

    #[cfg(not(feature = "outbox"))]
    #[allow(clippy::unused_self, reason = "same shape as the outbox version")]
    pub(crate) fn emit(
        &self,
        _: &mut PgConnection,
        _: Option<()>,
        _: DateTime<Utc>,
    ) -> std::future::Ready<Result<()>> {
        std::future::ready(Ok(()))
    }

    async fn edit(
        &self,
        tenant: TenantId,
        id: EncounterId,
        f: impl FnOnce(&mut Encounter) -> Result<()> + Send,
    ) -> Result<Encounter> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let e = edit_in(&mut tx, tenant, id, f).await?;
        self.emit(&mut tx, updated(&e), e.updated_at).await?;
        tx.commit().await.map_err(store)?;
        Ok(e)
    }

    async fn list(
        &self,
        tenant: TenantId,
        window: Window,
        sql: &'static str,
        a: impl ListArg,
    ) -> Result<Vec<Encounter>> {
        let q = sqlx::query_as::<_, Row>(sql).bind(tenant.0);
        let q = a.bind(q);
        let rows = q
            .bind(window.from)
            .bind(window.to)
            .fetch_all(&self.pool)
            .await
            .map_err(store)?;
        Ok(rows.into_iter().map(|Row(e)| e).collect())
    }
}

#[cfg(feature = "outbox")]
pub(crate) fn recorded(r: &Recorded) -> Option<crate::EncounterEvent> {
    crate::EncounterEvent::recorded(r)
}

#[cfg(feature = "outbox")]
#[allow(clippy::unnecessary_wraps, reason = "same shape as `recorded`")]
fn updated(e: &Encounter) -> Option<crate::EncounterEvent> {
    Some(crate::EncounterEvent::Updated {
        encounter: e.clone(),
    })
}

#[cfg(not(feature = "outbox"))]
pub(crate) const fn recorded(_: &Recorded) -> Option<()> {
    None
}

#[cfg(not(feature = "outbox"))]
const fn updated(_: &Encounter) -> Option<()> {
    None
}

type Query<'q> = sqlx::query::QueryAs<'q, sqlx::Postgres, Row, sqlx::postgres::PgArguments>;

/// The second bound value of a list query.
trait ListArg: Send {
    fn bind(self, q: Query<'_>) -> Query<'_>;
}

impl ListArg for uuid::Uuid {
    fn bind(self, q: Query<'_>) -> Query<'_> {
        q.bind(self)
    }
}

impl ListArg for (String, String) {
    fn bind(self, q: Query<'_>) -> Query<'_> {
        q.bind(self.0).bind(self.1)
    }
}

macro_rules! window {
    ($n:literal, $m:literal) => {
        concat!(
            " AND ($",
            $n,
            "::timestamptz IS NULL OR occurred_at >= $",
            $n,
            ")",
            " AND ($",
            $m,
            "::timestamptz IS NULL OR occurred_at < $",
            $m,
            ")",
            " ORDER BY occurred_at, id"
        )
    };
}

impl EncounterStore for PgEncounterStore {
    async fn record(&self, e: Encounter) -> Result<Recorded> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let rec = record_in(&mut tx, &e).await?;
        self.emit(&mut tx, recorded(&rec), rec.encounter.created_at)
            .await?;
        tx.commit().await.map_err(store)?;
        Ok(rec)
    }

    async fn get(&self, tenant: TenantId, id: EncounterId) -> Result<Option<Encounter>> {
        let mut conn = self.pool.acquire().await.map_err(store)?;
        Ok(fetch_in(&mut conn, id, false)
            .await?
            .filter(|e| e.tenant == tenant))
    }

    async fn set_ended(
        &self,
        tenant: TenantId,
        id: EncounterId,
        ended_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Encounter> {
        self.edit(tenant, id, |e| crate::set_ended(e, ended_at, now))
            .await
    }

    async fn by_person(
        &self,
        tenant: TenantId,
        person: PersonId,
        window: Window,
    ) -> Result<Vec<Encounter>> {
        const SQL: &str = concat!(
            "SELECT ",
            columns!(),
            " FROM mbr_encounters WHERE tenant = $1 AND person = $2",
            window!("3", "4")
        );
        self.list(tenant, window, SQL, person.0).await
    }

    async fn by_member(
        &self,
        tenant: TenantId,
        member: MemberId,
        window: Window,
    ) -> Result<Vec<Encounter>> {
        const SQL: &str = concat!(
            "SELECT ",
            columns!(),
            " FROM mbr_encounters WHERE tenant = $1 AND recorded_by = $2",
            window!("3", "4")
        );
        self.list(tenant, window, SQL, member.0).await
    }

    async fn by_context(
        &self,
        tenant: TenantId,
        context: &ContextRef,
        window: Window,
    ) -> Result<Vec<Encounter>> {
        const SQL: &str = concat!(
            "SELECT ",
            columns!(),
            " FROM mbr_encounters WHERE tenant = $1 AND context_kind = $2 AND context_id = $3",
            window!("4", "5")
        );
        self.list(
            tenant,
            window,
            SQL,
            (context.kind.clone(), context.id.clone()),
        )
        .await
    }

    async fn relink(
        &self,
        tenant: TenantId,
        id: EncounterId,
        person: Option<PersonId>,
        now: DateTime<Utc>,
    ) -> Result<Encounter> {
        self.edit(tenant, id, |e| {
            e.person = person;
            e.updated_at = now;
            Ok(())
        })
        .await
    }
}

fn tenancy(e: EncountersError) -> TenancyError {
    e.into()
}

impl PersonalData for PgEncounterStore {
    fn kind(&self) -> &'static str {
        crate::KIND
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        Box::pin(async move {
            let found = self
                .by_person(tenant, person, Window::ALL)
                .await
                .map_err(tenancy)?;
            found
                .iter()
                .map(|e| serde_json::to_value(e).map_err(|e| TenancyError::Store(e.to_string())))
                .collect()
        })
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(async move {
            let n = sqlx::query("DELETE FROM mbr_encounters WHERE tenant = $1 AND person = $2")
                .bind(tenant.0)
                .bind(person.0)
                .execute(&self.pool)
                .await
                .map_err(|e| tenancy(store(e)))?
                .rows_affected();
            Ok(n)
        })
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(async move {
            let n = sqlx::query("DELETE FROM mbr_encounters WHERE tenant = $1 AND created_at < $2")
                .bind(tenant.0)
                .bind(cutoff)
                .execute(&self.pool)
                .await
                .map_err(|e| tenancy(store(e)))?
                .rows_affected();
            Ok(n)
        })
    }
}

/// [`crate::Capture::record`] in one transaction: the encounter, the person it names and the
/// link commit together, with the outbox event when the store has one (feature `people`).
///
/// # Errors
/// As [`crate::Capture::record`].
#[cfg(feature = "people")]
pub async fn record_pg(
    store_: &PgEncounterStore,
    req: crate::CaptureRequest,
    policy: &mbr_codes::ReadPolicy,
) -> Result<Recorded> {
    use crate::capture::Who;
    let crate::CaptureRequest {
        tenant,
        member,
        new,
        issuer,
        encounter,
        person,
        now,
    } = req;
    let e = crate::prepare(encounter, tenant, new.clone(), policy, member, now)?;
    let who = Who::new(&new, &e, issuer);
    let mut tx = store_.pool.begin().await.map_err(store)?;
    let mut rec = record_in(&mut tx, &e).await?;
    if !rec.again {
        let found = match who.code() {
            Some(code) => mbr_people::find_by_code_in(&mut tx, tenant, &code).await?,
            None => None,
        };
        let linked = if let Some(mut p) = found {
            if who.refresh(&mut p, now)? {
                mbr_people::update_in(&mut tx, &p).await?;
            }
            Some(p.id)
        } else if let Some(p) = who.create(person, tenant, now)? {
            mbr_people::insert_in(&mut tx, &p).await?;
            Some(p.id)
        } else {
            None
        };
        if linked.is_some() {
            rec.encounter = relink_in(&mut tx, tenant, rec.encounter.id, linked, now).await?;
        }
    }
    store_
        .emit(&mut tx, recorded(&rec), rec.encounter.created_at)
        .await?;
    tx.commit().await.map_err(store)?;
    Ok(rec)
}
