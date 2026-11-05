use std::path::PathBuf;

use ipnet::IpNet;
use serde::Serialize;

use crate::types::TlsConfig;
use crate::{ConfigError, Result, Validate as _};

/// `--tls-cert`, `--tls-key`, `--tls-redirect-port`, `--proxy-protocol-trusted`.
#[derive(clap::Args, Clone, Debug, Default, Serialize)]
#[command(next_help_heading = "TLS")]
pub struct TlsArgs {
    /// PEM certificate chain; enables TLS together with --tls-key
    #[arg(long, env = "TLS_CERT", value_name = "PATH")]
    #[serde(rename = "cert", skip_serializing_if = "Option::is_none")]
    pub tls_cert: Option<PathBuf>,
    /// PEM private key
    #[arg(long, env = "TLS_KEY", value_name = "PATH", requires = "tls_cert")]
    #[serde(rename = "key", skip_serializing_if = "Option::is_none")]
    pub tls_key: Option<PathBuf>,
    /// Plain-HTTP port that redirects to HTTPS
    #[arg(long, env = "TLS_REDIRECT_PORT", value_name = "PORT")]
    #[serde(rename = "redirect_port", skip_serializing_if = "Option::is_none")]
    pub tls_redirect_port: Option<u16>,
    /// CIDRs allowed to send the PROXY protocol header, comma separated
    #[arg(
        long,
        env = "PROXY_PROTOCOL_TRUSTED",
        value_name = "CIDR,...",
        value_delimiter = ','
    )]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxy_protocol_trusted: Vec<IpNet>,
}

impl TlsArgs {
    /// Both certificate and key were given.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.tls_cert.is_some() && self.tls_key.is_some()
    }

    /// `Ok(None)` when TLS is off; `Ok(Some)` when both paths are set.
    ///
    /// # Errors
    /// `Invalid` when exactly one of cert/key is set (env path; clap already rejects the flag
    /// form), when `--tls-redirect-port` is given without TLS, or when cert and key are the same.
    pub fn into_config(self) -> Result<Option<TlsConfig>> {
        match (self.tls_cert, self.tls_key) {
            (None, None) => {
                if self.tls_redirect_port.is_some() {
                    return Err(ConfigError::invalid(
                        "tls_redirect_port",
                        "requires tls_cert and tls_key",
                    ));
                }
                Ok(None)
            }
            (Some(_), None) => Err(ConfigError::invalid(
                "tls_key",
                "tls_cert and tls_key must both be set",
            )),
            (None, Some(_)) => Err(ConfigError::invalid(
                "tls_cert",
                "tls_cert and tls_key must both be set",
            )),
            (Some(cert), Some(key)) => {
                let config = TlsConfig {
                    cert,
                    key,
                    redirect_port: self.tls_redirect_port,
                    proxy_protocol_trusted: self.proxy_protocol_trusted,
                };
                config.validate()?;
                Ok(Some(config))
            }
        }
    }
}
