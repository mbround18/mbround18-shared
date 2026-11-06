//! `S3Config` from the environment and `BucketPrefix`.

use std::fmt;

use mbr_blob_core::{BlobError, BlobKey, Result};
use mbr_config::{Lookup, ProcessEnv, Resolver};
use secrecy::SecretString;
use url::Url;

/// `bucket` or `bucket/prefix/` as `S3_BUCKET` accepts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BucketPrefix {
    bucket: String,
    prefix: Option<String>,
}

impl BucketPrefix {
    /// Parse `bucket` or `bucket/some/prefix`. The bucket must be 3..=63 chars of `[a-z0-9.-]`,
    /// not start or end with `-` or `.`, and not contain `..`; the prefix follows the `BlobKey`
    /// prefix rules and is normalised to end with `/`.
    ///
    /// # Errors
    /// `Config` for a bad bucket name, `InvalidKey` for a bad prefix.
    pub fn parse(raw: &str) -> Result<Self> {
        let (bucket, prefix) = raw.split_once('/').unwrap_or((raw, ""));
        validate_bucket(bucket)?;
        let prefix = prefix.trim_matches('/');
        let prefix = if prefix.is_empty() {
            None
        } else {
            let p = format!("{prefix}/");
            BlobKey::validate_prefix(&p)?;
            Some(p)
        };
        Ok(Self {
            bucket: bucket.to_owned(),
            prefix,
        })
    }

    /// Bucket name.
    #[must_use]
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// Key prefix ending in `/`, or empty.
    #[must_use]
    pub fn prefix(&self) -> &str {
        self.prefix.as_deref().unwrap_or("")
    }
}

impl fmt::Display for BucketPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.bucket, self.prefix())
    }
}

impl std::str::FromStr for BucketPrefix {
    type Err = BlobError;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

fn validate_bucket(name: &str) -> Result<()> {
    let bad = |why: &str| BlobError::Config(format!("S3_BUCKET {name:?}: {why}"));
    if !(3..=63).contains(&name.len()) {
        return Err(bad("bucket name must be 3 to 63 characters"));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err(bad("bucket name may only contain a-z, 0-9, '.' and '-'"));
    }
    if name.starts_with(['-', '.']) || name.ends_with(['-', '.']) {
        return Err(bad("bucket name must start and end with a letter or digit"));
    }
    if name.contains("..") {
        return Err(bad("bucket name must not contain '..'"));
    }
    Ok(())
}

/// Connection settings for one bucket.
#[derive(Clone)]
pub struct S3Config {
    /// Custom endpoint (`MinIO`, `RustFS`, R2…). `None` means AWS for `region`.
    pub endpoint: Option<Url>,
    /// Endpoint browsers reach; presigned URLs are signed for it when set.
    pub public_endpoint: Option<Url>,
    /// Bucket plus optional key prefix.
    pub bucket: BucketPrefix,
    /// Signing region (default `us-east-1`).
    pub region: String,
    /// Static access key.
    pub access_key_id: String,
    /// Static secret.
    pub secret_access_key: SecretString,
    /// Path-style addressing (`endpoint/bucket/key`); on by default when `endpoint` is set.
    pub path_style: bool,
    /// Allow `http://` endpoints (development only).
    pub allow_http: bool,
    /// Origins for the default CORS rule set (`S3_CORS_ORIGINS`, comma separated).
    pub cors_origins: Vec<String>,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint.as_ref().map(Url::as_str))
            .field(
                "public_endpoint",
                &self.public_endpoint.as_ref().map(Url::as_str),
            )
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("access_key_id", &self.access_key_id)
            .field("path_style", &self.path_style)
            .field("allow_http", &self.allow_http)
            .finish_non_exhaustive()
    }
}

impl S3Config {
    /// Read `S3_*` from the process environment.
    ///
    /// # Errors
    /// See [`S3Config::from_lookup`].
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(ProcessEnv)
    }

    /// Read `S3_ENDPOINT`, `S3_PUBLIC_ENDPOINT`, `S3_BUCKET`, `S3_REGION`, `S3_ACCESS_KEY_ID`,
    /// `S3_SECRET_ACCESS_KEY` (also `_FILE` / `_BASE64`), `S3_ALLOW_HTTP`, `S3_PATH_STYLE` and
    /// `S3_CORS_ORIGINS` from `lookup`.
    ///
    /// # Errors
    /// `Config` naming the variable (never its value) when one is missing or malformed.
    pub fn from_lookup<L: Lookup>(lookup: L) -> Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let cfg = |e: mbr_config::ConfigError| BlobError::Config(e.to_string());
        let url_of = |name: &str| -> Result<Option<Url>> {
            r.string_opt(name)
                .map_err(cfg)?
                .map(|raw| Url::parse(&raw).map_err(|e| BlobError::Config(format!("{name}: {e}"))))
                .transpose()
        };
        let endpoint = url_of("S3_ENDPOINT")?;
        let public_endpoint = url_of("S3_PUBLIC_ENDPOINT")?;
        let bucket = BucketPrefix::parse(&r.string("S3_BUCKET").map_err(cfg)?)?;
        let region = r
            .string_opt("S3_REGION")
            .map_err(cfg)?
            .unwrap_or_else(|| "us-east-1".to_owned());
        let access_key_id = r.string("S3_ACCESS_KEY_ID").map_err(cfg)?;
        let secret_access_key = r.secret("S3_SECRET_ACCESS_KEY").map_err(cfg)?;
        let allow_http = flag(&r, "S3_ALLOW_HTTP", false)?;
        let path_style = flag(&r, "S3_PATH_STYLE", endpoint.is_some())?;
        let cors_origins = r
            .string_opt("S3_CORS_ORIGINS")
            .map_err(cfg)?
            .map(|s| {
                s.split(',')
                    .map(str::trim)
                    .filter(|o| !o.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(ep) = &endpoint
            && ep.scheme() == "http"
            && !allow_http
        {
            return Err(BlobError::Config(
                "S3_ENDPOINT uses http:// but S3_ALLOW_HTTP is not set".into(),
            ));
        }
        Ok(Self {
            endpoint,
            public_endpoint,
            bucket,
            region,
            access_key_id,
            secret_access_key,
            path_style,
            allow_http,
            cors_origins,
        })
    }
}

fn flag<L: Lookup>(r: &Resolver<L>, name: &str, default: bool) -> Result<bool> {
    let Some(raw) = r
        .string_opt(name)
        .map_err(|e| BlobError::Config(e.to_string()))?
    else {
        return Ok(default);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(BlobError::Config(format!(
            "{name} must be a boolean (true/false/1/0)"
        ))),
    }
}
