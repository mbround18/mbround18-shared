//! [`EncounterEvent`] (feature `events`): what 008 publishes when an encounter is recorded or
//! a person edits it (FR-307). Never for a repeat.

use std::time::SystemTime;

use chrono::{DateTime, Utc};
use mbr_events_core::{Envelope, Event, millis, uuid_v7_at};
use serde::{Deserialize, Serialize};

use crate::{Encounter, Recorded};

/// Subject for [`EncounterEvent::Recorded`].
pub const RECORDED: &str = "encounter.recorded";
/// Subject for [`EncounterEvent::Updated`].
pub const UPDATED: &str = "encounter.updated";

/// An encounter domain event. Use [`EncounterEvent::envelope`], which picks the subject per
/// variant; `Event::SUBJECT` is the `recorded` one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum EncounterEvent {
    /// A new encounter was stored.
    Recorded {
        /// The encounter as stored.
        encounter: Encounter,
    },
    /// A person edited an encounter (end time, linked person).
    Updated {
        /// The encounter after the edit.
        encounter: Encounter,
    },
}

impl Event for EncounterEvent {
    const SUBJECT: &'static str = RECORDED;
}

impl EncounterEvent {
    /// The event for a recording: `None` for a repeat (FR-307).
    #[must_use]
    pub fn recorded(r: &Recorded) -> Option<Self> {
        (!r.again).then(|| Self::Recorded {
            encounter: r.encounter.clone(),
        })
    }

    /// `encounter.recorded` or `encounter.updated`.
    #[must_use]
    pub const fn subject(&self) -> &'static str {
        match self {
            Self::Recorded { .. } => RECORDED,
            Self::Updated { .. } => UPDATED,
        }
    }

    /// The encounter the event is about.
    #[must_use]
    pub const fn encounter(&self) -> &Encounter {
        match self {
            Self::Recorded { encounter } | Self::Updated { encounter } => encounter,
        }
    }

    /// An envelope on [`Self::subject`], stamped `at` (UUID v7 id from `at`).
    #[must_use]
    pub fn envelope(self, at: DateTime<Utc>) -> Envelope<Self> {
        let at = SystemTime::from(at);
        Envelope {
            id: uuid_v7_at(at),
            subject: self.subject().to_owned(),
            occurred_at: millis(at),
            correlation_id: None,
            schema_version: Self::VERSION,
            payload: self,
        }
    }
}
