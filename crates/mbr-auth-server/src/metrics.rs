//! Counters (feature `otel`) on the global meter `mbr_authz`. Labels come from fixed sets only;
//! never a client ID, subject or scope list.

#[cfg(feature = "otel")]
mod imp {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::Counter;

    fn counters() -> &'static Mutex<HashMap<&'static str, Counter<u64>>> {
        static C: OnceLock<Mutex<HashMap<&'static str, Counter<u64>>>> = OnceLock::new();
        C.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(super) fn add(name: &'static str, labels: &[(&'static str, &'static str)]) {
        let Ok(mut map) = counters().lock() else {
            return;
        };
        let counter = map.entry(name).or_insert_with(|| {
            opentelemetry::global::meter("mbr_authz")
                .u64_counter(name)
                .build()
        });
        let attrs: Vec<KeyValue> = labels.iter().map(|(k, v)| KeyValue::new(*k, *v)).collect();
        counter.add(1, &attrs);
    }
}

/// Add one to counter `name`.
#[allow(unused_variables, clippy::missing_const_for_fn)]
pub(crate) fn add(name: &'static str, labels: &[(&'static str, &'static str)]) {
    #[cfg(feature = "otel")]
    imp::add(name, labels);
}

/// The fixed outcome label for a result.
pub(crate) const fn outcome<T>(result: &crate::Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}
