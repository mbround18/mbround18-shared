//! Counters (feature `otel`) on the global meter `mbr_mcp_graphql`. Labels are the tool name (a
//! fixed set, from the schema) and a fixed outcome; never an argument or a result.

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Ok,
    GraphQlError,
    InvalidArguments,
    Denied,
}

impl Outcome {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::GraphQlError => "graphql_error",
            Self::InvalidArguments => "invalid_arguments",
            Self::Denied => "denied",
        }
    }
}

#[cfg(feature = "otel")]
mod imp {
    use std::sync::OnceLock;

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::Counter;

    struct Counters {
        calls: Counter<u64>,
        denials: Counter<u64>,
    }

    fn counters() -> &'static Counters {
        static C: OnceLock<Counters> = OnceLock::new();
        C.get_or_init(|| {
            let meter = opentelemetry::global::meter("mbr_mcp_graphql");
            Counters {
                calls: meter.u64_counter("mbr_mcp_graphql.calls").build(),
                denials: meter.u64_counter("mbr_mcp_graphql.denials").build(),
            }
        })
    }

    pub(super) fn record(tool: &str, outcome: super::Outcome) {
        let c = counters();
        let name = KeyValue::new("tool", tool.to_owned());
        c.calls.add(
            1,
            &[name.clone(), KeyValue::new("outcome", outcome.label())],
        );
        if outcome == super::Outcome::Denied {
            c.denials.add(1, &[name]);
        }
    }
}

/// Count one call.
#[allow(unused_variables, clippy::missing_const_for_fn)]
pub(crate) fn record(tool: &str, outcome: Outcome) {
    #[cfg(feature = "otel")]
    imp::record(tool, outcome);
}
