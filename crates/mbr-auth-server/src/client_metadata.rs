//! Client ID metadata documents (research R7): a `client_id` that is an `https` URL is fetched
//! with a guarded client and used as the client's registration.
//!
//! The guard: `https` only, no redirects, 5-second timeout, 64 KiB cap, and only public
//! addresses, checked after DNS and pinned for the connection so a second lookup can't swap
//! in a private one.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use ipnet::IpNet;
use serde::Deserialize;
use url::Url;

use crate::error::{AuthzError, Result};
use crate::model::{Client, ClientKind, check_client_name, limits};
use crate::redirect;
use crate::store::DynStore;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BYTES: usize = 64 * 1024;
const MIN_CACHE: Duration = Duration::from_secs(300);
const MAX_CACHE: Duration = Duration::from_hours(24);
const STALE_FOR: Duration = Duration::from_secs(3600);

/// Whether `id` names a metadata document: an `https` URL with a path, at most 2,048
/// characters.
pub(crate) fn is_document_id(id: &str) -> bool {
    id.len() <= limits::CLIENT_ID_URL_MAX
        && Url::parse(id).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.path() != "/"
                && u.fragment().is_none()
                && u.username().is_empty()
        })
}

/// Whether `ip` is a public unicast address.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    const BLOCKED: &[&str] = &[
        "0.0.0.0/8",
        "10.0.0.0/8",
        "100.64.0.0/10",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "172.16.0.0/12",
        "192.0.0.0/24",
        "192.0.2.0/24",
        "192.168.0.0/16",
        "198.18.0.0/15",
        "198.51.100.0/24",
        "203.0.113.0/24",
        "224.0.0.0/4",
        "240.0.0.0/4",
        "::/128",
        "::1/128",
        "64:ff9b::/96",
        "100::/64",
        "2001:db8::/32",
        "fc00::/7",
        "fe80::/10",
        "ff00::/8",
    ];
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    };
    !BLOCKED.iter().any(|net| {
        net.parse::<IpNet>()
            .is_ok_and(|net: IpNet| net.contains(&ip))
    })
}

#[derive(Deserialize)]
struct Document {
    client_id: String,
    #[serde(default)]
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    token_endpoint_auth_method: Option<String>,
}

#[derive(Clone)]
struct Cached {
    client: Client,
    fresh_until: SystemTime,
    usable_until: SystemTime,
}

pub(crate) struct Fetcher {
    cache: Mutex<HashMap<String, Cached>>,
    allow_private: bool,
}

impl Fetcher {
    pub(crate) fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            allow_private: false,
        }
    }

    /// Test hook: allow `http` and private addresses (a local mock server).
    pub(crate) fn allowing_private() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            allow_private: true,
        }
    }

    pub(crate) fn accepts(&self, id: &str) -> bool {
        is_document_id(id)
            || (self.allow_private
                && Url::parse(id).is_ok_and(|u| u.scheme() == "http" && u.path() != "/"))
    }

    pub(crate) async fn resolve(
        &self,
        id: &str,
        store: &dyn DynStore,
        now: SystemTime,
    ) -> Result<Client> {
        let cached = self.cache.lock().ok().and_then(|c| c.get(id).cloned());
        if let Some(c) = &cached
            && c.fresh_until > now
        {
            return Ok(c.client.clone());
        }
        match self.fetch(id, now).await {
            Ok((client, max_age)) => {
                store.put_client(&client).await?;
                if let Ok(mut cache) = self.cache.lock() {
                    cache.insert(
                        id.to_owned(),
                        Cached {
                            client: client.clone(),
                            fresh_until: now + max_age,
                            usable_until: now + max_age + STALE_FOR,
                        },
                    );
                }
                Ok(client)
            }
            Err(e) => match cached {
                Some(c) if c.usable_until > now => {
                    tracing::warn!(error = %e, "client metadata refetch failed: using the earlier copy");
                    Ok(c.client)
                }
                _ => Err(e),
            },
        }
    }

    async fn fetch(&self, id: &str, now: SystemTime) -> Result<(Client, Duration)> {
        let url = Url::parse(id).map_err(|_| AuthzError::Fetch("client_id is not a URL"))?;
        let host = url
            .host_str()
            .ok_or(AuthzError::Fetch("client_id has no host"))?
            .to_owned();
        let port = url.port_or_known_default().unwrap_or(443);
        let lookup_host = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((lookup_host.as_str(), port))
            .await
            .map_err(|_| AuthzError::Fetch("client_id host does not resolve"))?
            .collect();
        let addr = addrs
            .iter()
            .copied()
            .find(|a| self.allow_private || is_public(a.ip()))
            .ok_or(AuthzError::Fetch(
                "client_id host resolves only to private addresses",
            ))?;
        if !self.allow_private && addrs.iter().any(|a| !is_public(a.ip())) {
            return Err(AuthzError::Fetch(
                "client_id host resolves to a private address",
            ));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .resolve(&lookup_host, addr)
            .build()
            .map_err(|_| AuthzError::Fetch("could not build the HTTP client"))?;
        let mut response = http
            .get(url.clone())
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|_| AuthzError::Fetch("could not fetch the client metadata document"))?;
        if !response.status().is_success() {
            return Err(AuthzError::Fetch(
                "the client metadata document did not load",
            ));
        }
        let max_age = cache_window(
            response
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
        );
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AuthzError::Fetch("could not read the client metadata document"))?
        {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(AuthzError::Fetch(
                    "the client metadata document is over 64 KiB",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((parse_document(id, host, &body, now)?, max_age))
    }
}

fn parse_document(id: &str, host: String, body: &[u8], now: SystemTime) -> Result<Client> {
    let doc: Document = serde_json::from_slice(body)
        .map_err(|_| AuthzError::Fetch("the client metadata document is not valid JSON"))?;
    if doc.client_id != id {
        return Err(AuthzError::Fetch(
            "the document's client_id does not match its URL",
        ));
    }
    if let Some(method) = &doc.token_endpoint_auth_method
        && method != "none"
    {
        return Err(AuthzError::Fetch("only public clients are supported"));
    }
    if !limits::REDIRECT_URIS.contains(&doc.redirect_uris.len()) {
        return Err(AuthzError::Fetch(
            "the document must list 1–10 redirect_uris",
        ));
    }
    let mut redirect_uris = Vec::new();
    for text in &doc.redirect_uris {
        let uri = Url::parse(text).map_err(|_| AuthzError::Fetch("a redirect_uri is not a URL"))?;
        redirect::check_registrable(&uri)
            .map_err(|_| AuthzError::Fetch("a redirect_uri is not allowed"))?;
        redirect_uris.push(uri);
    }
    let name = match doc.client_name {
        Some(name) => {
            check_client_name(&name)
                .map_err(|_| AuthzError::Fetch("client_name must be 1–100 characters"))?;
            name
        }
        None => host,
    };
    Ok(Client {
        id: id.to_owned(),
        name,
        redirect_uris,
        kind: ClientKind::MetadataDocument,
        created_at: now,
    })
}

/// `Cache-Control: max-age`, clamped to 5 min–24 h; 5 min when absent or `no-store`.
fn cache_window(header: Option<&str>) -> Duration {
    let secs = header
        .into_iter()
        .flat_map(|h| h.split(','))
        .filter_map(|d| d.trim().strip_prefix("max-age="))
        .find_map(|v| v.trim().parse::<u64>().ok());
    secs.map_or(MIN_CACHE, |s| {
        Duration::from_secs(s).clamp(MIN_CACHE, MAX_CACHE)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_ids() {
        assert!(is_document_id("https://app.test/oauth/client.json"));
        assert!(!is_document_id("https://app.test/"));
        assert!(!is_document_id("http://app.test/client.json"));
        assert!(!is_document_id("abc123"));
        assert!(!is_document_id(&format!(
            "https://app.test/{}",
            "x".repeat(2100)
        )));
    }

    #[test]
    fn public_addresses() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.20.0.1",
            "100.64.0.1",
            "169.254.169.254",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "0.0.0.0",
        ] {
            assert!(
                !is_public(private.parse().unwrap_or_else(|_| panic!("{private}"))),
                "{private}"
            );
        }
        for public in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(
                is_public(public.parse().unwrap_or_else(|_| panic!("{public}"))),
                "{public}"
            );
        }
    }

    #[test]
    fn cache_window_is_clamped() {
        assert_eq!(cache_window(None), MIN_CACHE);
        assert_eq!(cache_window(Some("max-age=10")), MIN_CACHE);
        assert_eq!(
            cache_window(Some("public, max-age=3600")),
            Duration::from_secs(3600)
        );
        assert_eq!(cache_window(Some("max-age=999999")), MAX_CACHE);
    }
}
