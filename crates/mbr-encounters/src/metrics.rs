//! [`EncounterMetrics`] (feature `metrics`) on an `mbr-metrics-text` registry.

use std::sync::Arc;

use mbr_metrics_text::{Buckets, Counter, Histogram, MetricsError, Registry};

use crate::Recorded;

/// Counter name: new encounters, by how (`read` when there is a raw value, else `typed`).
pub const RECORDED_TOTAL: &str = "encounters_recorded_total";
/// Histogram name: seconds from `occurred_at` (the scan) to `created_at` (saved on the
/// server). Offline captures show up as the long tail.
pub const SCAN_TO_SAVED: &str = "scan_to_saved_seconds";

/// Encounter counts and scan-to-saved latency. Register once per registry.
#[derive(Clone, Debug)]
pub struct EncounterMetrics {
    recorded: Arc<Counter>,
    latency: Arc<Histogram>,
}

impl EncounterMetrics {
    /// Register `encounters_recorded_total{how}` and `scan_to_saved_seconds` on `registry`.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] when a family is already registered there.
    pub fn register(registry: &Registry) -> Result<Self, MetricsError> {
        Ok(Self {
            recorded: registry.counter(
                RECORDED_TOTAL,
                "Encounters recorded, by how (read or typed). Repeats are not counted.",
                &[("how", &["read", "typed"])],
            )?,
            latency: registry.histogram(
                SCAN_TO_SAVED,
                "Seconds from the scan (occurred_at) to the server saving it (created_at).",
                &[],
                Buckets::latency(),
            )?,
        })
    }

    /// Count a recording and its latency; repeats (`again`) are ignored.
    #[allow(
        clippy::cast_precision_loss,
        reason = "milliseconds fit an f64 exactly enough"
    )]
    pub fn observe(&self, r: &Recorded) {
        if r.again {
            return;
        }
        let e = &r.encounter;
        let how = if e.raw.is_some() { "read" } else { "typed" };
        if let Ok(h) = self.recorded.with(&[how]) {
            h.inc();
        }
        let ms = (e.created_at - e.occurred_at).num_milliseconds().max(0);
        self.latency.observe(ms as f64 / 1000.0);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use chrono::Duration;
    use mbr_codes::ReadPolicy;
    use mbr_tenancy::{ContextRef, EncounterId, TenantId};
    use uuid::Uuid;

    use super::*;
    use crate::{NewEncounter, conformance::t0, prepare};

    fn recorded(raw: Option<&str>, again: bool) -> Recorded {
        let mut new = NewEncounter::new(ContextRef::new("gathering", "g").unwrap(), t0());
        new.raw = raw.map(Into::into);
        new.name = Some("Ada".into());
        let now = t0() + Duration::milliseconds(1500);
        let e = prepare(
            EncounterId(Uuid::from_u128(1)),
            TenantId(Uuid::from_u128(2)),
            new,
            &ReadPolicy::default(),
            None,
            now,
        )
        .unwrap();
        Recorded {
            encounter: e,
            again,
        }
    }

    #[test]
    fn counts_by_how_and_skips_repeats() {
        let reg = Registry::new();
        let m = EncounterMetrics::register(&reg).unwrap();
        m.observe(&recorded(Some("1001$X$Ada$L$E"), false));
        m.observe(&recorded(None, false));
        m.observe(&recorded(None, false));
        m.observe(&recorded(Some("1001$X$Ada$L$E"), true));
        let text = reg.render();
        assert!(
            text.contains(r#"encounters_recorded_total{how="read"} 1"#),
            "{text}"
        );
        assert!(
            text.contains(r#"encounters_recorded_total{how="typed"} 2"#),
            "{text}"
        );
        assert!(text.contains("scan_to_saved_seconds_count 3"), "{text}");
        assert!(text.contains("scan_to_saved_seconds_sum 4.5"), "{text}");
    }
}
