# Contract: Rust API

Names are binding for tasks and docs; signatures are abbreviated (`Result<T>` is the crate's own `Result`). Every crate: `#![forbid(unsafe_code)]`, a `#[non_exhaustive]` `Error`, `ts` and `wasm` features per the 012 convention, `graphql` on output types.

## mbr-tenancy

```rust
pub struct TenantId(pub Uuid);  // likewise MemberId, PersonId, EncounterId, GatheringId, PlaceId
pub struct ContextRef { pub kind: String, pub id: String }   // ContextRef::new(kind, id) -> Result<Self>
pub struct SubjectRef { pub kind: String, pub id: String }   // SubjectRef::new(kind, id) -> Result<Self>
pub enum Role { Viewer, Member, Owner }
pub enum Action { Read, Capture, Edit, BulkExport, BulkDelete, Admin }
pub fn authorize(role: Role, action: Action) -> Result<()>;  // Err(Error::Forbidden { role, action })
pub struct RetentionPolicy { pub months: Option<u16> }       // cutoff(now) -> Option<DateTime<Utc>>
pub trait PersonalData: Send + Sync {
    fn kind(&self) -> &'static str;
    fn export_person(&self, t: TenantId, p: PersonId) -> BoxFuture<'_, Result<Vec<serde_json::Value>>>;
    fn delete_person(&self, t: TenantId, p: PersonId) -> BoxFuture<'_, Result<u64>>;
    fn purge_before(&self, t: TenantId, cutoff: DateTime<Utc>) -> BoxFuture<'_, Result<u64>>;
}
pub struct Privacy { /* Vec<Arc<dyn PersonalData>> */ }       // builder().source(..).finish()
impl Privacy { export(role, t, p), delete(role, t, p), purge(role, t, &RetentionPolicy, now) }
pub trait TenantStore { put_tenant, tenant, put_member, member, members }  // MemTenantStore; PgTenantStore (postgres)
```

## mbr-codes

```rust
pub fn read(raw: &str) -> Reading;                          // infallible (FR-101)
pub fn read_with(raw: &str, policy: &ReadPolicy) -> Reading;
pub fn reread(raws: impl IntoIterator<Item = &str>, policy: &ReadPolicy) -> Vec<Reading>;
pub mod recognise { pub fn sema2026(&str) -> Option<Reading>; vcard; mecard; url }
pub struct ReadPolicy { pub recognisers: Vec<Format>, pub decode: bool }  // Default: sniff all, decode
pub struct CodeId { pub issuer: String, pub id: String }
pub trait CodeResolver: Send + Sync { fn resolve(&self, code: &CodeId) -> impl Future<Output = Result<Option<Reading>>> + Send; }
pub struct MemResolver;                                      // HashMap-backed fake
pub struct CodeMetrics;                                      // code_reads_total{format}
// wasm: read(raw) -> JsValue, readWith(raw, policy) -> JsValue
```

## mbr-people

```rust
impl Person {
    pub fn create(id, tenant, typed: PersonInput, reading: Option<(&Reading, Option<&str /*issuer*/>)>, now) -> Result<Person>;
    pub fn apply_typed(&mut self, edit: PersonInput, now) -> Result<()>;   // typed overwrites
    pub fn fill(&mut self, reading: &Reading, source: &Source, now) -> bool;  // empty fields only; over-cap machine values skipped
    pub fn strong_email(&self) -> Option<String>;
}
pub fn suggest_merges(people: &[Person], dismissed: &[(PersonId, PersonId)]) -> Vec<MergeSuggestion>;
pub fn merge(keep: Person, other: Person, now) -> Result<Person>;  // TenantMismatch across tenants
pub trait PersonStore { get, find_by_code, insert, update, list, merge, dismiss, dismissed }
pub struct MemPersonStore; pub struct PgPersonStore;   // postgres; also impl PersonalData
```

## mbr-encounters

```rust
impl NewEncounter { pub fn validate(&self) -> Result<()>; }           // FR-301/302
pub fn clamp(occurred_at, now) -> DateTime<Utc>;                      // FR-304
pub fn key(tenant, &NewEncounter, client_id: Uuid) -> EncounterKey;   // FR-305
pub fn prepare(id, tenant, new: NewEncounter, policy: &ReadPolicy, recorded_by, now) -> Result<Encounter>;
pub trait EncounterStore {
    fn record(&self, e: Encounter) -> impl Future<Output = Result<Recorded>> + Send;  // idempotent
    get, set_ended, by_person, by_member, by_context, relink
}                                                                      // also for Arc<S>
pub struct MemEncounterStore; pub struct PgEncounterStore;            // postgres; impl PersonalData
impl PgEncounterStore { new(pool); pool(); with_outbox() }             // with_outbox: feature `outbox`
pub async fn record_in(conn, &Encounter) -> Result<Recorded>; pub async fn relink_in(conn, tenant, id, person, now);
pub enum EncounterEvent { Recorded { encounter }, Updated { encounter } }  // `events`: impl Event
impl EncounterEvent { recorded(&Recorded) -> Option<Self>; envelope(self, at) -> Envelope<Self> }
pub struct CaptureRequest { tenant, member, new, issuer, encounter, person, now }  // `people`
impl<P: PersonStore, E: EncounterStore> Capture<P, E> { async fn record(&self, CaptureRequest, &ReadPolicy) -> Result<Recorded> }
#[cfg(all(feature = "people", feature = "postgres"))]
pub async fn record_pg(&PgEncounterStore, CaptureRequest, &ReadPolicy) -> Result<Recorded>; // one transaction, outbox when enabled
pub struct EncounterMetrics;                                           // encounters_recorded_total{how}, scan_to_saved_seconds
// wasm: encounterKey(tenant, kind, id, raw?, clientId) -> String; validateEncounter(json) -> Result
```

## mbr-gatherings

```rust
impl Gathering { pub fn new(id, tenant, name, tz: &str, hours, ...) -> Result<Self>; pub fn is_open(&self, now) -> bool; pub fn local(&self, t) -> NaiveDateTime }
pub fn on_now<'a>(gs: &'a [Gathering], now) -> Vec<&'a Gathering>;
pub fn select_now(gs: &[Gathering], now) -> Option<&Gathering>;      // exactly one
pub fn format_local(t: DateTime<Utc>, tz: Tz) -> String;              // "YYYY-MM-DD HH:MM:SS"
pub trait GatheringStore { put_gathering, gatherings, put_place, places }
```

## mbr-annotations

```rust
impl TagSet { pub fn new(tenant, kind, tags) -> Result<Self>; pub fn normalise(&self, input: &[String]) -> Result<Vec<String>>; }
pub const LEAD_PRESET: [&str; 5] = ["hot", "samples", "collab", "shoot", "quote"];
impl Annotations { set_tags(&TagSet, &[String]), set_note(Option<String>), mark_done(now), reopen() }
pub trait AnnotationStore { tag_set, put_tag_set, get, put }
```

## mbr-export

```rust
pub mod csv { pub fn defuse(&str) -> Cow<str>; pub fn cell(&str) -> Cow<str>; pub fn write<R>(cols: &[Column<R>], rows: &[R]) -> String; }
pub struct Column<R> { pub header: &'static str, pub cell: fn(&R) -> String }
pub trait ExportSink<R>: Send + Sync { fn name(&self) -> &str; fn deliver(&self, r: &R) -> impl Future<Output = Result<()>> + Send; }
pub struct Sinks<R>;  // new(enabled), add(sink), dispatch(&R) -> Vec<Delivery>
pub struct MemSink<R>; // records deliveries; FailingSink for tests
```
