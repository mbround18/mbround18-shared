//! Shared helpers: temporary stores, byte fixtures, and a fake Hugging Face Hub.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::unnecessary_wraps
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mbr_models::{Manifest, ModelFile, Source, Store, StoreBuilder};
use sha2::{Digest, Sha256};

/// A revision for fixture Hugging Face entries.
pub const REV: &str = "0123456789abcdef0123456789abcdef01234567";

/// A temporary hub and records folder.
pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub hub: PathBuf,
    pub records: PathBuf,
}

const fn plenty(_: &Path) -> std::io::Result<u64> {
    Ok(u64::MAX / 2)
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hub = dir.path().join("hub");
        let records = dir.path().join("mbr");
        Self { dir, hub, records }
    }

    /// A builder over this fixture's folders, an empty environment and plenty of space.
    pub fn builder(&self) -> StoreBuilder {
        Store::builder()
            .env(HashMap::<String, String>::new())
            .hub(&self.hub)
            .records(&self.records)
            .free_space(plenty)
    }

    pub fn store(&self) -> Store {
        self.builder().finish().unwrap()
    }

    /// A folder under the fixture holding `files`.
    pub fn files_dir(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let d = self.dir.path().join(name);
        for (path, bytes) in files {
            let p = d.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        d
    }
}

/// Deterministic bytes.
pub fn content(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

pub fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn files_of(files: &[(&str, &[u8])]) -> Vec<ModelFile> {
    files
        .iter()
        .map(|(p, b)| ModelFile::new(*p, b.len() as u64, sha(b)))
        .collect()
}

/// A local entry for `files`.
pub fn local(name: &str, files: &[(&str, &[u8])]) -> Manifest {
    let mut m = Manifest {
        name: name.into(),
        source: Source::Local,
        files: files_of(files),
        ..Manifest::default()
    };
    m.fill_revision();
    m.validate().unwrap();
    m
}

/// A Hugging Face entry for `files` at [`REV`], every file LFS-style (etag = SHA-256).
pub fn hf(name: &str, repo: &str, files: &[(&str, &[u8])]) -> Manifest {
    let mut files = files_of(files);
    for f in &mut files {
        f.etag = Some(f.sha256.clone());
    }
    let m = Manifest {
        name: name.into(),
        revision: REV.into(),
        branch: Some("main".into()),
        source: Source::Huggingface { repo: repo.into() },
        files,
        ..Manifest::default()
    };
    m.validate().unwrap();
    m
}

#[cfg(feature = "download")]
pub mod hub {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    /// Serves a body, honouring `Range: bytes=N-` when `range` is set.
    pub struct Body {
        pub bytes: Vec<u8>,
        pub range: bool,
    }

    impl Respond for Body {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            if self.range
                && let Some(from) = req
                    .headers
                    .get("range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("bytes="))
                    .and_then(|v| v.strip_suffix('-'))
                    .and_then(|v| v.parse::<usize>().ok())
            {
                let total = self.bytes.len();
                return ResponseTemplate::new(206)
                    .insert_header(
                        "content-range",
                        format!("bytes {from}-{}/{total}", total - 1),
                    )
                    .set_body_bytes(self.bytes[from..].to_vec());
            }
            ResponseTemplate::new(200).set_body_bytes(self.bytes.clone())
        }
    }

    /// The Hub (`api`) and the large-file host it redirects to (`cdn`).
    pub struct FakeHub {
        pub api: MockServer,
        pub cdn: MockServer,
    }

    impl FakeHub {
        pub async fn start() -> Self {
            Self {
                api: MockServer::start().await,
                cdn: MockServer::start().await,
            }
        }

        pub fn endpoint(&self) -> String {
            self.api.uri()
        }

        /// `/{repo}/resolve/{rev}/{file}` answers 302 to the CDN, which serves `body`.
        pub async fn serve(&self, repo: &str, rev: &str, file: &str, body: &[u8], range: bool) {
            let cdn_path = format!("/blob/{}", super::sha(body));
            Mock::given(method("GET"))
                .and(path(format!("/{repo}/resolve/{rev}/{file}")))
                .respond_with(
                    ResponseTemplate::new(302)
                        .insert_header("location", format!("{}{cdn_path}", self.cdn.uri()))
                        .insert_header("x-repo-commit", rev),
                )
                .mount(&self.api)
                .await;
            Mock::given(method("GET"))
                .and(path(cdn_path))
                .respond_with(Body {
                    bytes: body.to_vec(),
                    range,
                })
                .mount(&self.cdn)
                .await;
        }

        /// Requests the CDN received for `body`.
        pub async fn cdn_requests(&self, body: &[u8]) -> Vec<Request> {
            let want = format!("/blob/{}", super::sha(body));
            self.cdn
                .received_requests()
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|r| r.url.path() == want)
                .collect()
        }
    }
}
