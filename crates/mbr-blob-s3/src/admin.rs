//! Bucket bootstrap: `ensure_bucket` and `apply_cors`.

use mbr_blob_core::Result;

use crate::S3BlobStore;

/// One CORS rule for `PutBucketCors`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CorsRule {
    /// Origins allowed (`*` or exact origins).
    pub allowed_origins: Vec<String>,
    /// Methods allowed (`GET`, `PUT`, `HEAD`…).
    pub allowed_methods: Vec<String>,
    /// Request headers allowed (`*` for any).
    pub allowed_headers: Vec<String>,
    /// Response headers exposed to the browser.
    pub expose_headers: Vec<String>,
    /// Preflight cache lifetime in seconds.
    pub max_age: u32,
}

impl CorsRule {
    /// `GET`, `PUT`, `HEAD` from `origins`, any header, `ETag` exposed, one hour preflight cache.
    #[must_use]
    pub fn uploads_from(origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            allowed_origins: origins.into_iter().map(Into::into).collect(),
            allowed_methods: ["GET", "PUT", "HEAD"].map(str::to_owned).to_vec(),
            allowed_headers: vec!["*".to_owned()],
            expose_headers: vec!["ETag".to_owned()],
            max_age: 3600,
        }
    }
}

impl S3BlobStore {
    /// Prove the bucket exists (`create = false`) or create it when missing (`create = true`).
    ///
    /// Without the `bucket-admin` feature only `create = false` is supported.
    ///
    /// # Errors
    /// `Config` when the bucket is missing and not created, `Unsupported` for `create = true`
    /// without `bucket-admin`, driver errors classified otherwise.
    pub async fn ensure_bucket(&self, create: bool) -> Result<()> {
        #[cfg(feature = "bucket-admin")]
        {
            return rest::ensure_bucket(self, create).await;
        }
        #[cfg(not(feature = "bucket-admin"))]
        {
            if create {
                return Err(mbr_blob_core::BlobError::Unsupported(
                    "ensure_bucket(true) needs the `bucket-admin` feature",
                ));
            }
            self.list("", None, 1).await.map(drop)
        }
    }

    /// Default CORS rules: [`CorsRule::uploads_from`] with `S3Config::cors_origins`.
    #[must_use]
    pub fn default_cors(&self) -> Vec<CorsRule> {
        if self.cfg.cors_origins.is_empty() {
            return Vec::new();
        }
        vec![CorsRule::uploads_from(
            self.cfg.cors_origins.iter().cloned(),
        )]
    }

    /// Replace the bucket's CORS configuration (`PutBucketCors`).
    ///
    /// # Errors
    /// `Unsupported` without the `bucket-admin` feature; `Config` for a missing bucket or
    /// denied credentials; `Unavailable` for transport failures.
    #[cfg_attr(
        not(feature = "bucket-admin"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn apply_cors(&self, rules: &[CorsRule]) -> Result<()> {
        #[cfg(feature = "bucket-admin")]
        {
            return rest::apply_cors(self, rules).await;
        }
        #[cfg(not(feature = "bucket-admin"))]
        {
            let _ = rules;
            Err(mbr_blob_core::BlobError::Unsupported(
                "apply_cors needs the `bucket-admin` feature",
            ))
        }
    }
}

#[cfg(not(feature = "bucket-admin"))]
use mbr_blob_core::BlobStore as _;

#[cfg(feature = "bucket-admin")]
mod rest {
    use std::time::SystemTime;

    use aws_credential_types::Credentials;
    use aws_sigv4::http_request::{
        PayloadChecksumKind, SignableBody, SignableRequest, SigningSettings, sign,
    };
    use aws_sigv4::sign::v4;
    use base64::Engine as _;
    use mbr_blob_core::{BlobError, Result};
    use secrecy::ExposeSecret as _;
    use sha2::Digest as _;

    use super::CorsRule;
    use crate::S3BlobStore;
    use crate::error::scrub_text;

    pub(super) async fn ensure_bucket(s: &S3BlobStore, create: bool) -> Result<()> {
        let head = request(s, http::Method::HEAD, "", Vec::new()).await?;
        match head.status().as_u16() {
            200 => Ok(()),
            404 if create => {
                let body = location_body(&s.cfg.region);
                let resp = request(s, http::Method::PUT, "", body).await?;
                match resp.status().as_u16() {
                    200 | 409 => Ok(()),
                    code => Err(failed("CreateBucket", code, &body_text(resp).await)),
                }
            }
            404 => Err(BlobError::Config(format!(
                "bucket {:?} does not exist (set create=true or create it)",
                s.cfg.bucket.bucket()
            ))),
            401 | 403 => Err(BlobError::Config(
                "HeadBucket: access denied; check S3_ACCESS_KEY_ID / S3_SECRET_ACCESS_KEY".into(),
            )),
            code => Err(failed("HeadBucket", code, &body_text(head).await)),
        }
    }

    pub(super) async fn apply_cors(s: &S3BlobStore, rules: &[CorsRule]) -> Result<()> {
        let body = cors_body(rules).into_bytes();
        let resp = request(s, http::Method::PUT, "?cors", body).await?;
        match resp.status().as_u16() {
            200 | 204 => Ok(()),
            404 => Err(BlobError::Config(format!(
                "PutBucketCors: bucket {:?} does not exist",
                s.cfg.bucket.bucket()
            ))),
            401 | 403 => Err(BlobError::Config(
                "PutBucketCors: access denied; check S3_ACCESS_KEY_ID / S3_SECRET_ACCESS_KEY"
                    .into(),
            )),
            501 => Err(BlobError::Unsupported(
                "PutBucketCors is not implemented by this backend",
            )),
            code => Err(failed("PutBucketCors", code, &body_text(resp).await)),
        }
    }

    fn failed(op: &str, code: u16, body: &str) -> BlobError {
        let body = scrub_text(body);
        let body: String = body.chars().take(300).collect();
        if (500..600).contains(&code) {
            BlobError::Unavailable(format!("{op}: HTTP {code}").into())
        } else {
            BlobError::Config(format!("{op}: HTTP {code}: {body}"))
        }
    }

    async fn body_text(resp: reqwest::Response) -> String {
        resp.text().await.unwrap_or_default()
    }

    fn location_body(region: &str) -> Vec<u8> {
        if region == "us-east-1" {
            return Vec::new();
        }
        let escaped = quick_xml::escape::escape(region);
        format!(
            "<CreateBucketConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><LocationConstraint>{escaped}</LocationConstraint></CreateBucketConfiguration>"
        )
        .into_bytes()
    }

    fn cors_body(rules: &[CorsRule]) -> String {
        use std::fmt::Write as _;
        let mut xml =
            String::from("<CORSConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">");
        let tag = |xml: &mut String, name: &str, values: &[String]| {
            for v in values {
                let _ = write!(xml, "<{name}>{}</{name}>", quick_xml::escape::escape(v));
            }
        };
        for r in rules {
            xml.push_str("<CORSRule>");
            tag(&mut xml, "AllowedOrigin", &r.allowed_origins);
            tag(&mut xml, "AllowedMethod", &r.allowed_methods);
            tag(&mut xml, "AllowedHeader", &r.allowed_headers);
            tag(&mut xml, "ExposeHeader", &r.expose_headers);
            let _ = write!(xml, "<MaxAgeSeconds>{}</MaxAgeSeconds>", r.max_age);
            xml.push_str("</CORSRule>");
        }
        xml.push_str("</CORSConfiguration>");
        xml
    }

    /// Bucket-level URL: `{endpoint}/{bucket}{suffix}` (path-style) or virtual-hosted.
    fn bucket_url(s: &S3BlobStore, suffix: &str) -> String {
        let bucket = s.cfg.bucket.bucket();
        match &s.cfg.endpoint {
            Some(ep) if s.cfg.path_style => {
                format!("{}/{bucket}{suffix}", ep.as_str().trim_end_matches('/'))
            }
            Some(ep) => {
                let host = ep.host_str().unwrap_or_default();
                let port = ep.port().map(|p| format!(":{p}")).unwrap_or_default();
                format!("{}://{bucket}.{host}{port}/{suffix}", ep.scheme())
            }
            None => format!(
                "https://{bucket}.s3.{}.amazonaws.com/{suffix}",
                s.cfg.region
            ),
        }
    }

    async fn request(
        s: &S3BlobStore,
        method: http::Method,
        suffix: &str,
        body: Vec<u8>,
    ) -> Result<reqwest::Response> {
        let url = bucket_url(s, suffix);
        let sha = sha2::Sha256::digest(&body);
        let sha_hex = sha.iter().fold(String::with_capacity(64), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02x}");
            acc
        });
        let sha_b64 = base64::engine::general_purpose::STANDARD.encode(sha);
        let host = url::Url::parse(&url)
            .ok()
            .and_then(|u| {
                u.host_str().map(|h| {
                    u.port()
                        .map_or_else(|| h.to_owned(), |p| format!("{h}:{p}"))
                })
            })
            .ok_or_else(|| BlobError::Config("S3_ENDPOINT has no host".into()))?;
        let mut headers: Vec<(String, String)> = vec![
            ("host".into(), host),
            ("x-amz-content-sha256".into(), sha_hex),
        ];
        if !body.is_empty() {
            headers.push(("x-amz-checksum-sha256".into(), sha_b64));
            headers.push(("content-type".into(), "application/xml".into()));
        }

        let creds = Credentials::new(
            s.cfg.access_key_id.clone(),
            s.cfg.secret_access_key.expose_secret().to_owned(),
            None,
            None,
            "static",
        );
        let identity = creds.into();
        let mut settings = SigningSettings::default();
        settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
        let params = v4::SigningParams::builder()
            .identity(&identity)
            .region(&s.cfg.region)
            .name("s3")
            .time(SystemTime::now())
            .settings(settings)
            .build()
            .map_err(|e| BlobError::Config(format!("sigv4: {e}")))?;
        let signable = SignableRequest::new(
            method.as_str(),
            &url,
            headers.iter().map(|(k, v)| (k.as_str(), v.as_str())),
            SignableBody::Bytes(&body),
        )
        .map_err(|e| BlobError::Config(format!("sigv4: {e}")))?;
        let (instructions, _sig) = sign(signable, &params.into())
            .map_err(|e| BlobError::Config(format!("sigv4: {e}")))?
            .into_parts();

        let mut req = http::Request::builder()
            .method(method)
            .uri(&url)
            .body(body)
            .map_err(|e| BlobError::Config(format!("request: {e}")))?;
        for (k, v) in headers.iter().filter(|(k, _)| k != "host") {
            req.headers_mut().insert(
                http::HeaderName::from_bytes(k.as_bytes())
                    .map_err(|e| BlobError::Config(format!("header: {e}")))?,
                http::HeaderValue::from_str(v)
                    .map_err(|e| BlobError::Config(format!("header: {e}")))?,
            );
        }
        instructions.apply_to_request_http1x(&mut req);

        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| BlobError::other(scrub_text(&e.to_string())))?;
        let req: reqwest::Request = req
            .try_into()
            .map_err(|e: reqwest::Error| BlobError::other(scrub_text(&e.to_string())))?;
        client
            .execute(req)
            .await
            .map_err(|e| BlobError::Unavailable(scrub_text(&chain(&e)).into()))
    }

    /// `Display` of an error and every source, joined with `: ` (reqwest hides the cause).
    fn chain(e: &(dyn std::error::Error + 'static)) -> String {
        let mut out = e.to_string();
        let mut cur = e.source();
        while let Some(s) = cur {
            out.push_str(": ");
            out.push_str(&s.to_string());
            cur = s.source();
        }
        out
    }
}
