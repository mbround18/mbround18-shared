//! Build the OTLP exporters and SDK providers for the configured transport.
//!
//! With `otlp` but no transport feature (`metrics-text` or `testing` alone) only [`sampler`] and
//! the fallback [`build_providers`] are live; the rest is kept compiled-out quietly.
#![cfg_attr(
    not(any(feature = "otlp-http", feature = "otlp-grpc")),
    allow(dead_code, unused_imports)
)]

#[cfg(feature = "otlp-http")]
use std::collections::HashMap;

use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};
#[cfg(any(feature = "otlp-http", feature = "otlp-grpc"))]
use secrecy::ExposeSecret as _;
use url::Url;

use crate::config::{Protocol, TelemetryConfig};
use crate::error::{Result, TelemetryError};
use crate::guard::Providers;

const DEFAULT_HTTP: &str = "http://localhost:4318";
const DEFAULT_GRPC: &str = "http://localhost:4317";

#[derive(Clone, Copy)]
pub(crate) enum Signal {
    Traces,
    Metrics,
    Logs,
}

impl Signal {
    const fn name(self) -> &'static str {
        match self {
            Self::Traces => "traces",
            Self::Metrics => "metrics",
            Self::Logs => "logs",
        }
    }

    const fn http_path(self) -> &'static str {
        match self {
            Self::Traces => "/v1/traces",
            Self::Metrics => "/v1/metrics",
            Self::Logs => "/v1/logs",
        }
    }
}

/// The endpoint for `signal`: the per-signal override, else the base endpoint with the signal
/// path appended (HTTP) or as-is (gRPC). The default base is the `OTel` default for the protocol.
pub(crate) fn endpoint_for(config: &TelemetryConfig, signal: Signal) -> String {
    let override_ = match signal {
        Signal::Traces => &config.signal_endpoints.traces,
        Signal::Metrics => &config.signal_endpoints.metrics,
        Signal::Logs => &config.signal_endpoints.logs,
    };
    if let Some(url) = override_ {
        return url.to_string();
    }
    let base = config.endpoint.clone().unwrap_or_else(|| {
        let default = match config.protocol {
            Protocol::HttpProtobuf => DEFAULT_HTTP,
            Protocol::Grpc => DEFAULT_GRPC,
        };
        // Both literals are valid URLs.
        Url::parse(default).unwrap_or_else(|_| unreachable!("default OTLP endpoint is a valid URL"))
    });
    match config.protocol {
        Protocol::Grpc => base.to_string().trim_end_matches('/').to_owned(),
        Protocol::HttpProtobuf => {
            let mut text = base.to_string();
            while text.ends_with('/') {
                text.pop();
            }
            text.push_str(signal.http_path());
            text
        }
    }
}

/// `OTEL_TRACES_SAMPLER` / `_ARG` to an SDK sampler (research R16).
pub(crate) fn sampler(config: &TelemetryConfig) -> Sampler {
    let ratio = config.sampler_arg.unwrap_or(1.0);
    match config.sampler.as_deref() {
        Some("always_on") => Sampler::AlwaysOn,
        Some("always_off") => Sampler::AlwaysOff,
        Some("traceidratio") => Sampler::TraceIdRatioBased(ratio),
        Some("parentbased_always_off") => Sampler::ParentBased(Box::new(Sampler::AlwaysOff)),
        Some("parentbased_traceidratio") => {
            Sampler::ParentBased(Box::new(Sampler::TraceIdRatioBased(ratio)))
        }
        _ => Sampler::ParentBased(Box::new(Sampler::AlwaysOn)),
    }
}

#[cfg(feature = "otlp-http")]
fn headers(config: &TelemetryConfig) -> HashMap<String, String> {
    config
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), v.expose_secret().to_owned()))
        .collect()
}

fn exporter_error(
    signal: Signal,
    source: impl std::error::Error + Send + Sync + 'static,
) -> TelemetryError {
    TelemetryError::Exporter {
        signal: signal.name(),
        source: Box::new(source),
    }
}

#[cfg(feature = "otlp-grpc")]
fn metadata(config: &TelemetryConfig) -> Result<tonic::metadata::MetadataMap> {
    let mut map = http::HeaderMap::new();
    for (name, value) in &config.headers {
        let name = http::HeaderName::from_bytes(name.as_bytes())
            .map_err(|e| exporter_error(Signal::Traces, e))?;
        let value = http::HeaderValue::from_str(value.expose_secret())
            .map_err(|e| exporter_error(Signal::Traces, e))?;
        map.insert(name, value);
    }
    Ok(tonic::metadata::MetadataMap::from_headers(map))
}

#[cfg(any(feature = "otlp-http", feature = "otlp-grpc"))]
struct Exporters {
    traces: Option<opentelemetry_otlp::SpanExporter>,
    metrics: Option<opentelemetry_otlp::MetricExporter>,
    logs: Option<opentelemetry_otlp::LogExporter>,
}

#[cfg(feature = "otlp-http")]
fn http_exporters(config: &TelemetryConfig) -> Result<Exporters> {
    use opentelemetry_otlp::{WithExportConfig as _, WithHttpConfig as _};
    let headers = headers(config);
    let traces = config
        .signals
        .traces
        .then(|| {
            opentelemetry_otlp::SpanExporter::builder()
                .with_http()
                .with_protocol(opentelemetry_otlp::Protocol::HttpBinary)
                .with_endpoint(endpoint_for(config, Signal::Traces))
                .with_headers(headers.clone())
                .build()
                .map_err(|e| exporter_error(Signal::Traces, e))
        })
        .transpose()?;
    let metrics = config
        .signals
        .metrics
        .then(|| {
            opentelemetry_otlp::MetricExporter::builder()
                .with_http()
                .with_protocol(opentelemetry_otlp::Protocol::HttpBinary)
                .with_endpoint(endpoint_for(config, Signal::Metrics))
                .with_headers(headers.clone())
                .build()
                .map_err(|e| exporter_error(Signal::Metrics, e))
        })
        .transpose()?;
    let logs = config
        .signals
        .logs
        .then(|| {
            opentelemetry_otlp::LogExporter::builder()
                .with_http()
                .with_protocol(opentelemetry_otlp::Protocol::HttpBinary)
                .with_endpoint(endpoint_for(config, Signal::Logs))
                .with_headers(headers)
                .build()
                .map_err(|e| exporter_error(Signal::Logs, e))
        })
        .transpose()?;
    Ok(Exporters {
        traces,
        metrics,
        logs,
    })
}

#[cfg(feature = "otlp-grpc")]
fn grpc_exporters(config: &TelemetryConfig) -> Result<Exporters> {
    use opentelemetry_otlp::{WithExportConfig as _, WithTonicConfig as _};
    let metadata = metadata(config)?;
    let traces = config
        .signals
        .traces
        .then(|| {
            opentelemetry_otlp::SpanExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint_for(config, Signal::Traces))
                .with_metadata(metadata.clone())
                .build()
                .map_err(|e| exporter_error(Signal::Traces, e))
        })
        .transpose()?;
    let metrics = config
        .signals
        .metrics
        .then(|| {
            opentelemetry_otlp::MetricExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint_for(config, Signal::Metrics))
                .with_metadata(metadata.clone())
                .build()
                .map_err(|e| exporter_error(Signal::Metrics, e))
        })
        .transpose()?;
    let logs = config
        .signals
        .logs
        .then(|| {
            opentelemetry_otlp::LogExporter::builder()
                .with_tonic()
                .with_endpoint(endpoint_for(config, Signal::Logs))
                .with_metadata(metadata)
                .build()
                .map_err(|e| exporter_error(Signal::Logs, e))
        })
        .transpose()?;
    Ok(Exporters {
        traces,
        metrics,
        logs,
    })
}

#[cfg(any(feature = "otlp-http", feature = "otlp-grpc"))]
fn exporters(config: &TelemetryConfig) -> Result<Exporters> {
    match config.protocol {
        #[cfg(feature = "otlp-http")]
        Protocol::HttpProtobuf => http_exporters(config),
        #[cfg(not(feature = "otlp-http"))]
        Protocol::HttpProtobuf => Err(TelemetryError::FeatureNotCompiled {
            feature: "http/protobuf",
            cargo_feature: "otlp-http",
        }),
        #[cfg(feature = "otlp-grpc")]
        Protocol::Grpc => grpc_exporters(config),
        #[cfg(not(feature = "otlp-grpc"))]
        Protocol::Grpc => Err(TelemetryError::FeatureNotCompiled {
            feature: "grpc",
            cargo_feature: "otlp-grpc",
        }),
    }
}

/// Exporters wrapped in batch processors and providers carrying `resource`.
///
/// # Errors
/// [`TelemetryError::FeatureNotCompiled`] when the configured protocol is not compiled in;
/// [`TelemetryError::Exporter`] when an exporter cannot be built.
#[cfg(any(feature = "otlp-http", feature = "otlp-grpc"))]
pub(crate) fn build_providers(config: &TelemetryConfig, resource: &Resource) -> Result<Providers> {
    let Exporters {
        traces,
        metrics,
        logs,
    } = exporters(config)?;
    let tracer = traces.map(|exporter| {
        SdkTracerProvider::builder()
            .with_resource(resource.clone())
            .with_sampler(sampler(config))
            .with_batch_exporter(exporter)
            .build()
    });
    let meter = metrics.map(|exporter| {
        SdkMeterProvider::builder()
            .with_resource(resource.clone())
            .with_reader(
                PeriodicReader::builder(exporter)
                    .with_interval(config.metrics_interval)
                    .build(),
            )
            .build()
    });
    let logger = logs.map(|exporter| {
        SdkLoggerProvider::builder()
            .with_resource(resource.clone())
            .with_batch_exporter(exporter)
            .build()
    });
    Ok(Providers {
        tracer,
        meter,
        logger,
    })
}

/// No transport compiled: every protocol reports [`TelemetryError::FeatureNotCompiled`].
#[cfg(not(any(feature = "otlp-http", feature = "otlp-grpc")))]
pub(crate) const fn build_providers(
    config: &TelemetryConfig,
    _resource: &Resource,
) -> Result<Providers> {
    Err(match config.protocol {
        Protocol::HttpProtobuf => TelemetryError::FeatureNotCompiled {
            feature: "http/protobuf",
            cargo_feature: "otlp-http",
        },
        Protocol::Grpc => TelemetryError::FeatureNotCompiled {
            feature: "grpc",
            cargo_feature: "otlp-grpc",
        },
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn http_endpoints_get_signal_paths() {
        let config = TelemetryConfig::builder()
            .endpoint(Url::parse("http://collector:4318/").unwrap())
            .finish();
        assert_eq!(
            endpoint_for(&config, Signal::Traces),
            "http://collector:4318/v1/traces"
        );
        assert_eq!(
            endpoint_for(&config, Signal::Metrics),
            "http://collector:4318/v1/metrics"
        );
        assert_eq!(
            endpoint_for(&config, Signal::Logs),
            "http://collector:4318/v1/logs"
        );
        assert_eq!(
            endpoint_for(&TelemetryConfig::default(), Signal::Traces),
            "http://localhost:4318/v1/traces"
        );
    }

    #[test]
    fn grpc_endpoints_are_the_base() {
        let config = TelemetryConfig::builder()
            .endpoint(Url::parse("http://collector:4317").unwrap())
            .protocol(Protocol::Grpc)
            .finish();
        assert_eq!(
            endpoint_for(&config, Signal::Traces),
            "http://collector:4317"
        );
        let default = TelemetryConfig::builder().protocol(Protocol::Grpc).finish();
        assert_eq!(
            endpoint_for(&default, Signal::Logs),
            "http://localhost:4317"
        );
    }

    #[test]
    fn signal_override_wins() {
        let config = TelemetryConfig {
            endpoint: Some(Url::parse("http://base:4318").unwrap()),
            signal_endpoints: crate::config::SignalEndpoints {
                traces: Some(Url::parse("http://traces:4318/v1/traces").unwrap()),
                ..Default::default()
            },
            ..TelemetryConfig::default()
        };
        assert_eq!(
            endpoint_for(&config, Signal::Traces),
            "http://traces:4318/v1/traces"
        );
        assert_eq!(
            endpoint_for(&config, Signal::Metrics),
            "http://base:4318/v1/metrics"
        );
    }

    #[test]
    fn sampler_mapping() {
        let build = |name: Option<&str>, arg: Option<f64>| {
            let config = TelemetryConfig {
                sampler: name.map(str::to_owned),
                sampler_arg: arg,
                ..TelemetryConfig::default()
            };
            format!("{:?}", sampler(&config))
        };
        assert_eq!(build(None, None), "ParentBased(AlwaysOn)");
        assert_eq!(build(Some("always_off"), None), "AlwaysOff");
        assert_eq!(
            build(Some("traceidratio"), Some(0.25)),
            "TraceIdRatioBased(0.25)"
        );
        assert_eq!(
            build(Some("parentbased_traceidratio"), Some(0.5)),
            "ParentBased(TraceIdRatioBased(0.5))"
        );
        assert_eq!(build(Some("bogus"), None), "ParentBased(AlwaysOn)");
    }
}
