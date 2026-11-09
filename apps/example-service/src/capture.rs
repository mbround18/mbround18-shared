//! `/api/capture/*`: the encounter-capture demo (spec 015, contracts/capture-http.md).
//!
//! Demo wiring only: products live in their own repos. Everything is in memory, for one demo
//! tenant and one always-open gathering (`SEMA 2026`, `America/Los_Angeles`, issuer
//! `sema2026`). `POST` and `PUT` run behind [`IdempotencyLayer`], so the outbox's
//! `Idempotency-Key` (the FR-305 key from `encounterKey`) replays a lost response instead of
//! recording twice; the store's own `(tenant, context, raw)` key catches the rest.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, put},
};
use chrono::{DateTime, NaiveDate, Utc};
use mbr_annotations::{AnnotationStore, Annotations, AnnotationsError, MemAnnotationStore, TagSet};
use mbr_encounters::{
    Capture, CaptureRequest, Encounter, EncounterMetrics, EncounterStore, EncountersError,
    MemEncounterStore, NewEncounter, Window,
};
use mbr_errors::ApiError;
use mbr_export::{Column, csv};
use mbr_gatherings::{Gathering, GatheringStore, Interval, MemGatheringStore, OpeningHours};
use mbr_idempotency::{IdempotencyLayer, MemIdempotencyStore};
use mbr_metrics_text::Registry;
use mbr_people::{MemPersonStore, Person, PersonStore};
use mbr_tenancy::{ContextRef, EncounterId, GatheringId, PersonId, SubjectRef, TenantId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The demo tenant.
pub const TENANT: TenantId = TenantId(Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0015));
/// The demo gathering.
pub const GATHERING: GatheringId =
    GatheringId(Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_2026));
/// The demo gathering's badge issuer: its badges link to one person per badge id.
pub const ISSUER: &str = "sema2026";
/// The demo tag set for encounters.
pub const TAGS: [&str; 5] = ["hot", "samples", "collab", "shoot", "quote"];

type People = Arc<MemPersonStore>;
type Encounters = Arc<MemEncounterStore>;

/// Shared state for the capture routes.
pub struct CaptureState {
    capture: Capture<People, Encounters>,
    gatherings: MemGatheringStore,
    annotations: MemAnnotationStore,
    tags: TagSet,
    metrics: EncounterMetrics,
    registry: Registry,
}

/// The capture routes over fresh in-memory stores, and `GET /metrics` with
/// `encounters_recorded_total{how}`.
///
/// # Panics
/// Never in practice: the demo gathering, tag set and metric names are constants that pass
/// their own validation.
pub fn routes() -> Router {
    // The in-memory stores never wait, so their futures complete on the first poll.
    #[allow(clippy::expect_used)]
    let state =
        Arc::new(futures::executor::block_on(demo_state()).expect("demo capture state is valid"));
    Router::new()
        .route("/api/capture/encounters", get(list).post(record))
        .route("/api/capture/encounters/{id}/annotations", put(annotate))
        .route("/api/capture/export.csv", get(export_csv))
        .route("/api/capture/now", get(now))
        .route("/api/capture/tags", get(tags))
        .route("/metrics", get(metrics))
        .layer(IdempotencyLayer::new(MemIdempotencyStore::default()))
        .with_state(state)
}

async fn demo_state() -> Result<CaptureState, Box<dyn std::error::Error + Send + Sync>> {
    let day = |y, m, d| {
        NaiveDate::from_ymd_opt(y, m, d)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .ok_or("bad demo date")
    };
    let always = OpeningHours::new(vec![Interval::new(day(2000, 1, 1)?, day(2100, 1, 1)?)?])?;
    let mut gathering = Gathering::new(
        GATHERING,
        TENANT,
        "SEMA 2026",
        "America/Los_Angeles",
        always,
    )?;
    gathering.issuer = Some(ISSUER.to_owned());
    let gatherings = MemGatheringStore::default();
    gatherings.put_gathering(gathering).await?;
    let tags = TagSet::new(TENANT, "encounter", TAGS)?;
    let annotations = MemAnnotationStore::default();
    annotations.put_tag_set(tags.clone()).await?;
    let registry = Registry::new();
    let metrics = EncounterMetrics::register(&registry)?;
    Ok(CaptureState {
        capture: Capture::new(Arc::default(), Arc::default()),
        gatherings,
        annotations,
        tags,
        metrics,
        registry,
    })
}

type Shared = Arc<CaptureState>;

/// `POST /api/capture/encounters` body: FR-306's payload, `context` optional.
#[derive(Debug, Deserialize)]
pub struct CaptureBody {
    /// Defaults to the demo gathering.
    #[serde(default)]
    pub context: Option<ContextRef>,
    /// The scanned value.
    #[serde(default)]
    pub raw: Option<String>,
    /// A typed name.
    #[serde(default)]
    pub name: Option<String>,
    /// A typed organisation.
    #[serde(default)]
    pub organization: Option<String>,
    /// The client's clock; clamped to the server's (FR-304).
    pub occurred_at: DateTime<Utc>,
    /// When it ended.
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
}

/// One encounter with what is linked to it.
#[derive(Debug, Serialize)]
pub struct Captured {
    /// The encounter.
    pub encounter: Encounter,
    /// Its person, when linked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<Person>,
    /// `true` when the natural key was already recorded (`POST` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<bool>,
    /// Tags, note and follow-up (`GET` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Annotations>,
}

fn demo_context() -> ContextRef {
    ContextRef::gathering(GATHERING)
}

fn encounter_error(e: EncountersError) -> ApiError {
    match e {
        EncountersError::Invalid { field, reason } => {
            ApiError::unprocessable(mbr_encounters::codes::INVALID, format!("{field}: {reason}"))
        }
        EncountersError::NotFound(what) => ApiError::not_found("not-found", what),
        other => ApiError::internal(other),
    }
}

fn annotation_error(e: AnnotationsError) -> ApiError {
    match e {
        AnnotationsError::Invalid { field, reason } => ApiError::unprocessable(
            mbr_annotations::codes::INVALID,
            format!("{field}: {reason}"),
        ),
        AnnotationsError::UnknownTag(tag) => ApiError::unprocessable(
            mbr_annotations::codes::UNKNOWN_TAG,
            format!("unknown tag: {tag}"),
        ),
        other => ApiError::internal(other),
    }
}

async fn person(state: &CaptureState, id: Option<PersonId>) -> Result<Option<Person>, ApiError> {
    let Some(id) = id else { return Ok(None) };
    state
        .capture
        .people()
        .get(TENANT, id)
        .await
        .map_err(ApiError::internal)
}

async fn record(
    State(state): State<Shared>,
    Json(body): Json<CaptureBody>,
) -> Result<(StatusCode, Json<Captured>), ApiError> {
    let gathering = gathering(&state).await?;
    let mut new = NewEncounter::new(body.context.unwrap_or_else(demo_context), body.occurred_at);
    new.raw = body.raw;
    new.name = body.name;
    new.organization = body.organization;
    new.ended_at = body.ended_at;
    let req = CaptureRequest {
        tenant: TENANT,
        member: None,
        new,
        issuer: gathering.issuer.clone(),
        encounter: EncounterId(Uuid::now_v7()),
        person: PersonId(Uuid::now_v7()),
        now: Utc::now(),
    };
    let recorded = state
        .capture
        .record(req, &gathering.read_policy)
        .await
        .map_err(encounter_error)?;
    state.metrics.observe(&recorded);
    let status = if recorded.again {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let person = person(&state, recorded.encounter.person).await?;
    Ok((
        status,
        Json(Captured {
            encounter: recorded.encounter,
            person,
            again: Some(recorded.again),
            annotations: None,
        }),
    ))
}

async fn gathering(state: &CaptureState) -> Result<Gathering, ApiError> {
    let all = state
        .gatherings
        .gatherings(TENANT)
        .await
        .map_err(ApiError::internal)?;
    all.into_iter()
        .find(|g| g.id == GATHERING)
        .ok_or_else(|| ApiError::not_found("not-found", "the demo gathering is missing"))
}

fn subject(id: EncounterId) -> Result<SubjectRef, ApiError> {
    SubjectRef::new("encounter", id.0.to_string()).map_err(ApiError::internal)
}

async fn captured(state: &CaptureState) -> Result<Vec<Captured>, ApiError> {
    let mut encounters = state
        .capture
        .encounters()
        .by_context(TENANT, &demo_context(), Window::default())
        .await
        .map_err(encounter_error)?;
    encounters.reverse();
    let mut out = Vec::with_capacity(encounters.len());
    for encounter in encounters {
        let subject = subject(encounter.id)?;
        let annotations = state
            .annotations
            .get(TENANT, &subject)
            .await
            .map_err(annotation_error)?
            .unwrap_or_else(|| Annotations::new(subject));
        out.push(Captured {
            person: person(state, encounter.person).await?,
            again: None,
            annotations: Some(annotations),
            encounter,
        });
    }
    Ok(out)
}

async fn list(State(state): State<Shared>) -> Result<Json<Vec<Captured>>, ApiError> {
    captured(&state).await.map(Json)
}

/// `PUT /api/capture/encounters/{id}/annotations` body; absent fields are left as they are.
#[derive(Debug, Deserialize)]
pub struct AnnotateBody {
    /// The full tag list, from the tag set.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// The note; an empty string clears it.
    #[serde(default)]
    pub note: Option<String>,
    /// Mark the follow-up done, or reopen it.
    #[serde(default)]
    pub done: Option<bool>,
}

async fn annotate(
    State(state): State<Shared>,
    Path(id): Path<Uuid>,
    Json(body): Json<AnnotateBody>,
) -> Result<Json<Annotations>, ApiError> {
    let id = EncounterId(id);
    state
        .capture
        .encounters()
        .get(TENANT, id)
        .await
        .map_err(encounter_error)?
        .ok_or_else(|| ApiError::not_found("not-found", "no such encounter"))?;
    let subject = subject(id)?;
    let mut a = state
        .annotations
        .get(TENANT, &subject)
        .await
        .map_err(annotation_error)?
        .unwrap_or_else(|| Annotations::new(subject));
    let now = Utc::now();
    if let Some(tags) = body.tags {
        a.set_tags(&state.tags, &tags).map_err(annotation_error)?;
    }
    if let Some(note) = body.note {
        a.set_note(Some(note).filter(|n| !n.trim().is_empty()))
            .map_err(annotation_error)?;
    }
    match body.done {
        Some(true) => a.mark_done(now),
        Some(false) => a.reopen(),
        None => {}
    }
    state
        .annotations
        .put(TENANT, a.clone(), now)
        .await
        .map_err(annotation_error)?;
    Ok(Json(a))
}

/// One CSV line (contracts/csv.md, lead column spec).
struct Lead {
    met_at: String,
    name: String,
    company: String,
    email: String,
    phone: String,
    badge: String,
    follow: String,
    note: String,
    done: bool,
}

impl Lead {
    fn new(c: &Captured, g: &Gathering) -> Self {
        let field = |p: Option<&mbr_people::FieldValue>, r: Option<&String>| {
            p.map(|f| f.value.clone())
                .or_else(|| r.cloned())
                .unwrap_or_default()
        };
        let reading = c.encounter.reading.as_ref();
        let person = c.person.as_ref();
        let a = c.annotations.as_ref();
        Self {
            met_at: mbr_gatherings::format_local(c.encounter.occurred_at, g.tz),
            name: field(
                person.and_then(|p| p.name.as_ref()),
                reading.and_then(|r| r.name.as_ref()),
            ),
            company: field(
                person.and_then(|p| p.organization.as_ref()),
                reading.and_then(|r| r.organization.as_ref()),
            ),
            email: field(
                person.and_then(|p| p.email.as_ref()),
                reading.and_then(|r| r.email.as_ref()),
            ),
            phone: field(
                person.and_then(|p| p.phone.as_ref()),
                reading.and_then(|r| r.phone.as_ref()),
            ),
            badge: reading.and_then(|r| r.id.clone()).unwrap_or_default(),
            follow: a.map(|a| a.tags.join(" ")).unwrap_or_default(),
            note: a.and_then(|a| a.note.clone()).unwrap_or_default(),
            done: a.is_some_and(|a| a.follow_up.done_at.is_some()),
        }
    }
}

async fn export_csv(State(state): State<Shared>) -> Result<impl IntoResponse, ApiError> {
    let g = gathering(&state).await?;
    let mut rows: Vec<Lead> = captured(&state)
        .await?
        .iter()
        .map(|c| Lead::new(c, &g))
        .collect();
    rows.reverse();
    let columns = [
        Column::new("met_at", |l: &Lead| l.met_at.clone()),
        Column::new("name", |l: &Lead| l.name.clone()),
        Column::new("company", |l: &Lead| l.company.clone()),
        Column::new("email", |l: &Lead| l.email.clone()),
        Column::new("phone", |l: &Lead| l.phone.clone()),
        Column::new("badge", |l: &Lead| l.badge.clone()),
        Column::new("follow", |l: &Lead| l.follow.clone()),
        Column::new("note", |l: &Lead| l.note.clone()),
        Column::new(
            "done",
            |l: &Lead| if l.done { "yes".into() } else { String::new() },
        ),
    ];
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"leads.csv\"",
            ),
        ],
        csv::write(&columns, &rows),
    ))
}

/// `GET /api/capture/now`.
#[derive(Debug, Serialize)]
pub struct Now {
    /// The one gathering open now, if exactly one is.
    pub gathering: Option<Gathering>,
}

async fn now(State(state): State<Shared>) -> Result<Json<Now>, ApiError> {
    let all = state
        .gatherings
        .gatherings(TENANT)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Now {
        gathering: mbr_gatherings::select_now(&all, Utc::now()).cloned(),
    }))
}

async fn tags(State(state): State<Shared>) -> Json<Vec<String>> {
    Json(state.tags.tags.clone())
}

async fn metrics(State(state): State<Shared>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4")],
        state.registry.render(),
    )
}
