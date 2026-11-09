//! [`Capture`] (feature `people`): record an encounter and link it to a person, creating the
//! person when no strong key matches (FR-306). The Postgres version, in one transaction, is
//! `record_pg`.

use chrono::{DateTime, Utc};
use mbr_codes::{CodeId, ReadPolicy, Reading};
use mbr_people::{Person, PersonInput, PersonStore, Source};
use mbr_tenancy::text::clean;
use mbr_tenancy::{EncounterId, MemberId, PersonId, TenantId};

use crate::{Encounter, EncounterStore, NewEncounter, Recorded, Result, prepare};

/// One capture: what the client sent plus the ids and time the edge chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    /// The tenant.
    pub tenant: TenantId,
    /// The member recording it.
    pub member: Option<MemberId>,
    /// The client's payload.
    pub new: NewEncounter,
    /// The context's code issuer (a gathering's `issuer`): with it, a reading's id is a
    /// strong key for the person.
    pub issuer: Option<String>,
    /// Id for the encounter if it is new.
    pub encounter: EncounterId,
    /// Id for the person if one is created.
    pub person: PersonId,
    /// The server's clock.
    pub now: DateTime<Utc>,
}

/// What a capture says about the person.
pub(crate) struct Who {
    typed: PersonInput,
    reading: Option<Reading>,
    issuer: Option<String>,
}

impl Who {
    pub(crate) fn new(new: &NewEncounter, e: &Encounter, issuer: Option<String>) -> Self {
        Self {
            typed: PersonInput {
                name: clean(new.name.as_deref()),
                organization: clean(new.organization.as_deref()),
                ..PersonInput::default()
            },
            reading: e.reading.clone(),
            issuer,
        }
    }

    /// The strong key, when the code has an id and the context an issuer.
    pub(crate) fn code(&self) -> Option<CodeId> {
        let id = self.reading.as_ref()?.id.as_deref()?;
        Some(CodeId::new(self.issuer.as_deref()?, id))
    }

    fn says_anything(&self) -> bool {
        self.typed != PersonInput::default() || self.reading.as_ref().is_some_and(|r| !r.is_empty())
    }

    /// A new person, or `None` when the capture names nobody.
    pub(crate) fn create(
        &self,
        id: PersonId,
        tenant: TenantId,
        now: DateTime<Utc>,
    ) -> Result<Option<Person>> {
        if !self.says_anything() {
            return Ok(None);
        }
        let reading = self.reading.as_ref().map(|r| (r, self.issuer.as_deref()));
        Ok(Some(Person::create(
            id,
            tenant,
            self.typed.clone(),
            reading,
            now,
        )?))
    }

    /// Bring a matched person up to date: typed values win, read values fill gaps. Returns
    /// whether anything changed.
    pub(crate) fn refresh(&self, p: &mut Person, now: DateTime<Utc>) -> Result<bool> {
        let before = p.clone();
        if let Some(r) = &self.reading {
            p.fill(r, &Source::Read(r.format), now);
        }
        if self.typed != PersonInput::default() {
            p.apply_typed(self.typed.clone(), now)?;
        }
        Ok(*p != before)
    }
}

/// Records encounters through any [`PersonStore`] and [`EncounterStore`].
///
/// The encounter is recorded first, so a repeat (`again`) touches no person. A new one is
/// linked to the person holding its code id, or to a new person built from the reading and the
/// typed values. With no transaction around the two stores, a crash in between leaves an
/// unlinked encounter; `record_pg` does both in one transaction.
#[derive(Debug, Clone)]
pub struct Capture<P, E> {
    people: P,
    encounters: E,
}

impl<P: PersonStore, E: EncounterStore> Capture<P, E> {
    /// Over the two stores.
    pub const fn new(people: P, encounters: E) -> Self {
        Self { people, encounters }
    }

    /// The person store.
    pub const fn people(&self) -> &P {
        &self.people
    }

    /// The encounter store.
    pub const fn encounters(&self) -> &E {
        &self.encounters
    }

    /// Validate, record and link. Emit `EncounterEvent::recorded(&result)` afterwards: it is
    /// `None` for a repeat.
    ///
    /// # Errors
    /// `Invalid` from the rules; `People` when creating or updating the person fails; store
    /// errors.
    pub async fn record(&self, req: CaptureRequest, policy: &ReadPolicy) -> Result<Recorded> {
        let CaptureRequest {
            tenant,
            member,
            new,
            issuer,
            encounter,
            person,
            now,
        } = req;
        let e = prepare(encounter, tenant, new.clone(), policy, member, now)?;
        let who = Who::new(&new, &e, issuer);
        let rec = self.encounters.record(e).await?;
        if rec.again {
            return Ok(rec);
        }
        let found = match who.code() {
            Some(code) => self.people.find_by_code(tenant, &code).await?,
            None => None,
        };
        let linked = if let Some(mut p) = found {
            if who.refresh(&mut p, now)? {
                self.people.update(p.clone()).await?;
            }
            Some(p.id)
        } else if let Some(p) = who.create(person, tenant, now)? {
            let id = p.id;
            self.people.insert(p).await?;
            Some(id)
        } else {
            None
        };
        let Some(linked) = linked else {
            return Ok(rec);
        };
        let encounter = self
            .encounters
            .relink(tenant, rec.encounter.id, Some(linked), now)
            .await?;
        Ok(Recorded {
            encounter,
            again: false,
        })
    }
}
