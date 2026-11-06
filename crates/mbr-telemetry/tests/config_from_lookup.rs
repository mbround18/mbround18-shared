//! Contract tests for `contracts/env-vars.md`: precedence, defaults, warn-and-default parsing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

use mbr_telemetry::{
    LogFormat, LogSink, Protocol, Resolver, Signals, TelemetryConfig, TelemetryError,
};
use mbr_testkit_http::capture_logs;
use secrecy::ExposeSecret as _;
use tracing::Level;
use url::Url;

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn empty_lookup_is_default() {
    let config = TelemetryConfig::from_lookup("app", &HashMap::<String, String>::new());
    assert_eq!(config, TelemetryConfig::default());
    assert_eq!(
        TelemetryConfig::builder().finish(),
        TelemetryConfig::default()
    );
    assert_eq!(config.service_name, "unknown_service");
    assert_eq!(config.environment, "development");
    assert_eq!(config.protocol, Protocol::HttpProtobuf);
    assert_eq!(config.metrics_interval, Duration::from_secs(60));
    assert_eq!(config.signals, Signals::ALL);
    assert!(!config.exporting());
}

#[test]
fn full_environment() {
    let lookup = env(&[
        (
            "OTEL_EXPORTER_OTLP_ENDPOINT",
            "http://otel-collector.observability:4318",
        ),
        (
            "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
            "http://traces:4318/v1/traces",
        ),
        ("OTEL_EXPORTER_OTLP_PROTOCOL", "grpc"),
        (
            "OTEL_EXPORTER_OTLP_HEADERS",
            "authorization=Bearer%20abc,x-tenant=t1",
        ),
        ("OTEL_SERVICE_NAME", "svc"),
        ("OTEL_SERVICE_INSTANCE_ID", "pod-1"),
        (
            "OTEL_RESOURCE_ATTRIBUTES",
            "k8s.namespace.name=prod,team=core",
        ),
        ("OTEL_TRACES_SAMPLER", "parentbased_traceidratio"),
        ("OTEL_TRACES_SAMPLER_ARG", "0.1"),
        ("OTEL_METRIC_EXPORT_INTERVAL", "15000"),
        ("APP_LOG", "debug,hyper=warn"),
        ("APP_LOG_FORMAT", "json"),
        ("APP_LOG_SINK", "stdout"),
        ("APP_ENV", "production"),
        ("APP_OTEL_REQUIRE_PRIVATE", "true"),
        ("HOSTNAME", "ignored-because-instance-id-set"),
    ]);
    let config = TelemetryConfig::from_lookup("app", &lookup);
    assert_eq!(
        config.endpoint,
        Some(Url::parse("http://otel-collector.observability:4318").unwrap())
    );
    assert_eq!(
        config.signal_endpoints.traces,
        Some(Url::parse("http://traces:4318/v1/traces").unwrap())
    );
    assert!(config.signal_endpoints.metrics.is_none());
    assert_eq!(config.protocol, Protocol::Grpc);
    assert_eq!(
        config.headers["authorization"].expose_secret(),
        "Bearer abc"
    );
    assert_eq!(config.headers["x-tenant"].expose_secret(), "t1");
    assert_eq!(config.service_name, "svc");
    assert_eq!(config.service_instance_id.as_deref(), Some("pod-1"));
    assert_eq!(config.resource_attributes["k8s.namespace.name"], "prod");
    assert_eq!(config.resource_attributes["team"], "core");
    assert_eq!(config.sampler.as_deref(), Some("parentbased_traceidratio"));
    assert_eq!(config.sampler_arg, Some(0.1));
    assert_eq!(config.metrics_interval, Duration::from_secs(15));
    assert_eq!(config.log_filter.as_deref(), Some("debug,hyper=warn"));
    assert_eq!(config.log_format, LogFormat::Json);
    assert_eq!(config.log_sink, LogSink::Stdout);
    assert_eq!(config.environment, "production");
    assert!(config.require_private_endpoint);
    assert!(config.exporting());
    assert_eq!(config.invalid_endpoints, Vec::new());
}

#[test]
fn prefix_variants_are_equivalent() {
    let lookup = env(&[("APP_LOG", "trace"), ("APP_ENV", "staging")]);
    let a = TelemetryConfig::from_lookup("app", &lookup);
    let b = TelemetryConfig::from_lookup("APP_", &lookup);
    let c = TelemetryConfig::from_lookup("APP", &lookup);
    assert_eq!(a, b);
    assert_eq!(b, c);
    assert_eq!(a.log_filter.as_deref(), Some("trace"));
    assert_eq!(a.environment, "staging");
}

#[test]
fn prefixed_log_wins_over_rust_log() {
    let lookup = env(&[("RUST_LOG", "warn"), ("APP_LOG", "debug")]);
    assert_eq!(
        TelemetryConfig::from_lookup("app", &lookup)
            .log_filter
            .as_deref(),
        Some("debug")
    );
    let lookup = env(&[("RUST_LOG", "warn")]);
    assert_eq!(
        TelemetryConfig::from_lookup("app", &lookup)
            .log_filter
            .as_deref(),
        Some("warn")
    );
}

#[test]
fn hostname_fallback_for_instance_id() {
    let lookup = env(&[("HOSTNAME", "pod-7")]);
    assert_eq!(
        TelemetryConfig::from_lookup("app", &lookup)
            .service_instance_id
            .as_deref(),
        Some("pod-7")
    );
}

#[test]
fn sdk_disabled_clears_signals_but_keeps_endpoint() {
    let lookup = env(&[
        ("OTEL_SDK_DISABLED", "true"),
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://c:4318"),
    ]);
    let config = TelemetryConfig::from_lookup("app", &lookup);
    assert_eq!(config.signals, Signals::NONE);
    assert!(config.endpoint.is_some());
    assert!(!config.exporting());
}

#[test]
fn headers_resolve_through_file_suffix() {
    // `_FILE` indirection comes from mbr_config::Resolver; a missing file is a warning, not a panic.
    let logs = capture_logs();
    let lookup = env(&[("OTEL_EXPORTER_OTLP_HEADERS_FILE", "/nonexistent/headers")]);
    let config = TelemetryConfig::from_lookup("app", &lookup);
    assert!(config.headers.is_empty());
    let warn = logs
        .find(Level::WARN, "cannot resolve headers")
        .expect("warned");
    assert_eq!(warn.fields["variable"], "OTEL_EXPORTER_OTLP_HEADERS");
}

#[test]
fn invalid_values_warn_and_default() {
    let logs = capture_logs();
    let lookup = env(&[
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "not a url"),
        ("OTEL_EXPORTER_OTLP_PROTOCOL", "http/json"),
        ("OTEL_TRACES_SAMPLER", "bogus"),
        ("OTEL_METRIC_EXPORT_INTERVAL", "soon"),
        ("APP_LOG_FORMAT", "yaml"),
        ("APP_LOG_SINK", "syslog"),
        ("APP_OTEL_REQUIRE_PRIVATE", "maybe"),
    ]);
    let config = TelemetryConfig::from_lookup("app", &lookup);
    assert!(config.endpoint.is_none());
    assert_eq!(config.protocol, Protocol::HttpProtobuf);
    assert!(config.sampler.is_none());
    assert_eq!(config.metrics_interval, Duration::from_secs(60));
    assert_eq!(config.log_format, LogFormat::Text);
    assert_eq!(config.log_sink, LogSink::Stderr);
    assert!(!config.require_private_endpoint);
    assert_eq!(config.invalid_endpoints.len(), 1);
    assert_eq!(config.invalid_endpoints[0].0, "OTEL_EXPORTER_OTLP_ENDPOINT");
    assert_eq!(logs.count(Level::WARN), 7, "{:#?}", logs.events());
    for event in logs.events() {
        assert_eq!(event.target, "mbr_telemetry::config");
        assert!(event.fields.contains_key("variable"), "{event:?}");
        let text = format!("{event:?}");
        for leaked in ["not a url", "http/json", "yaml", "syslog", "maybe", "soon"] {
            assert!(!text.contains(leaked), "value leaked: {text}");
        }
    }
    match config.validate().unwrap_err() {
        TelemetryError::InvalidEndpoint { variable, .. } => {
            assert_eq!(variable, "OTEL_EXPORTER_OTLP_ENDPOINT");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn builder_round_trip() {
    let config = TelemetryConfig::builder()
        .service_name("svc")
        .service_version("1.2.3")
        .environment("test")
        .endpoint(Url::parse("http://10.0.0.1:4318").unwrap())
        .protocol(Protocol::Grpc)
        .log_format(LogFormat::Text)
        .log_filter("info")
        .sampler("traceidratio", Some(0.5))
        .resource_attribute("team", "core")
        .signals(Signals {
            traces: true,
            metrics: false,
            logs: true,
        })
        .require_private_endpoint(true)
        .header("authorization", "Bearer x".into())
        .metrics_interval(Duration::from_secs(5))
        .finish();
    assert_eq!(config.service_version.as_deref(), Some("1.2.3"));
    assert!(!config.signals.metrics);
    assert!(config.exporting());
    let again = config.clone().into_builder().environment("prod").finish();
    assert_eq!(again.environment, "prod");
    assert_eq!(again.service_name, config.service_name);
    assert!(config.validate().is_ok(), "10.0.0.1 is private");
}

#[test]
fn debug_redacts_headers() {
    let config = TelemetryConfig::builder()
        .header("authorization", "Bearer super-secret".into())
        .finish();
    let text = format!("{config:?}");
    assert!(!text.contains("super-secret"), "{text}");
}

struct FakeResolver(HashMap<&'static str, Vec<IpAddr>>);

impl Resolver for FakeResolver {
    fn resolve(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.0
            .get(host)
            .cloned()
            .ok_or_else(|| std::io::Error::other(format!("no such host {host}")))
    }
}

#[test]
fn public_endpoint_rejected_only_when_required() {
    let resolver = FakeResolver(HashMap::from([
        ("public.example", vec!["93.184.216.34".parse().unwrap()]),
        ("collector.observability", vec!["10.1.2.3".parse().unwrap()]),
    ]));
    let base =
        TelemetryConfig::builder().endpoint(Url::parse("http://public.example:4318").unwrap());
    assert!(base.clone().finish().validate_with(&resolver).is_ok());
    match base
        .require_private_endpoint(true)
        .finish()
        .validate_with(&resolver)
    {
        Err(TelemetryError::PublicEndpoint {
            host,
            address,
            flag,
        }) => {
            assert_eq!(host, "public.example");
            assert_eq!(address, "93.184.216.34".parse::<IpAddr>().unwrap());
            assert!(flag.contains("OTEL_REQUIRE_PRIVATE"));
        }
        other => panic!("{other:?}"),
    }
    let private = TelemetryConfig::builder()
        .endpoint(Url::parse("http://collector.observability:4318").unwrap())
        .require_private_endpoint(true)
        .finish();
    assert!(private.validate_with(&resolver).is_ok());
    let unresolved = TelemetryConfig::builder()
        .endpoint(Url::parse("http://nope.invalid:4318").unwrap())
        .require_private_endpoint(true)
        .finish();
    match unresolved.validate_with(&resolver) {
        Err(TelemetryError::InvalidEndpoint { variable, reason }) => {
            assert_eq!(variable, "OTEL_EXPORTER_OTLP_ENDPOINT");
            assert!(reason.contains("could not be resolved"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn mbr_config_validate_maps_to_invalid() {
    let config = TelemetryConfig {
        invalid_endpoints: vec![("OTEL_EXPORTER_OTLP_ENDPOINT", "bad".into())],
        ..TelemetryConfig::default()
    };
    match mbr_config::Validate::validate(&config).unwrap_err() {
        mbr_config::ConfigError::Invalid { field, .. } => assert_eq!(field, "endpoint"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn from_otel_config() {
    let otel = mbr_config::types::OtelConfig {
        endpoint: Some("http://c:4317".into()),
        protocol: mbr_config::types::OtlpProtocol::Grpc,
        service_name: Some("svc".into()),
        log_format: mbr_config::types::LogFormat::Json,
    };
    let config: TelemetryConfig = otel.into();
    assert_eq!(config.endpoint, Some(Url::parse("http://c:4317").unwrap()));
    assert_eq!(config.protocol, Protocol::Grpc);
    assert_eq!(config.service_name, "svc");
    assert_eq!(config.log_format, LogFormat::Json);
}

#[cfg(feature = "config-clap")]
#[test]
fn from_otel_args() {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        otel: mbr_config::args::OtelArgs,
    }
    let cli = Cli::try_parse_from([
        "svc",
        "--otel-endpoint",
        "http://c:4318",
        "--otel-protocol",
        "http/protobuf",
    ])
    .unwrap();
    let config: TelemetryConfig = cli.otel.into();
    assert_eq!(config.endpoint, Some(Url::parse("http://c:4318").unwrap()));
    assert_eq!(config.protocol, Protocol::HttpProtobuf);
}
