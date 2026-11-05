use serde::Serialize;

use crate::types::{LogFormat, OtelConfig, OtlpProtocol};

/// `--otel-endpoint`, `--otel-protocol`, `--service-name`, `--log-format`.
#[derive(clap::Args, Clone, Debug, Default, Serialize)]
#[command(next_help_heading = "Telemetry")]
pub struct OtelArgs {
    /// OTLP collector endpoint; unset disables exporting
    #[arg(
        long = "otel-endpoint",
        env = "OTEL_EXPORTER_OTLP_ENDPOINT",
        value_name = "URL"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// OTLP transport [default: grpc]
    #[arg(
        long = "otel-protocol",
        env = "OTEL_EXPORTER_OTLP_PROTOCOL",
        value_name = "grpc|http/protobuf"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<OtlpProtocol>,
    /// Service name reported in telemetry [default: the crate name]
    #[arg(long = "service-name", env = "OTEL_SERVICE_NAME", value_name = "NAME")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_name: Option<String>,
    /// Console log format [default: text]
    #[arg(long = "log-format", env = "LOG_FORMAT", value_name = "text|json")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_format: Option<LogFormat>,
}

impl OtelArgs {
    /// Convert into the plain struct with defaults applied.
    #[must_use]
    pub fn into_config(self) -> OtelConfig {
        OtelConfig {
            endpoint: self.endpoint,
            protocol: self.protocol.unwrap_or_default(),
            service_name: self.service_name,
            log_format: self.log_format.unwrap_or_default(),
        }
    }
}
