//! OpenTelemetry counters (FR-026), behind the `otel` feature.
//!
//! | Counter                  | Labels                      |
//! |--------------------------|-----------------------------|
//! | `mbr_auth.logins`        | `provider`, `outcome`       |
//! | `mbr_auth.guard.denials` | `rule`                      |
//! | `mbr_auth.approvals`     | `outcome`, `mode`           |
//!
//! Labels never carry subjects, emails, roles or groups: every value comes from a small fixed set
//! (or the declared provider id). Instruments come from `opentelemetry::global::meter("mbr_auth")`
//! on first use, so register the meter provider before serving requests. Without the feature
//! every call is a no-op.

#[cfg(feature = "otel")]
mod imp {
    use std::sync::OnceLock;

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::{Counter, Meter};

    pub(super) struct Counters {
        logins: Counter<u64>,
        denials: Counter<u64>,
        #[cfg_attr(
            not(feature = "passkeys"),
            expect(dead_code, reason = "approvals need passkeys")
        )]
        approvals: Counter<u64>,
    }

    impl Counters {
        pub(super) fn new(meter: &Meter) -> Self {
            Self {
                logins: meter
                    .u64_counter("mbr_auth.logins")
                    .with_description("Completed sign-in attempts, by provider and outcome")
                    .build(),
                denials: meter
                    .u64_counter("mbr_auth.guard.denials")
                    .with_description("Requests a role or group guard refused, by rule kind")
                    .build(),
                approvals: meter
                    .u64_counter("mbr_auth.approvals")
                    .with_description("Passkey approval events, by outcome and mode")
                    .build(),
            }
        }

        pub(super) fn login(&self, provider: &str, outcome: &'static str) {
            self.logins.add(
                1,
                &[
                    KeyValue::new("provider", provider.to_owned()),
                    KeyValue::new("outcome", outcome),
                ],
            );
        }

        pub(super) fn guard_denied(&self, rule: &'static str) {
            self.denials.add(1, &[KeyValue::new("rule", rule)]);
        }

        #[cfg(feature = "passkeys")]
        pub(super) fn approval(&self, outcome: &'static str, mode: &'static str) {
            self.approvals.add(
                1,
                &[
                    KeyValue::new("outcome", outcome),
                    KeyValue::new("mode", mode),
                ],
            );
        }
    }

    pub(super) fn global() -> &'static Counters {
        static COUNTERS: OnceLock<Counters> = OnceLock::new();
        COUNTERS.get_or_init(|| Counters::new(&opentelemetry::global::meter("mbr_auth")))
    }
}

/// A sign-in finished: `outcome` is `success` or `failure`.
#[cfg_attr(
    not(feature = "otel"),
    expect(
        unused_variables,
        clippy::missing_const_for_fn,
        reason = "no-op without otel"
    )
)]
pub(crate) fn login(provider: &str, outcome: &'static str) {
    #[cfg(feature = "otel")]
    imp::global().login(provider, outcome);
}

/// A guard refused a request: `rule` is `role` or `group`.
#[cfg_attr(
    not(feature = "otel"),
    expect(
        unused_variables,
        clippy::missing_const_for_fn,
        reason = "no-op without otel"
    )
)]
pub(crate) fn guard_denied(rule: &'static str) {
    #[cfg(feature = "otel")]
    imp::global().guard_denied(rule);
}

/// An approval event: `outcome` is `issued`, `granted`, `window_used` or `rejected`; `mode` is
/// `request` or `window`.
#[cfg(feature = "passkeys")]
#[cfg_attr(
    not(feature = "otel"),
    expect(
        unused_variables,
        clippy::missing_const_for_fn,
        reason = "no-op without otel"
    )
)]
pub(crate) fn approval(outcome: &'static str, mode: &'static str) {
    #[cfg(feature = "otel")]
    imp::global().approval(outcome, mode);
}

#[cfg(all(test, feature = "otel"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use opentelemetry::metrics::MeterProvider as _;
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData, ResourceMetrics};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    use super::imp::Counters;

    fn points(metrics: &[ResourceMetrics], name: &str) -> Vec<(Vec<(String, String)>, u64)> {
        let mut out = Vec::new();
        for rm in metrics {
            for sm in rm.scope_metrics() {
                for m in sm.metrics().filter(|m| m.name() == name) {
                    if let AggregatedMetrics::U64(MetricData::Sum(sum)) = m.data() {
                        for p in sum.data_points() {
                            let mut attrs: Vec<_> = p
                                .attributes()
                                .map(|kv| (kv.key.to_string(), kv.value.to_string()))
                                .collect();
                            attrs.sort();
                            out.push((attrs, p.value()));
                        }
                    }
                }
            }
        }
        out.sort();
        out
    }

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn counters_carry_only_low_cardinality_labels() {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let counters = Counters::new(&provider.meter("mbr_auth"));

        counters.login("keycloak", "success");
        counters.login("keycloak", "success");
        counters.login("github", "failure");
        counters.guard_denied("role");
        counters.approval("issued", "request");
        counters.approval("granted", "window");
        provider.force_flush().unwrap();
        let metrics = exporter.get_finished_metrics().unwrap();

        assert_eq!(
            points(&metrics, "mbr_auth.logins"),
            [
                (kv(&[("outcome", "failure"), ("provider", "github")]), 1),
                (kv(&[("outcome", "success"), ("provider", "keycloak")]), 2),
            ]
        );
        assert_eq!(
            points(&metrics, "mbr_auth.guard.denials"),
            [(kv(&[("rule", "role")]), 1)]
        );
        assert_eq!(
            points(&metrics, "mbr_auth.approvals"),
            [
                (kv(&[("mode", "request"), ("outcome", "issued")]), 1),
                (kv(&[("mode", "window"), ("outcome", "granted")]), 1),
            ]
        );
    }
}
