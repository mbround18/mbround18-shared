use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use mbr_codes::CodeId;
use mbr_tenancy::PersonId;
use serde::{Deserialize, Serialize};

use crate::{FieldValue, PeopleError, Person, Result};

/// Why two people look like one (FR-203). Never names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum MergeReason {
    /// Both hold this code id.
    SharedCode(CodeId),
    /// Both have this normalised email.
    SharedEmail(String),
}

/// A suggestion for a member to confirm or dismiss. `keep` is the older person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MergeSuggestion {
    /// The person that stays.
    pub keep: PersonId,
    /// The person merged into `keep`.
    pub other: PersonId,
    /// The strong key they share.
    pub reason: MergeReason,
}

fn ordered(a: &Person, b: &Person) -> (PersonId, PersonId) {
    if (a.created_at, a.id) <= (b.created_at, b.id) {
        (a.id, b.id)
    } else {
        (b.id, a.id)
    }
}

/// Strong-key matches (shared code id, shared normalised email) between people of one tenant,
/// minus dismissed pairs (either order). One suggestion per pair, code ids first; sorted.
#[must_use]
pub fn suggest_merges(
    people: &[Person],
    dismissed: &[(PersonId, PersonId)],
) -> Vec<MergeSuggestion> {
    let mut by_code: HashMap<&CodeId, Vec<&Person>> = HashMap::new();
    let mut by_email: HashMap<String, Vec<&Person>> = HashMap::new();
    for p in people {
        for c in &p.code_ids {
            by_code.entry(c).or_default().push(p);
        }
        if let Some(e) = p.strong_email() {
            by_email.entry(e).or_default().push(p);
        }
    }
    let groups = by_code
        .into_iter()
        .map(|(c, g)| (MergeReason::SharedCode(c.clone()), g))
        .chain(
            by_email
                .into_iter()
                .map(|(e, g)| (MergeReason::SharedEmail(e), g)),
        );
    let mut out: BTreeMap<(PersonId, PersonId), MergeReason> = BTreeMap::new();
    for (reason, group) in groups {
        for (i, a) in group.iter().enumerate() {
            for b in &group[i + 1..] {
                if a.tenant != b.tenant || a.id == b.id {
                    continue;
                }
                let pair = ordered(a, b);
                if dismissed
                    .iter()
                    .any(|&(x, y)| (x, y) == pair || (y, x) == pair)
                {
                    continue;
                }
                let entry = out.entry(pair).or_insert_with(|| reason.clone());
                if matches!(reason, MergeReason::SharedCode(_))
                    && matches!(entry, MergeReason::SharedEmail(_))
                {
                    *entry = reason.clone();
                }
            }
        }
    }
    out.into_iter()
        .map(|((keep, other), reason)| MergeSuggestion {
            keep,
            other,
            reason,
        })
        .collect()
}

/// FR-202 between two values: typed beats machine; among equals the earlier one.
fn pick(a: Option<FieldValue>, b: Option<FieldValue>) -> Option<FieldValue> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let rank = |v: &FieldValue| (!v.source.is_typed(), v.set_at);
            Some(if rank(&b) < rank(&a) { b } else { a })
        }
        (a, b) => a.or(b),
    }
}

/// Merge `other` into `keep` after a member confirmed it (FR-203). Per field the FR-202 value
/// wins; code ids are united; `other`'s id (and its aliases) become aliases of `keep`.
///
/// # Errors
/// `TenantMismatch` when they are in different tenants; `Invalid` when they are the same.
pub fn merge(keep: Person, other: Person, now: DateTime<Utc>) -> Result<Person> {
    if keep.tenant != other.tenant {
        return Err(PeopleError::TenantMismatch);
    }
    if keep.id == other.id {
        return Err(PeopleError::Invalid {
            field: "other",
            reason: "cannot merge a person into itself".into(),
        });
    }
    let mut out = Person {
        id: keep.id,
        tenant: keep.tenant,
        name: pick(keep.name, other.name),
        organization: pick(keep.organization, other.organization),
        email: pick(keep.email, other.email),
        phone: pick(keep.phone, other.phone),
        code_ids: keep.code_ids,
        aliases: keep.aliases,
        created_at: keep.created_at.min(other.created_at),
        updated_at: now,
    };
    for c in other.code_ids {
        out.add_code(c);
    }
    for a in std::iter::once(other.id).chain(other.aliases) {
        if !out.aliases.contains(&a) && a != out.id {
            out.aliases.push(a);
        }
    }
    Ok(out)
}
