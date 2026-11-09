//! Tags, a note and a follow-up on any subject (spec 015, C5).
//!
//! Annotations attach to a [`SubjectRef`] (`kind`, `id`), so this crate never depends on the
//! crate that owns the subject (FR-501).
//!
//! - [`TagSet`]: a tenant's ordered tags for one subject kind; [`TagSet::normalise`] keeps set
//!   order, drops duplicates and rejects unknown tags (FR-502). [`LEAD_PRESET`] is the lead
//!   retrieval preset.
//! - [`Annotations`]: tags, a note of at most [`NOTE_MAX`] characters (FR-503) and a
//!   [`FollowUp`] whose first `done_at` sticks until it is reopened (FR-504).
//! - [`AnnotationStore`] with [`MemAnnotationStore`]; `PgAnnotationStore` behind `postgres`.
//!   Both implement `mbr_tenancy::PersonalData` for subjects of kind `person`.
//!
//! ```
//! use mbr_annotations::{LEAD_PRESET, TagSet};
//! use mbr_tenancy::TenantId;
//!
//! let set = TagSet::new(TenantId(uuid::Uuid::nil()), "encounter", LEAD_PRESET).unwrap();
//! let tags = set.normalise(&["samples".into(), "hot".into(), "hot".into()]).unwrap();
//! assert_eq!(tags, ["hot", "samples"]);
//! assert!(set.normalise(&["cold".into()]).is_err());
//! ```
#![forbid(unsafe_code)]

mod error;
mod store;
#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(feature = "postgres")]
mod pg;

use chrono::{DateTime, Utc};
use mbr_tenancy::{SubjectRef, TenantId};
use serde::{Deserialize, Serialize};

pub use error::{AnnotationsError, Result, codes};
pub use store::{AnnotationStore, MemAnnotationStore};

#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgAnnotationStore};

/// The lead retrieval tag preset, taken from offroad (FR-502). `shoot` reads "Shoot their build".
pub const LEAD_PRESET: [&str; 5] = ["hot", "samples", "collab", "shoot", "quote"];

/// The longest note, in characters after trimming (FR-503).
pub const NOTE_MAX: usize = 4000;

/// The `PersonalData` kind of annotation records.
pub const KIND: &str = "annotation";

/// `^[a-z0-9][a-z0-9_-]{0,31}$`.
fn is_tag(tag: &str) -> bool {
    let mut chars = tag.chars();
    tag.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// `^[a-z][a-z0-9_]{0,31}$`, the `SubjectRef` kind rule.
fn is_kind(kind: &str) -> bool {
    let mut chars = kind.chars();
    kind.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// [`TagSet::normalise`] over a bare tag list, for the wasm export.
///
/// Surrounding whitespace is ignored, duplicates are dropped and the result is in set order.
///
/// # Errors
/// [`AnnotationsError::UnknownTag`] for the first input tag that is not in `set`.
pub fn normalise_tags<S: AsRef<str>>(set: &[S], input: &[String]) -> Result<Vec<String>> {
    let mut wanted = vec![false; set.len()];
    for tag in input {
        let tag = tag.trim();
        let i = set
            .iter()
            .position(|t| t.as_ref() == tag)
            .ok_or_else(|| AnnotationsError::UnknownTag(tag.to_owned()))?;
        wanted[i] = true;
    }
    Ok(set
        .iter()
        .zip(wanted)
        .filter(|(_, w)| *w)
        .map(|(t, _)| t.as_ref().to_owned())
        .collect())
}

/// A tenant's ordered tags for one subject kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TagSet {
    /// The tenant.
    pub tenant: TenantId,
    /// The subject kind the tags apply to (`encounter`, `person`, ...).
    pub subject_kind: String,
    /// Ordered and unique; each matches `^[a-z0-9][a-z0-9_-]{0,31}$`.
    pub tags: Vec<String>,
}

impl TagSet {
    /// A checked tag set.
    ///
    /// # Errors
    /// [`AnnotationsError::Invalid`] when the kind or a tag breaks its rule, or a tag repeats.
    pub fn new<I, S>(tenant: TenantId, subject_kind: impl Into<String>, tags: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let set = Self {
            tenant,
            subject_kind: subject_kind.into(),
            tags: tags.into_iter().map(Into::into).collect(),
        };
        set.validate()?;
        Ok(set)
    }

    /// Re-check a value that arrived through serde.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn validate(&self) -> Result<()> {
        if !is_kind(&self.subject_kind) {
            return Err(AnnotationsError::Invalid {
                field: "subject_kind",
                reason: format!(
                    "{:?} must match ^[a-z][a-z0-9_]{{0,31}}$",
                    self.subject_kind
                ),
            });
        }
        for (i, tag) in self.tags.iter().enumerate() {
            if !is_tag(tag) {
                return Err(AnnotationsError::Invalid {
                    field: "tags",
                    reason: format!("{tag:?} must match ^[a-z0-9][a-z0-9_-]{{0,31}}$"),
                });
            }
            if self.tags[..i].contains(tag) {
                return Err(AnnotationsError::Invalid {
                    field: "tags",
                    reason: format!("{tag:?} appears twice"),
                });
            }
        }
        Ok(())
    }

    /// `input` in set order without duplicates (FR-502).
    ///
    /// # Errors
    /// [`AnnotationsError::UnknownTag`] for a tag not in the set.
    pub fn normalise(&self, input: &[String]) -> Result<Vec<String>> {
        normalise_tags(&self.tags, input)
    }
}

/// A follow-up: open, or done since `done_at` (FR-504).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FollowUp {
    /// When it was first marked done; `None` while open.
    #[cfg_attr(feature = "ts", ts(type = "string | null"))]
    pub done_at: Option<DateTime<Utc>>,
}

impl FollowUp {
    /// Mark done at `now`; a follow-up already done keeps its first `done_at`.
    pub const fn mark_done(&mut self, now: DateTime<Utc>) {
        if self.done_at.is_none() {
            self.done_at = Some(now);
        }
    }

    /// Reopen: clear `done_at`.
    pub const fn reopen(&mut self) {
        self.done_at = None;
    }

    /// Whether it is done.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.done_at.is_some()
    }
}

/// Everything attached to one subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Annotations {
    /// What the annotations are about.
    pub subject: SubjectRef,
    /// Tags in tag-set order; a tag removed from the set since it was applied stays at the end.
    pub tags: Vec<String>,
    /// Free text, at most [`NOTE_MAX`] characters; `None` when blank.
    pub note: Option<String>,
    /// The follow-up toggle.
    pub follow_up: FollowUp,
}

impl Annotations {
    /// Nothing attached yet.
    #[must_use]
    pub const fn new(subject: SubjectRef) -> Self {
        Self {
            subject,
            tags: Vec::new(),
            note: None,
            follow_up: FollowUp { done_at: None },
        }
    }

    /// Replace the tags. New values must come from `set`; a tag already on the subject that
    /// was since removed from the set may stay (it follows the set's tags). Duplicates are
    /// dropped.
    ///
    /// # Errors
    /// `Invalid` when the set is for another subject kind; `UnknownTag` for a tag that is in
    /// neither the set nor the subject's current tags. The tags are unchanged on error.
    pub fn set_tags(&mut self, set: &TagSet, input: &[String]) -> Result<()> {
        if set.subject_kind != self.subject.kind {
            return Err(AnnotationsError::Invalid {
                field: "subject_kind",
                reason: format!(
                    "tag set is for {:?}, subject is {:?}",
                    set.subject_kind, self.subject.kind
                ),
            });
        }
        let kept: Vec<&String> = self
            .tags
            .iter()
            .filter(|t| !set.tags.contains(t) && input.iter().any(|i| i.trim() == t.as_str()))
            .collect();
        let fresh: Vec<String> = input
            .iter()
            .filter(|i| !kept.iter().any(|k| k.as_str() == i.trim()))
            .cloned()
            .collect();
        let mut tags = set.normalise(&fresh)?;
        tags.extend(kept.into_iter().cloned());
        self.tags = tags;
        Ok(())
    }

    /// Replace the note. Surrounding whitespace is trimmed (line breaks inside are kept) and a
    /// blank note is `None`.
    ///
    /// # Errors
    /// `Invalid` over [`NOTE_MAX`] characters (rejected, never truncated; the note is unchanged).
    pub fn set_note(&mut self, note: Option<String>) -> Result<()> {
        let note = note.and_then(|mut n| {
            n.truncate(n.trim_end().len());
            let lead = n.len() - n.trim_start().len();
            n.drain(..lead);
            (!n.is_empty()).then_some(n)
        });
        mbr_tenancy::text::check_cap("note", note.as_deref(), NOTE_MAX)?;
        self.note = note;
        Ok(())
    }

    /// [`FollowUp::mark_done`].
    pub const fn mark_done(&mut self, now: DateTime<Utc>) {
        self.follow_up.mark_done(now);
    }

    /// [`FollowUp::reopen`].
    pub const fn reopen(&mut self) {
        self.follow_up.reopen();
    }
}

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (TagSet, Annotations, FollowUp);
