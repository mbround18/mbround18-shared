//! Environment parsing for [`TelemetryConfig`] and the variable names it reads.
//!
//! One function per variable family; every parse problem is a `warn!` with target
//! `mbr_telemetry::config` naming the variable, never the value.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::Duration;

use mbr_config::{Lookup, Resolver};
use url::Url;

use crate::config::{LogFormat, LogSink, Protocol, Signals, TelemetryConfig};

pub(crate) const UNKNOWN_SERVICE: &str = "unknown_service";
pub(crate) const DEFAULT_ENVIRONMENT: &str = "development";
pub(crate) const DEFAULT_METRICS_INTERVAL_MS: u64 = 60_000;
pub(crate) const DEFAULT_SAMPLER: &str = "parentbased_always_on";
const TARGET: &str = "mbr_telemetry::config";

pub(crate) const SDK_DISABLED: &str = "OTEL_SDK_DISABLED";
pub(crate) const ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";
pub(crate) const TRACES_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT";
pub(crate) const METRICS_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT";
pub(crate) const LOGS_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT";
pub(crate) const PROTOCOL: &str = "OTEL_EXPORTER_OTLP_PROTOCOL";
pub(crate) const HEADERS: &str = "OTEL_EXPORTER_OTLP_HEADERS";
pub(crate) const SERVICE_NAME: &str = "OTEL_SERVICE_NAME";
pub(crate) const SERVICE_INSTANCE_ID: &str = "OTEL_SERVICE_INSTANCE_ID";
pub(crate) const RESOURCE_ATTRIBUTES: &str = "OTEL_RESOURCE_ATTRIBUTES";
pub(crate) const TRACES_SAMPLER: &str = "OTEL_TRACES_SAMPLER";
pub(crate) const TRACES_SAMPLER_ARG: &str = "OTEL_TRACES_SAMPLER_ARG";
pub(crate) const METRIC_EXPORT_INTERVAL: &str = "OTEL_METRIC_EXPORT_INTERVAL";
pub(crate) const RUST_LOG: &str = "RUST_LOG";
pub(crate) const HOSTNAME: &str = "HOSTNAME";
/// `<P>_` suffixes.
pub(crate) const P_LOG: &str = "LOG";
pub(crate) const P_LOG_FORMAT: &str = "LOG_FORMAT";
pub(crate) const P_LOG_SINK: &str = "LOG_SINK";
pub(crate) const P_ENV: &str = "ENV";
pub(crate) const P_OTEL_REQUIRE_PRIVATE: &str = "OTEL_REQUIRE_PRIVATE";

/// The prefixed keys this crate reads, without the prefix (`"LOG"` for `APP_LOG`).
///
/// Hand them to `mbr_config::Loader::env_ignore` so a `deny_unknown_fields` settings struct
/// loaded under the same prefix does not reject them.
pub const PREFIXED_KEYS: &[&str] = &[
    P_LOG,
    P_LOG_FORMAT,
    P_LOG_SINK,
    P_ENV,
    P_OTEL_REQUIRE_PRIVATE,
];

/// Every key `from_lookup` touches, with `<P>` standing for the normalised prefix. Checked against
/// `contracts/env-vars.md` by a unit test so the table and the code cannot drift.
#[cfg(test)]
pub(crate) const READ_KEYS: &[&str] = &[
    SDK_DISABLED,
    ENDPOINT,
    TRACES_ENDPOINT,
    METRICS_ENDPOINT,
    LOGS_ENDPOINT,
    PROTOCOL,
    HEADERS,
    SERVICE_NAME,
    SERVICE_INSTANCE_ID,
    RESOURCE_ATTRIBUTES,
    TRACES_SAMPLER,
    TRACES_SAMPLER_ARG,
    METRIC_EXPORT_INTERVAL,
    "<P>_LOG",
    RUST_LOG,
    "<P>_LOG_FORMAT",
    "<P>_LOG_SINK",
    "<P>_ENV",
    "<P>_OTEL_REQUIRE_PRIVATE",
    HOSTNAME,
];

/// Known sampler names (research R16).
pub(crate) const SAMPLERS: &[&str] = &[
    "always_on",
    "always_off",
    "traceidratio",
    "parentbased_always_on",
    "parentbased_always_off",
    "parentbased_traceidratio",
];

/// `"app"`, `"APP_"` and `"APP"` all become `"APP_"`.
pub(crate) fn normalise_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim().trim_end_matches('_');
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = trimmed.to_ascii_uppercase();
    out.push('_');
    out
}

/// `true`/`1` (any case) is true; `false`/`0`/empty is false; anything else warns and is false.
pub(crate) fn parse_bool(variable: &str, value: &str) -> bool {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => true,
        "false" | "0" | "" => false,
        _ => {
            tracing::warn!(target: TARGET, variable, "expected true/false; treating as false");
            false
        }
    }
}

/// Decode `%XX` sequences; invalid escapes pass through unchanged.
pub(crate) fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &value[i + 1..i + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Parse `k=v,k2=v2` into ordered pairs. Entries without `=` or with an empty key are dropped with
/// one `warn!` each (value never logged). Values are percent-decoded when `decode` is set.
pub(crate) fn parse_pairs(variable: &str, value: &str, decode: bool) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for entry in value.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        match entry.split_once('=') {
            Some((k, v)) if !k.trim().is_empty() => {
                let v = v.trim();
                let v = if decode {
                    percent_decode(v)
                } else {
                    v.to_owned()
                };
                map.insert(k.trim().to_owned(), v);
            }
            _ => {
                tracing::warn!(target: TARGET, variable, "dropping malformed `key=value` entry");
            }
        }
    }
    map
}

fn parse_url(variable: &'static str, value: &str, config: &mut TelemetryConfig) -> Option<Url> {
    match Url::parse(value.trim()) {
        Ok(url) if url.has_host() => Some(url),
        Ok(_) => {
            let reason = "URL has no host".to_owned();
            tracing::warn!(target: TARGET, variable, reason, "ignoring invalid endpoint");
            config.invalid_endpoints.push((variable, reason));
            None
        }
        Err(e) => {
            let reason = e.to_string();
            tracing::warn!(target: TARGET, variable, reason, "ignoring invalid endpoint");
            config.invalid_endpoints.push((variable, reason));
            None
        }
    }
}

fn parse_enum<T: FromStr<Err = String> + Default>(variable: &str, value: &str) -> T {
    match value.parse::<T>() {
        Ok(v) => v,
        Err(reason) => {
            tracing::warn!(target: TARGET, variable, reason, "using the default");
            T::default()
        }
    }
}

/// Parse the sampler pair (research R16). Returns `(name, arg)` with `None` meaning "default".
pub(crate) fn parse_sampler(
    sampler: Option<&str>,
    arg: Option<&str>,
) -> (Option<String>, Option<f64>) {
    let name = sampler
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| {
            let lower = s.to_ascii_lowercase();
            if SAMPLERS.contains(&lower.as_str()) {
                Some(lower)
            } else {
                tracing::warn!(
                    target: TARGET,
                    variable = TRACES_SAMPLER,
                    default = DEFAULT_SAMPLER,
                    "unknown sampler; using the default"
                );
                None
            }
        });
    let ratio = name.as_deref().is_some_and(|n| n.ends_with("traceidratio"));
    let mut arg = arg.and_then(|a| match a.trim().parse::<f64>() {
        Ok(v) if (0.0..=1.0).contains(&v) => Some(v),
        _ => {
            tracing::warn!(target: TARGET, variable = TRACES_SAMPLER_ARG, "expected a number in [0, 1]; ignoring");
            None
        }
    });
    if ratio && arg.is_none() {
        tracing::warn!(target: TARGET, variable = TRACES_SAMPLER_ARG, "ratio sampler without an argument; using 1.0");
        arg = Some(1.0);
    }
    (name, arg)
}

/// Build a config from `lookup`. See `contracts/env-vars.md` for the precedence table.
pub(crate) fn from_lookup(prefix: &str, lookup: &impl Lookup) -> TelemetryConfig {
    let p = normalise_prefix(prefix);
    let key = |suffix: &str| format!("{p}{suffix}");
    let get = |name: &str| lookup.get(name).filter(|v| !v.trim().is_empty());
    let mut config = TelemetryConfig {
        env_prefix: Some(p.clone()),
        ..TelemetryConfig::default()
    };

    if let Some(v) = get(SDK_DISABLED)
        && parse_bool(SDK_DISABLED, &v)
    {
        config.signals = Signals::NONE;
    }
    if let Some(v) = get(ENDPOINT) {
        config.endpoint = parse_url(ENDPOINT, &v, &mut config);
    }
    if let Some(v) = get(TRACES_ENDPOINT) {
        config.signal_endpoints.traces = parse_url(TRACES_ENDPOINT, &v, &mut config);
    }
    if let Some(v) = get(METRICS_ENDPOINT) {
        config.signal_endpoints.metrics = parse_url(METRICS_ENDPOINT, &v, &mut config);
    }
    if let Some(v) = get(LOGS_ENDPOINT) {
        config.signal_endpoints.logs = parse_url(LOGS_ENDPOINT, &v, &mut config);
    }
    if let Some(v) = get(PROTOCOL) {
        config.protocol = parse_enum::<Protocol>(PROTOCOL, &v);
    }
    match Resolver::from_lookup(lookup).secret_opt(HEADERS) {
        Ok(Some(secret)) => {
            use secrecy::ExposeSecret as _;
            config.headers = parse_pairs(HEADERS, secret.expose_secret(), true)
                .into_iter()
                .map(|(k, v)| (k, secrecy::SecretString::from(v)))
                .collect();
        }
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(target: TARGET, variable = HEADERS, error = %e, "cannot resolve headers; ignoring");
        }
    }
    if let Some(v) = get(SERVICE_NAME) {
        v.trim().clone_into(&mut config.service_name);
    }
    config.service_instance_id = get(SERVICE_INSTANCE_ID)
        .or_else(|| get(HOSTNAME))
        .map(|v| v.trim().to_owned());
    if let Some(v) = get(RESOURCE_ATTRIBUTES) {
        config.resource_attributes = parse_pairs(RESOURCE_ATTRIBUTES, &v, true);
    }
    let sampler = get(TRACES_SAMPLER);
    let sampler_arg = get(TRACES_SAMPLER_ARG);
    (config.sampler, config.sampler_arg) =
        parse_sampler(sampler.as_deref(), sampler_arg.as_deref());
    if let Some(v) = get(METRIC_EXPORT_INTERVAL) {
        match v.trim().parse::<u64>() {
            Ok(ms) if ms > 0 => config.metrics_interval = Duration::from_millis(ms),
            _ => {
                tracing::warn!(target: TARGET, variable = METRIC_EXPORT_INTERVAL, "expected positive milliseconds; using 60000");
            }
        }
    }
    config.log_filter = get(&key(P_LOG)).or_else(|| get(RUST_LOG));
    if let Some(v) = get(&key(P_LOG_FORMAT)) {
        config.log_format = parse_enum::<LogFormat>(&key(P_LOG_FORMAT), &v);
    }
    if let Some(v) = get(&key(P_LOG_SINK)) {
        config.log_sink = parse_enum::<LogSink>(&key(P_LOG_SINK), &v);
    }
    if let Some(v) = get(&key(P_ENV)) {
        v.trim().clone_into(&mut config.environment);
    }
    if let Some(v) = get(&key(P_OTEL_REQUIRE_PRIVATE)) {
        config.require_private_endpoint = parse_bool(&key(P_OTEL_REQUIRE_PRIVATE), &v);
    }
    config
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mbr_testkit_http::capture_logs;
    use tracing::Level;

    #[test]
    fn prefix_normalisation() {
        for p in ["app", "APP_", "APP", " app_ "] {
            assert_eq!(normalise_prefix(p), "APP_", "{p:?}");
        }
        assert_eq!(normalise_prefix(""), "");
    }

    #[test]
    fn resource_attributes_decoding_warns_once_per_bad_entry() {
        let logs = capture_logs();
        let pairs = parse_pairs(RESOURCE_ATTRIBUTES, "k=v,bad,k2=v%202", true);
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs["k"], "v");
        assert_eq!(pairs["k2"], "v 2");
        assert_eq!(logs.count(Level::WARN), 1);
        let event = logs.find(Level::WARN, "malformed").unwrap();
        assert_eq!(event.fields["variable"], RESOURCE_ATTRIBUTES);
        assert!(
            !format!("{event:?}").contains("bad,"),
            "value leaked: {event:?}"
        );
    }

    #[test]
    fn sampler_table() {
        let logs = capture_logs();
        for name in SAMPLERS {
            let (parsed, _) = parse_sampler(Some(name), Some("0.5"));
            assert_eq!(parsed.as_deref(), Some(*name));
        }
        assert_eq!(logs.count(Level::WARN), 0);
        assert_eq!(
            parse_sampler(Some("TraceIdRatio"), Some("0.25")),
            (Some("traceidratio".into()), Some(0.25))
        );
        // Ratio sampler without an argument: warn and default to 1.0.
        assert_eq!(
            parse_sampler(Some("traceidratio"), None),
            (Some("traceidratio".into()), Some(1.0))
        );
        logs.assert_once(Level::WARN, "ratio sampler without an argument");
        // Unknown sampler: warn, default (None).
        assert_eq!(parse_sampler(Some("bogus"), None), (None, None));
        logs.assert_once(Level::WARN, "unknown sampler");
        // Out of range argument is dropped.
        assert_eq!(
            parse_sampler(Some("always_on"), Some("7")),
            (Some("always_on".into()), None)
        );
        assert_eq!(parse_sampler(None, None), (None, None));
    }

    #[test]
    fn enum_from_str() {
        assert_eq!("grpc".parse::<Protocol>().unwrap(), Protocol::Grpc);
        assert_eq!(
            "HTTP/PROTOBUF".parse::<Protocol>().unwrap(),
            Protocol::HttpProtobuf
        );
        assert!("http/json".parse::<Protocol>().is_err());
        assert_eq!("JSON".parse::<LogFormat>().unwrap(), LogFormat::Json);
        assert_eq!("text".parse::<LogFormat>().unwrap(), LogFormat::Text);
        assert!("yaml".parse::<LogFormat>().is_err());
        assert_eq!("stdout".parse::<LogSink>().unwrap(), LogSink::Stdout);
    }

    #[test]
    fn bool_parsing() {
        let logs = capture_logs();
        for v in ["true", "1", "TRUE", " True "] {
            assert!(parse_bool("X", v), "{v:?}");
        }
        for v in ["false", "0", ""] {
            assert!(!parse_bool("X", v), "{v:?}");
        }
        assert_eq!(logs.count(Level::WARN), 0);
        assert!(!parse_bool("X", "maybe"));
        assert_eq!(logs.count(Level::WARN), 1);
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b%2Cc"), "a b,c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("plain"), "plain");
    }

    /// The guide's table is a copy of the contract's; both must agree line for line.
    #[test]
    fn guide_table_matches_contract_table() {
        let rows = |doc: &'static str| -> Vec<&'static str> {
            doc.lines().filter(|l| l.starts_with('|')).collect()
        };
        let contract = rows(include_str!(
            "../../../specs/004-telemetry/contracts/env-vars.md"
        ));
        let guide = rows(include_str!("../../../docs/guides/telemetry.md"));
        assert_eq!(
            guide, contract,
            "docs/guides/telemetry.md env table drifted from the contract"
        );
    }

    /// The contract table and `READ_KEYS` cannot drift: every variable in the table is read, and
    /// nothing is read that the table does not list.
    #[test]
    fn read_keys_match_contract_table() {
        let contract = include_str!("../../../specs/004-telemetry/contracts/env-vars.md");
        let mut table: Vec<&str> = contract
            .lines()
            .filter(|l| l.starts_with("| `"))
            .filter_map(|l| l.split('`').nth(1))
            .collect();
        table.sort_unstable();
        let mut keys: Vec<&str> = READ_KEYS.to_vec();
        keys.sort_unstable();
        assert_eq!(keys, table);
    }
}
