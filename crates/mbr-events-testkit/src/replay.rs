//! `ReplayLog`: snapshot what a bus published and replay it, with the original ids and headers,
//! into another publisher or a fixture file.

use std::path::Path;

use bytes::Bytes;
use mbr_events_core::{HeaderMap, Published, Publisher, RawEnvelope, Result};
use serde::{Deserialize, Serialize};

/// One recorded publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Subject it went to.
    pub subject: String,
    /// Headers as sent.
    pub headers: HeaderMap,
    /// Encoded envelope (JSON text).
    pub body: String,
}

/// An ordered list of publishes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayLog {
    entries: Vec<Entry>,
}

impl ReplayLog {
    /// Snapshot a list of published messages (for example `Memory::published()`).
    #[must_use]
    pub fn from_published(published: &[Published]) -> Self {
        Self {
            entries: published
                .iter()
                .map(|p| Entry {
                    subject: p.subject.clone(),
                    headers: p.headers.clone(),
                    body: String::from_utf8_lossy(&p.body).into_owned(),
                })
                .collect(),
        }
    }

    /// The entries in order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Number of entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when nothing was recorded.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Republish every entry in order with its original id and headers.
    ///
    /// # Errors
    /// The first failing publish or a body that is no longer a valid envelope.
    pub async fn replay_into(&self, publisher: &impl Publisher) -> Result<()> {
        for e in &self.entries {
            let mut raw = RawEnvelope::from_body(Bytes::from(e.body.clone()))?;
            raw.subject.clone_from(&e.subject);
            publisher.publish_raw(raw, e.headers.clone()).await?;
        }
        Ok(())
    }

    /// Write as JSON lines.
    ///
    /// # Panics
    /// On I/O or serialisation failure (test helper).
    pub fn save(&self, path: impl AsRef<Path>) {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&serde_json::to_string(e).unwrap());
            out.push('\n');
        }
        std::fs::write(path, out).unwrap();
    }

    /// Read JSON lines written by [`ReplayLog::save`].
    ///
    /// # Panics
    /// On I/O or parse failure (test helper).
    #[must_use]
    pub fn load(path: impl AsRef<Path>) -> Self {
        let text = std::fs::read_to_string(path).unwrap();
        Self {
            entries: text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).unwrap())
                .collect(),
        }
    }
}
