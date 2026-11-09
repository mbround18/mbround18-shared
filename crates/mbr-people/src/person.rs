use chrono::{DateTime, Utc};
use mbr_codes::{CodeId, Format, Reading};
use mbr_tenancy::text::{check_cap, clean};
use mbr_tenancy::{PersonId, TenantId};
use serde::{Deserialize, Serialize};

use crate::Result;

/// Caps in characters (FR-201).
pub const NAME_MAX: usize = 200;
/// Organisation cap.
pub const ORGANIZATION_MAX: usize = 200;
/// Email cap.
pub const EMAIL_MAX: usize = 200;
/// Phone cap.
pub const PHONE_MAX: usize = 60;

/// Where a field's value came from (FR-201).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// A person typed or edited it. Only typed values overwrite.
    Typed,
    /// Read from a code of this format.
    Read(Format),
    /// From a `CodeResolver`, named here.
    Resolved(String),
}

impl Source {
    /// Machine values (read or resolved) only fill empty fields.
    #[must_use]
    pub const fn is_typed(&self) -> bool {
        matches!(self, Self::Typed)
    }
}

/// One field's value with its provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FieldValue {
    /// Whitespace-collapsed, within the field's cap.
    pub value: String,
    /// Where it came from.
    pub source: Source,
    /// When it was set.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub set_at: DateTime<Utc>,
}

/// Typed values. `None` leaves a field alone; a blank string clears it on edit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct PersonInput {
    /// Display name, at most 200 characters.
    pub name: Option<String>,
    /// Organisation, at most 200 characters.
    pub organization: Option<String>,
    /// Email, at most 200 characters.
    pub email: Option<String>,
    /// Phone, at most 60 characters.
    pub phone: Option<String>,
}

/// One cleaned, cap-checked typed field.
enum Edit {
    Keep,
    Clear,
    Set(String),
}

/// Cleaned and cap-checked typed values.
struct Checked([Edit; 4]);

const FIELDS: [(&str, usize); 4] = [
    ("name", NAME_MAX),
    ("organization", ORGANIZATION_MAX),
    ("email", EMAIL_MAX),
    ("phone", PHONE_MAX),
];

impl PersonInput {
    fn check(self) -> Result<Checked> {
        let raw = [self.name, self.organization, self.email, self.phone];
        let mut out = [Edit::Keep, Edit::Keep, Edit::Keep, Edit::Keep];
        for ((slot, (field, max)), value) in out.iter_mut().zip(FIELDS).zip(raw) {
            if let Some(v) = value {
                let v = clean(Some(&v));
                check_cap(field, v.as_deref(), max)?;
                *slot = v.map_or(Edit::Clear, Edit::Set);
            }
        }
        Ok(Checked(out))
    }
}

/// Someone met, with per-field provenance (FR-201, FR-202).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Person {
    /// Its id.
    pub id: PersonId,
    /// Its tenant.
    pub tenant: TenantId,
    /// Display name.
    pub name: Option<FieldValue>,
    /// Organisation.
    pub organization: Option<FieldValue>,
    /// Email.
    pub email: Option<FieldValue>,
    /// Phone.
    pub phone: Option<FieldValue>,
    /// Strong keys: codes that identify this person.
    pub code_ids: Vec<CodeId>,
    /// Ids merged into this person.
    pub aliases: Vec<PersonId>,
    /// Created.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub created_at: DateTime<Utc>,
    /// Last changed.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub updated_at: DateTime<Utc>,
}

fn machine(value: Option<&String>, max: usize) -> Option<String> {
    // Machine values over a cap are not stored (rejected, never truncated), but they do not fail
    // the capture they came with.
    clean(value.map(String::as_str)).filter(|v| v.chars().count() <= max)
}

impl Person {
    /// A new person: typed values beat the reading's (FR-202). With an issuer, the reading's
    /// `id` becomes a strong key.
    ///
    /// # Errors
    /// `Invalid` when a typed value is over its cap.
    pub fn create(
        id: PersonId,
        tenant: TenantId,
        typed: PersonInput,
        reading: Option<(&Reading, Option<&str>)>,
        now: DateTime<Utc>,
    ) -> Result<Self> {
        let checked = typed.check()?;
        let mut p = Self {
            id,
            tenant,
            name: None,
            organization: None,
            email: None,
            phone: None,
            code_ids: Vec::new(),
            aliases: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        p.set_typed(checked, now);
        if let Some((r, issuer)) = reading {
            p.fill(r, &Source::Read(r.format), now);
            if let (Some(issuer), Some(code)) = (issuer, r.id.as_deref()) {
                p.add_code(CodeId::new(issuer, code));
            }
        }
        p.updated_at = now;
        Ok(p)
    }

    const fn slots(&mut self) -> [&mut Option<FieldValue>; 4] {
        [
            &mut self.name,
            &mut self.organization,
            &mut self.email,
            &mut self.phone,
        ]
    }

    fn set_typed(&mut self, checked: Checked, now: DateTime<Utc>) -> bool {
        let mut changed = false;
        for (slot, value) in self.slots().into_iter().zip(checked.0) {
            match value {
                Edit::Keep => continue,
                Edit::Clear => *slot = None,
                Edit::Set(value) => {
                    *slot = Some(FieldValue {
                        value,
                        source: Source::Typed,
                        set_at: now,
                    });
                }
            }
            changed = true;
        }
        changed
    }

    /// A person's edit: overwrites the given fields; a blank value clears one. All or nothing.
    ///
    /// # Errors
    /// `Invalid` when a value is over its cap; nothing changes then.
    pub fn apply_typed(&mut self, edit: PersonInput, now: DateTime<Utc>) -> Result<()> {
        let checked = edit.check()?;
        if self.set_typed(checked, now) {
            self.updated_at = now;
        }
        Ok(())
    }

    /// Fill empty fields from a machine reading (read or resolved); never overwrites (FR-202).
    /// Returns whether anything changed.
    pub fn fill(&mut self, reading: &Reading, source: &Source, now: DateTime<Utc>) -> bool {
        let values = [
            &reading.name,
            &reading.organization,
            &reading.email,
            &reading.phone,
        ];
        let mut changed = false;
        for ((slot, value), (_, max)) in self.slots().into_iter().zip(values).zip(FIELDS) {
            if slot.is_none()
                && let Some(value) = machine(value.as_ref(), max)
            {
                *slot = Some(FieldValue {
                    value,
                    source: source.clone(),
                    set_at: now,
                });
                changed = true;
            }
        }
        if changed {
            self.updated_at = now;
        }
        changed
    }

    /// Add a strong key unless it is already there.
    pub fn add_code(&mut self, code: CodeId) {
        if !self.code_ids.contains(&code) {
            self.code_ids.push(code);
        }
    }

    /// The email as a strong key: trimmed and lowercased.
    #[must_use]
    pub fn strong_email(&self) -> Option<String> {
        self.email
            .as_ref()
            .map(|e| e.value.trim().to_lowercase())
            .filter(|e| !e.is_empty())
    }

    /// This id or one merged into it.
    #[must_use]
    pub fn answers_to(&self, id: PersonId) -> bool {
        self.id == id || self.aliases.contains(&id)
    }
}
