//! `Manifest::pin`: a manifest from a Hugging Face repository at a branch (R3).

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::error::{ModelsError, Result};
use crate::manifest::{Kind, Manifest, ModelFile, Source, is_hex};
use crate::store::Store;

/// Files larger than this are expected to be LFS (with a SHA-256 in the listing); a
/// non-LFS file above it is refused rather than downloaded to hash.
const MAX_SMALL_FILE: u64 = 50 << 20;

impl Manifest {
    /// Pins `repo` at `branch`: the branch's current commit, and every file's size and
    /// SHA-256 (taken from the listing for LFS files; small files are downloaded and hashed).
    /// `only` keeps the paths that equal one of its patterns, where `*` matches any run of
    /// characters; empty keeps every file. A development step: commit the result.
    ///
    /// # Errors
    /// `offline`; `bad_manifest` for a bad name or repository, or no matching files;
    /// `not_found`, `forbidden`, `unreachable`; `cancelled`.
    pub async fn pin(
        store: &Store,
        repo: &str,
        branch: &str,
        name: &str,
        only: &[&str],
    ) -> Result<Self> {
        crate::manifest::check_name(name)?;
        if store.is_offline() {
            return Err(ModelsError::Offline {
                entry: name.to_owned(),
            });
        }
        let http = &store.inner.http;
        let cancel = CancellationToken::new();
        let what = format!("{repo}@{branch}");
        let info_url = http.url(
            ["api", "models"]
                .into_iter()
                .chain(repo.split('/'))
                .chain(["revision", branch]),
        );
        let (info, _) = http.get_json(info_url, &what, &cancel).await?;
        let commit = info
            .get("sha")
            .and_then(serde_json::Value::as_str)
            .filter(|s| is_hex(s, 40))
            .ok_or_else(|| ModelsError::Unreachable {
                what: what.clone(),
                reason: "the revision answer has no commit".into(),
            })?
            .to_owned();
        let mut next = Some({
            let mut u = http.url(
                ["api", "models"]
                    .into_iter()
                    .chain(repo.split('/'))
                    .chain(["tree", &commit]),
            );
            u.query_pairs_mut().append_pair("recursive", "true");
            u
        });
        let mut entries = Vec::new();
        while let Some(url) = next {
            let (page, more) = http.get_json(url, &what, &cancel).await?;
            entries.extend(page.as_array().cloned().unwrap_or_default());
            next = more;
        }
        let mut files = Vec::new();
        for e in &entries {
            if e.get("type").and_then(serde_json::Value::as_str) != Some("file") {
                continue;
            }
            let (Some(path), Some(size), Some(oid)) = (
                e.get("path").and_then(serde_json::Value::as_str),
                e.get("size").and_then(serde_json::Value::as_u64),
                e.get("oid").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            if !only.is_empty() && !only.iter().any(|p| glob(p, path)) {
                continue;
            }
            let lfs = e
                .get("lfs")
                .and_then(|l| l.get("oid"))
                .and_then(serde_json::Value::as_str);
            let mut file = ModelFile::new(path, size, "");
            if let Some(sha) = lfs {
                file.sha256 = sha.to_owned();
                file.etag = Some(sha.to_owned());
            } else {
                if size > MAX_SMALL_FILE {
                    return Err(ModelsError::bad(format!(
                        "{repo}: {path} is large but not LFS"
                    )));
                }
                file.sha256 = small_sha256(store, repo, &commit, path, &cancel).await?;
                file.etag = Some(oid.to_owned());
            }
            files.push(file);
        }
        if files.is_empty() {
            return Err(ModelsError::bad(format!("{repo}@{branch}: no files match")));
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let m = Self {
            name: name.to_owned(),
            kind: Kind::Model,
            revision: commit,
            branch: Some(branch.to_owned()),
            source: Source::Huggingface {
                repo: repo.to_owned(),
            },
            files,
            ..Self::default()
        };
        m.validate()?;
        Ok(m)
    }
}

async fn small_sha256(
    store: &Store,
    repo: &str,
    commit: &str,
    path: &str,
    cancel: &CancellationToken,
) -> Result<String> {
    let what = format!("{repo}: {path}");
    let http = &store.inner.http;
    let resp = http
        .get(http.resolve_url(repo, commit, path), 0, &what, cancel)
        .await?;
    let body = resp.bytes().await.map_err(|e| ModelsError::Unreachable {
        what,
        reason: super::http::transport(&e),
    })?;
    Ok(hex::encode(Sha256::digest(&body)))
}

/// `*` matches any run of characters (slashes included); everything else literally.
fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for p in middle {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn globs() {
        assert!(glob("a.json", "a.json"));
        assert!(!glob("a.json", "b/a.json"));
        assert!(glob("*.json", "b/a.json"));
        assert!(glob("text_encoder/*", "text_encoder/x/y"));
        assert!(glob("a*b*c", "aXbYc"));
        assert!(!glob("a*b*c", "aXcYb"));
        assert!(glob("*", "anything"));
    }
}
