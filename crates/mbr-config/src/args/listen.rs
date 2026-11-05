use std::net::{IpAddr, SocketAddr};

use serde::Serialize;

use crate::types::{DEFAULT_HOST, DEFAULT_PORT, ListenConfig};

/// `--host` / `--port` (`HOST`, `PORT`).
#[derive(clap::Args, Clone, Debug, Default, Serialize)]
#[command(next_help_heading = "Listen")]
pub struct ListenArgs {
    /// Bind address [default: 0.0.0.0]
    #[arg(long, env = "HOST", value_name = "IP")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<IpAddr>,
    /// Listen port [default: 8080]
    #[arg(long, env = "PORT", value_name = "PORT")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl ListenArgs {
    /// `host:port` with the defaults applied.
    #[must_use]
    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(
            self.host.unwrap_or(DEFAULT_HOST),
            self.port.unwrap_or(DEFAULT_PORT),
        )
    }

    /// Convert into the plain struct.
    #[must_use]
    pub fn into_config(self) -> ListenConfig {
        ListenConfig {
            addr: self.socket_addr(),
        }
    }
}
