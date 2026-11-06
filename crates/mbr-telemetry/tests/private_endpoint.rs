//! US5: `validate()` with `require_private_endpoint` refuses public collectors (research R12).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::net::IpAddr;

use mbr_telemetry::{Protocol, Resolver, TelemetryConfig, TelemetryError};
use url::Url;

struct FakeResolver(HashMap<&'static str, Vec<IpAddr>>);

impl FakeResolver {
    fn new(entries: &[(&'static str, &[&str])]) -> Self {
        Self(
            entries
                .iter()
                .map(|(host, ips)| (*host, ips.iter().map(|ip| ip.parse().unwrap()).collect()))
                .collect(),
        )
    }
}

impl Resolver for FakeResolver {
    fn resolve(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.0
            .get(host)
            .cloned()
            .ok_or_else(|| std::io::Error::other(format!("no such host {host}")))
    }
}

/// A resolver that must never be consulted.
struct PanicResolver;

impl Resolver for PanicResolver {
    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
        panic!("resolver called for {host}:{port}");
    }
}

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn require(endpoint: &str) -> TelemetryConfig {
    TelemetryConfig::builder()
        .endpoint(Url::parse(endpoint).unwrap())
        .require_private_endpoint(true)
        .finish()
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn public_hostname_names_host_address_and_flag() {
    let resolver = FakeResolver::new(&[("collector.example.com", &["93.184.216.34"])]);
    let config = TelemetryConfig::from_lookup(
        "APP",
        &env(&[
            (
                "OTEL_EXPORTER_OTLP_ENDPOINT",
                "https://collector.example.com",
            ),
            ("APP_OTEL_REQUIRE_PRIVATE", "true"),
        ]),
    );
    let err = config.validate_with(&resolver).unwrap_err();
    match &err {
        TelemetryError::PublicEndpoint {
            host,
            address,
            flag,
        } => {
            assert_eq!(host, "collector.example.com");
            assert_eq!(*address, ip("93.184.216.34"));
            assert_eq!(flag, "APP_OTEL_REQUIRE_PRIVATE");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(err.code(), "public_endpoint");
    assert_eq!(
        err.to_string(),
        "OTLP endpoint collector.example.com resolves to public address 93.184.216.34; \
         refused because APP_OTEL_REQUIRE_PRIVATE=true"
    );
}

#[test]
fn builder_config_names_a_placeholder_prefix() {
    let resolver = FakeResolver::new(&[("collector.example.com", &["93.184.216.34"])]);
    match require("https://collector.example.com").validate_with(&resolver) {
        Err(TelemetryError::PublicEndpoint { flag, .. }) => {
            assert_eq!(flag, "<PREFIX>_OTEL_REQUIRE_PRIVATE");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn ip_literals_are_judged_without_resolving() {
    for private in [
        "http://10.0.0.5:4317",
        "http://192.168.1.10:4318",
        "http://127.0.0.1:4318",
        "http://169.254.1.1:4318",
        "http://100.64.0.1:4318",
        "http://[fd00::1]:4318",
        "http://[::1]:4318",
        "http://[fe80::1]:4318",
        "http://[::ffff:10.0.0.1]:4318",
    ] {
        assert!(
            require(private).validate_with(&PanicResolver).is_ok(),
            "{private} should pass"
        );
    }
    match require("http://8.8.8.8:4318").validate_with(&PanicResolver) {
        Err(TelemetryError::PublicEndpoint { host, address, .. }) => {
            assert_eq!(host, "8.8.8.8");
            assert_eq!(address, ip("8.8.8.8"));
        }
        other => panic!("{other:?}"),
    }
    match require("http://[2001:db8::1]:4318").validate_with(&PanicResolver) {
        Err(TelemetryError::PublicEndpoint { address, .. }) => {
            assert_eq!(address, ip("2001:db8::1"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_resolved_address_must_be_private() {
    let resolver = FakeResolver::new(&[("mixed.internal", &["10.0.0.5", "8.8.8.8"])]);
    match require("http://mixed.internal:4318").validate_with(&resolver) {
        Err(TelemetryError::PublicEndpoint { address, .. }) => {
            assert_eq!(address, ip("8.8.8.8"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn localhost_and_private_hostnames_pass() {
    let resolver = FakeResolver::new(&[
        ("localhost", &["127.0.0.1", "::1"]),
        ("otel-collector.observability.svc", &["10.96.0.17"]),
    ]);
    assert!(
        require("http://localhost:4318")
            .validate_with(&resolver)
            .is_ok()
    );
    assert!(
        require("http://otel-collector.observability.svc:4317")
            .validate_with(&resolver)
            .is_ok()
    );
}

#[test]
fn unresolvable_host_is_an_invalid_endpoint() {
    let resolver = FakeResolver::new(&[]);
    match require("http://nope.invalid").validate_with(&resolver) {
        Err(TelemetryError::InvalidEndpoint { variable, reason }) => {
            assert_eq!(variable, "OTEL_EXPORTER_OTLP_ENDPOINT");
            assert!(reason.contains("could not be resolved"), "{reason}");
            assert!(!reason.contains("nope"), "reason echoes the host: {reason}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn flag_off_never_resolves() {
    let config = TelemetryConfig::builder()
        .endpoint(Url::parse("https://collector.example.com").unwrap())
        .finish();
    assert!(!config.require_private_endpoint);
    assert!(config.validate_with(&PanicResolver).is_ok());
}

#[test]
fn signal_endpoints_are_checked_too() {
    let resolver = FakeResolver::new(&[
        ("traces.example.com", &["93.184.216.34"]),
        ("collector.internal", &["10.0.0.5"]),
    ]);
    let config = TelemetryConfig::from_lookup(
        "svc",
        &env(&[
            (
                "OTEL_EXPORTER_OTLP_ENDPOINT",
                "http://collector.internal:4318",
            ),
            (
                "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
                "https://traces.example.com/v1/traces",
            ),
            ("SVC_OTEL_REQUIRE_PRIVATE", "1"),
        ]),
    );
    match config.validate_with(&resolver) {
        Err(TelemetryError::PublicEndpoint { host, flag, .. }) => {
            assert_eq!(host, "traces.example.com");
            assert_eq!(flag, "SVC_OTEL_REQUIRE_PRIVATE");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn default_port_follows_protocol_when_url_has_none() {
    struct PortRecorder(std::sync::Mutex<Vec<u16>>);
    impl Resolver for PortRecorder {
        fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
            self.0.lock().unwrap().push(port);
            Ok(vec![ip("10.0.0.5")])
        }
    }
    let recorder = PortRecorder(std::sync::Mutex::new(Vec::new()));
    // `http` without a port: the URL crate's known default (80) wins, as the SDK would use it.
    require("http://collector.internal")
        .validate_with(&recorder)
        .unwrap();
    // A custom scheme carries no known default, so the protocol's OTLP port applies.
    let grpc = TelemetryConfig::builder()
        .endpoint(Url::parse("otlp://collector.internal").unwrap())
        .protocol(Protocol::Grpc)
        .require_private_endpoint(true)
        .finish();
    grpc.validate_with(&recorder).unwrap();
    assert_eq!(*recorder.0.lock().unwrap(), vec![80, 4317]);
}

#[test]
fn mbr_config_validate_maps_public_endpoint_to_invalid() {
    let config = TelemetryConfig::builder()
        .endpoint(Url::parse("http://8.8.8.8:4318").unwrap())
        .require_private_endpoint(true)
        .finish();
    match mbr_config::Validate::validate(&config).unwrap_err() {
        mbr_config::ConfigError::Invalid { field, reason } => {
            assert_eq!(field, "endpoint");
            assert!(reason.contains("8.8.8.8"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
}
