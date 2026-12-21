//! `PgGrantStore` (feature `server`): the `mbr-auth-server` `GrantStore` on Postgres.
//!
//! Takes and rotations are single conditional `UPDATE`s, so two racing callers see exactly one
//! winner under the default isolation level.

use std::fmt;
use std::time::{Duration, SystemTime};

use mbr_auth_core::{StoreError, TokenHash};
use mbr_auth_server::{
    AuthorizationRequest, Client, ClientKind, Code, CodeTake, EndReason, Grant, GrantStore,
    GrantSummary, Rotation, ScopeSet, SweepPolicy, SweepReport, TokenKind, TokenRecord,
};
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::PgPool;
use sqlx::types::Json;
use sqlx::{FromRow, Postgres, Transaction};
use time::OffsetDateTime;
use url::Url;

use crate::error::{corrupt, map};
use crate::time::{from_db, opt_from_db, opt_to_db, to_db};

/// The history table for the server migrations, apart from the main set's.
pub const SERVER_MIGRATIONS_TABLE: &str = "_sqlx_migrations_authz";

/// The `GrantStore` on a Postgres pool (it may share the pool with `PgAuthStore`).
#[derive(Clone)]
pub struct PgGrantStore {
    pool: PgPool,
}

impl fmt::Debug for PgGrantStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgGrantStore").finish_non_exhaustive()
    }
}

fn migrator() -> Migrator {
    let mut m = sqlx::migrate!("./migrations/server");
    m.dangerous_set_table_name(SERVER_MIGRATIONS_TABLE);
    m
}

impl PgGrantStore {
    /// Wrap a pool. Nothing is migrated: call [`Self::migrate`].
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Create or update the `authz_*` tables (idempotent), tracked in
    /// [`SERVER_MIGRATIONS_TABLE`].
    ///
    /// # Errors
    /// A migration fails or the recorded history disagrees with the embedded set.
    pub async fn migrate(&self) -> Result<(), MigrateError> {
        migrator().run(&self.pool).await
    }

    /// The pool.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }
}

fn json_err(e: serde_json::Error) -> StoreError {
    StoreError::serialization(e)
}

fn url(text: &str) -> Result<Url, StoreError> {
    Url::parse(text).map_err(|_| corrupt(format!("stored URL does not parse: {text}")))
}

fn hash(text: &str) -> Result<TokenHash, StoreError> {
    text.parse::<TokenHash>().map_err(StoreError::serialization)
}

const fn kind_str(k: ClientKind) -> &'static str {
    k.as_str()
}

fn scopes(list: Vec<String>) -> ScopeSet {
    list.into_iter().collect()
}

fn scope_vec(set: &ScopeSet) -> Vec<String> {
    set.iter().map(str::to_owned).collect()
}

#[derive(FromRow)]
struct ClientRow {
    id: String,
    name: String,
    redirect_uris: Vec<String>,
    kind: String,
    created_at: OffsetDateTime,
}

impl TryFrom<ClientRow> for Client {
    type Error = StoreError;

    fn try_from(r: ClientRow) -> Result<Self, StoreError> {
        Ok(Self {
            id: r.id,
            name: r.name,
            redirect_uris: r
                .redirect_uris
                .iter()
                .map(|u| url(u))
                .collect::<Result<_, _>>()?,
            kind: match r.kind.as_str() {
                "dynamic" => ClientKind::Dynamic,
                "metadata_document" => ClientKind::MetadataDocument,
                other => return Err(corrupt(format!("unknown client kind {other}"))),
            },
            created_at: from_db(r.created_at),
        })
    }
}

const GRANT_COLUMNS: &str = "id, subject, client_id, scopes, resource, extra, created_at, last_used_at, ended_at, end_reason";

#[derive(FromRow)]
struct GrantRow {
    id: String,
    subject: String,
    client_id: String,
    scopes: Vec<String>,
    resource: String,
    extra: Json<serde_json::Value>,
    created_at: OffsetDateTime,
    last_used_at: OffsetDateTime,
    ended_at: Option<OffsetDateTime>,
    end_reason: Option<String>,
}

impl TryFrom<GrantRow> for Grant {
    type Error = StoreError;

    fn try_from(r: GrantRow) -> Result<Self, StoreError> {
        Ok(Self {
            id: r.id,
            subject: r.subject,
            client_id: r.client_id,
            scopes: scopes(r.scopes),
            resource: url(&r.resource)?,
            extra: r.extra.0,
            created_at: from_db(r.created_at),
            last_used_at: from_db(r.last_used_at),
            ended_at: opt_from_db(r.ended_at),
            end_reason: r
                .end_reason
                .map(|s| {
                    EndReason::parse(&s).ok_or_else(|| corrupt(format!("unknown end reason {s}")))
                })
                .transpose()?,
        })
    }
}

#[derive(FromRow)]
struct TokenRow {
    hash: String,
    kind: String,
    grant_id: String,
    scopes: Vec<String>,
    expires_at: Option<OffsetDateTime>,
    rotated_at: Option<OffsetDateTime>,
}

impl TryFrom<TokenRow> for TokenRecord {
    type Error = StoreError;

    fn try_from(r: TokenRow) -> Result<Self, StoreError> {
        Ok(Self {
            hash: hash(&r.hash)?,
            kind: match r.kind.as_str() {
                "access" => TokenKind::Access,
                "refresh" => TokenKind::Refresh,
                other => return Err(corrupt(format!("unknown token kind {other}"))),
            },
            grant_id: r.grant_id,
            scopes: scopes(r.scopes),
            expires_at: opt_from_db(r.expires_at),
            rotated_at: opt_from_db(r.rotated_at),
        })
    }
}

async fn insert_token(
    tx: &mut Transaction<'_, Postgres>,
    t: &TokenRecord,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO authz_tokens (hash, kind, grant_id, scopes, expires_at, rotated_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(t.hash.as_str())
    .bind(t.kind.as_str())
    .bind(&t.grant_id)
    .bind(scope_vec(&t.scopes))
    .bind(opt_to_db(t.expires_at))
    .bind(opt_to_db(t.rotated_at))
    .execute(&mut **tx)
    .await
    .map_err(map)?;
    Ok(())
}

async fn grant_in(
    tx: &mut Transaction<'_, Postgres>,
    id: &str,
) -> Result<Option<Grant>, StoreError> {
    sqlx::query_as::<_, GrantRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {GRANT_COLUMNS} FROM authz_grants WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map)?
    .map(Grant::try_from)
    .transpose()
}

fn before(now: SystemTime, d: Duration) -> OffsetDateTime {
    to_db(now.checked_sub(d).unwrap_or(SystemTime::UNIX_EPOCH))
}

impl GrantStore for PgGrantStore {
    async fn put_client(&self, c: &Client) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO authz_clients (id, name, redirect_uris, kind, created_at) VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, redirect_uris = EXCLUDED.redirect_uris, \
             kind = EXCLUDED.kind",
        )
        .bind(&c.id)
        .bind(&c.name)
        .bind(c.redirect_uris.iter().map(Url::to_string).collect::<Vec<_>>())
        .bind(kind_str(c.kind))
        .bind(to_db(c.created_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn client(&self, id: &str) -> Result<Option<Client>, StoreError> {
        sqlx::query_as::<_, ClientRow>(
            "SELECT id, name, redirect_uris, kind, created_at FROM authz_clients WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(Client::try_from)
        .transpose()
    }

    async fn put_request(&self, r: &AuthorizationRequest) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO authz_requests (id, client_id, data, expires_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(&r.id)
        .bind(&r.client_id)
        .bind(Json(serde_json::to_value(r).map_err(json_err)?))
        .bind(to_db(r.expires_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn peek_request(&self, id: &str) -> Result<Option<AuthorizationRequest>, StoreError> {
        let row: Option<(Json<serde_json::Value>,)> =
            sqlx::query_as("SELECT data FROM authz_requests WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        row.map(|(d,)| serde_json::from_value(d.0).map_err(json_err))
            .transpose()
    }

    async fn take_request(&self, id: &str) -> Result<Option<AuthorizationRequest>, StoreError> {
        let row: Option<(Json<serde_json::Value>,)> =
            sqlx::query_as("DELETE FROM authz_requests WHERE id = $1 RETURNING data")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        row.map(|(d,)| serde_json::from_value(d.0).map_err(json_err))
            .transpose()
    }

    async fn create_grant(&self, g: &Grant, c: &Code) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO authz_grants ({GRANT_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"
        )))
        .bind(&g.id)
        .bind(&g.subject)
        .bind(&g.client_id)
        .bind(scope_vec(&g.scopes))
        .bind(g.resource.as_str())
        .bind(Json(&g.extra))
        .bind(to_db(g.created_at))
        .bind(to_db(g.last_used_at))
        .bind(opt_to_db(g.ended_at))
        .bind(g.end_reason.map(EndReason::as_str))
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        sqlx::query(
            "INSERT INTO authz_codes (hash, grant_id, data, expires_at, consumed_at) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(c.hash.as_str())
        .bind(&c.grant_id)
        .bind(Json(serde_json::to_value(c).map_err(json_err)?))
        .bind(to_db(c.expires_at))
        .bind(opt_to_db(c.consumed_at))
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn take_code(&self, h: &TokenHash, now: SystemTime) -> Result<CodeTake, StoreError> {
        let fresh: Option<(Json<serde_json::Value>,)> = sqlx::query_as(
            "UPDATE authz_codes SET consumed_at = $2 WHERE hash = $1 AND consumed_at IS NULL RETURNING data",
        )
        .bind(h.as_str())
        .bind(to_db(now))
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        if let Some((data,)) = fresh {
            let mut code: Code = serde_json::from_value(data.0).map_err(json_err)?;
            code.consumed_at = Some(now);
            return Ok(CodeTake::Fresh(Box::new(code)));
        }
        let used: Option<(String,)> =
            sqlx::query_as("SELECT grant_id FROM authz_codes WHERE hash = $1")
                .bind(h.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        Ok(
            used.map_or(CodeTake::Unknown, |(grant_id,)| CodeTake::Consumed {
                grant_id,
            }),
        )
    }

    async fn issue(&self, access: &TokenRecord, refresh: &TokenRecord) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        insert_token(&mut tx, access).await?;
        insert_token(&mut tx, refresh).await?;
        tx.commit().await.map_err(map)
    }

    async fn rotate_refresh(
        &self,
        old: &TokenHash,
        access: &TokenRecord,
        refresh: &TokenRecord,
        narrow: Option<&ScopeSet>,
        now: SystemTime,
    ) -> Result<Rotation, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        let won: Option<(String,)> = sqlx::query_as(
            "UPDATE authz_tokens t SET rotated_at = $2 FROM authz_grants g \
             WHERE t.hash = $1 AND t.kind = 'refresh' AND t.rotated_at IS NULL \
             AND g.id = t.grant_id AND g.ended_at IS NULL RETURNING t.grant_id",
        )
        .bind(old.as_str())
        .bind(to_db(now))
        .fetch_optional(&mut *tx)
        .await
        .map_err(map)?;
        let Some((grant_id,)) = won else {
            tx.rollback().await.map_err(map)?;
            let seen: Option<(String, String, Option<OffsetDateTime>)> = sqlx::query_as(
                "SELECT kind, grant_id, rotated_at FROM authz_tokens WHERE hash = $1",
            )
            .bind(old.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
            return Ok(match seen {
                Some((kind, grant_id, Some(_))) if kind == "refresh" => {
                    Rotation::Reused { grant_id }
                }
                _ => Rotation::Unknown,
            });
        };
        if let Some(set) = narrow {
            sqlx::query("UPDATE authz_grants SET scopes = $2 WHERE id = $1")
                .bind(&grant_id)
                .bind(scope_vec(set))
                .execute(&mut *tx)
                .await
                .map_err(map)?;
        }
        insert_token(&mut tx, access).await?;
        insert_token(&mut tx, refresh).await?;
        let grant = grant_in(&mut tx, &grant_id)
            .await?
            .ok_or_else(|| corrupt("rotated token's grant vanished"))?;
        tx.commit().await.map_err(map)?;
        Ok(Rotation::Rotated(Box::new(grant)))
    }

    async fn access(&self, h: &TokenHash) -> Result<Option<(TokenRecord, Grant)>, StoreError> {
        let Some(row) = sqlx::query_as::<_, TokenRow>(
            "SELECT hash, kind, grant_id, scopes, expires_at, rotated_at FROM authz_tokens \
             WHERE hash = $1 AND kind = 'access'",
        )
        .bind(h.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        else {
            return Ok(None);
        };
        let record = TokenRecord::try_from(row)?;
        Ok(self.grant(&record.grant_id).await?.map(|g| (record, g)))
    }

    async fn token_grant(&self, h: &TokenHash) -> Result<Option<String>, StoreError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT grant_id FROM authz_tokens WHERE hash = $1")
                .bind(h.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        Ok(row.map(|(g,)| g))
    }

    async fn grant(&self, id: &str) -> Result<Option<Grant>, StoreError> {
        sqlx::query_as::<_, GrantRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {GRANT_COLUMNS} FROM authz_grants WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(Grant::try_from)
        .transpose()
    }

    async fn active_grant_for(
        &self,
        subject: &str,
        client_id: &str,
        resource: &Url,
    ) -> Result<Option<Grant>, StoreError> {
        sqlx::query_as::<_, GrantRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {GRANT_COLUMNS} FROM authz_grants WHERE subject = $1 AND client_id = $2 \
             AND resource = $3 AND ended_at IS NULL ORDER BY created_at DESC LIMIT 1"
        )))
        .bind(subject)
        .bind(client_id)
        .bind(resource.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(Grant::try_from)
        .transpose()
    }

    async fn end_grant(
        &self,
        id: &str,
        reason: EndReason,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE authz_grants SET ended_at = $2, end_reason = $3 WHERE id = $1 AND ended_at IS NULL")
            .bind(id)
            .bind(to_db(at))
            .bind(reason.as_str())
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }

    async fn touch_grant(&self, id: &str, at: SystemTime) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE authz_grants SET last_used_at = GREATEST(last_used_at, $2) WHERE id = $1",
        )
        .bind(id)
        .bind(to_db(at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn grants_for(&self, subject: &str) -> Result<Vec<GrantSummary>, StoreError> {
        #[derive(FromRow)]
        struct Row {
            #[sqlx(flatten)]
            grant: GrantRow,
            client_name: Option<String>,
        }
        let rows = sqlx::query_as::<_, Row>(
            "SELECT g.id, g.subject, g.client_id, g.scopes, g.resource, g.extra, g.created_at, \
             g.last_used_at, g.ended_at, g.end_reason, c.name AS client_name \
             FROM authz_grants g LEFT JOIN authz_clients c ON c.id = g.client_id \
             WHERE g.subject = $1 AND g.ended_at IS NULL ORDER BY g.created_at DESC, g.id",
        )
        .bind(subject)
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        rows.into_iter()
            .map(|r| {
                let name = r.client_name;
                let g = Grant::try_from(r.grant)?;
                Ok(GrantSummary {
                    client_name: name.unwrap_or_else(|| g.client_id.clone()),
                    grant_id: g.id,
                    client_id: g.client_id,
                    scopes: g.scopes,
                    resource: g.resource,
                    created_at: g.created_at,
                    last_used_at: g.last_used_at,
                })
            })
            .collect()
    }

    async fn sweep(&self, now: SystemTime, p: &SweepPolicy) -> Result<SweepReport, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        let at = to_db(now);
        let mut exec =
            async |sql: &'static str, binds: &[OffsetDateTime]| -> Result<u64, StoreError> {
                let mut q = sqlx::query(sql);
                for b in binds {
                    q = q.bind(*b);
                }
                Ok(q.execute(&mut *tx).await.map_err(map)?.rows_affected())
            };
        let requests = exec("DELETE FROM authz_requests WHERE expires_at <= $1", &[at]).await?;
        let codes = exec("DELETE FROM authz_codes WHERE expires_at <= $1", &[at]).await?;
        let tokens = exec(
            "DELETE FROM authz_tokens WHERE kind = 'access' AND expires_at <= $1",
            &[at],
        )
        .await?;
        let mut grants_ended = 0;
        if let Some(max) = p.max_lifetime {
            grants_ended += exec(
                "UPDATE authz_grants SET ended_at = $1, end_reason = 'max_lifetime' \
                 WHERE ended_at IS NULL AND created_at < $2",
                &[at, before(now, max)],
            )
            .await?;
        }
        grants_ended += exec(
            "UPDATE authz_grants SET ended_at = $1, end_reason = 'idle' \
             WHERE ended_at IS NULL AND last_used_at < $2",
            &[at, before(now, p.idle_limit)],
        )
        .await?;
        let keep = before(now, p.keep_ended);
        exec(
            "DELETE FROM authz_tokens WHERE grant_id IN (SELECT id FROM authz_grants WHERE ended_at < $1)",
            &[keep],
        )
        .await?;
        exec(
            "DELETE FROM authz_codes WHERE grant_id IN (SELECT id FROM authz_grants WHERE ended_at < $1)",
            &[keep],
        )
        .await?;
        let grants_deleted = exec("DELETE FROM authz_grants WHERE ended_at < $1", &[keep]).await?;
        let clients = exec(
            "DELETE FROM authz_clients c WHERE c.kind = 'dynamic' AND c.created_at < $1 \
             AND NOT EXISTS (SELECT 1 FROM authz_grants g WHERE g.client_id = c.id) \
             AND NOT EXISTS (SELECT 1 FROM authz_requests r WHERE r.client_id = c.id)",
            &[before(now, p.unused_client_after)],
        )
        .await?;
        drop(exec);
        tx.commit().await.map_err(map)?;
        Ok(SweepReport {
            requests,
            codes,
            tokens,
            grants_ended,
            grants_deleted,
            clients,
        })
    }
}

impl mbr_health::HealthCheck for PgGrantStore {
    fn name(&self) -> &'static str {
        "auth-store-postgres-grants"
    }

    async fn check(&self) -> mbr_health::Status {
        match sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.pool)
            .await
        {
            Ok(_) => mbr_health::Status::Up,
            Err(e) => {
                tracing::warn!(target: "mbr_auth", error = %e, "postgres health probe failed");
                mbr_health::Status::down("postgres unreachable")
            }
        }
    }
}
