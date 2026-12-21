//! [`Store`]: the Hugging Face hub cache, with our records beside it.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use crate::error::{ModelsError, Result};
use crate::layout::{Env, Folders, ProcessEnv, link_or_copy, relative_blob_link, truthy};
use crate::lock::{self, FileLock, Keyed};
use crate::manifest::{Converter, Kind, Manifest, ModelFile, Source};
use crate::verify::{self, sha256_file, stamp_matches, write_stamp};

/// Reports free bytes on the filesystem holding a path.
pub type FreeSpace = fn(&Path) -> std::io::Result<u64>;

fn fs_free(path: &Path) -> std::io::Result<u64> {
    fs4::available_space(path)
}

/// The model store: a Hugging Face hub cache plus our records (`$HF_HOME/mbr`).
///
/// Cheap to clone; clones share one store.
#[derive(Clone)]
pub struct Store {
    pub(crate) inner: Arc<Inner>,
}

#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub(crate) struct Inner {
    pub(crate) hub: PathBuf,
    pub(crate) records: PathBuf,
    pub(crate) offline: bool,
    pub(crate) keyed: Keyed,
    pub(crate) free_space: FreeSpace,
    #[cfg(feature = "download")]
    pub(crate) http: crate::download::http::Http,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("hub", &self.inner.hub)
            .field("records", &self.inner.records)
            .field("offline", &self.inner.offline)
            .finish_non_exhaustive()
    }
}

/// Builds a [`Store`]; every setting has a default from the environment.
pub struct StoreBuilder {
    env: Arc<dyn Env>,
    hub: Option<PathBuf>,
    records: Option<PathBuf>,
    offline: Option<bool>,
    free_space: FreeSpace,
    #[cfg(feature = "download")]
    pub(crate) net: crate::download::http::NetSettings,
}

impl fmt::Debug for StoreBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreBuilder")
            .field("hub", &self.hub)
            .field("records", &self.records)
            .field("offline", &self.offline)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Settings from the environment (`HF_HOME`, `HF_HUB_CACHE`, `HF_HUB_OFFLINE`, …).
    #[must_use]
    pub fn builder() -> StoreBuilder {
        StoreBuilder {
            env: Arc::new(ProcessEnv),
            hub: None,
            records: None,
            offline: None,
            free_space: fs_free,
            #[cfg(feature = "download")]
            net: crate::download::http::NetSettings::default(),
        }
    }

    /// The hub folder.
    #[must_use]
    pub fn hub(&self) -> &Path {
        &self.inner.hub
    }

    /// Our records folder.
    #[must_use]
    pub fn records(&self) -> &Path {
        &self.inner.records
    }

    /// Whether the store never touches the network.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        self.inner.offline || cfg!(not(feature = "download"))
    }

    /// The entry's repository folder.
    #[must_use]
    pub fn repo_dir(&self, m: &Manifest) -> PathBuf {
        self.inner.hub.join(m.repo_folder())
    }

    /// The entry's snapshot folder, shaped like its repository.
    #[must_use]
    pub fn snapshot_dir(&self, m: &Manifest) -> PathBuf {
        self.repo_dir(m).join("snapshots").join(&m.revision)
    }

    /// Where a file of the entry appears in its snapshot.
    #[must_use]
    pub fn snapshot_file(&self, m: &Manifest, f: &ModelFile) -> PathBuf {
        join_rel(&self.snapshot_dir(m), &f.path)
    }

    /// Where a file's blob lives.
    #[must_use]
    pub fn blob_path(&self, m: &Manifest, f: &ModelFile) -> PathBuf {
        self.repo_dir(m).join("blobs").join(f.blob_name())
    }

    #[cfg_attr(not(feature = "download"), allow(dead_code))]
    pub(crate) fn lock_path(&self, m: &Manifest, f: &ModelFile) -> PathBuf {
        self.inner
            .hub
            .join(".locks")
            .join(m.repo_folder())
            .join(format!("{}.lock", f.blob_name()))
    }

    fn inuse_path(&self, name: &str) -> PathBuf {
        self.inner
            .records
            .join("inuse")
            .join(format!("{name}.lock"))
    }

    fn record_path(&self, name: &str) -> PathBuf {
        self.inner
            .records
            .join("manifests")
            .join(format!("{name}.toml"))
    }

    fn usage_path(&self, name: &str) -> PathBuf {
        self.inner.records.join("usage").join(name)
    }

    /// Opens an installed entry without the network: each file's size is checked, and its
    /// SHA-256 unless a stamp from an earlier hash still matches. Files another tool put in
    /// the hub are adopted once they hash right. The handle keeps the entry in use.
    ///
    /// # Errors
    /// `not_installed`, `size_mismatch`, `checksum_mismatch`, `bad_manifest`, `io`.
    pub async fn open(&self, m: &Manifest) -> Result<Installed> {
        m.validate()?;
        let guard = lock::shared(&self.inuse_path(&m.name)).await?;
        let cancel = CancellationToken::new();
        for f in &m.files {
            match self.check_file(m, f, &cancel).await? {
                FileState::Ready => {}
                FileState::Missing => {
                    return Err(ModelsError::NotInstalled {
                        entry: m.name.clone(),
                        file: f.path.clone(),
                    });
                }
                FileState::Bad(e) => return Err(e),
            }
        }
        self.finish_install(m)?;
        self.touch(&m.name);
        Ok(Installed {
            manifest: Arc::new(m.clone()),
            dir: self.snapshot_dir(m),
            _lock: Arc::new(guard),
        })
    }

    /// Checks one file, linking a verified blob into the snapshot if the link is missing.
    pub(crate) async fn check_file(
        &self,
        m: &Manifest,
        f: &ModelFile,
        cancel: &CancellationToken,
    ) -> Result<FileState> {
        let snap = self.snapshot_file(m, f);
        let blob = self.blob_path(m, f);
        let (path, linked) = if std::fs::metadata(&snap).is_ok() {
            (snap, true)
        } else if std::fs::metadata(&blob).is_ok() {
            (blob, false)
        } else {
            return Ok(FileState::Missing);
        };
        let len = std::fs::metadata(&path)
            .map_err(ModelsError::io(&path))?
            .len();
        if len != f.size {
            return Ok(FileState::Bad(ModelsError::SizeMismatch {
                entry: m.name.clone(),
                file: f.path.clone(),
                expected: f.size,
                actual: len,
            }));
        }
        if !stamp_matches(&self.inner.records, &f.sha256, &path) {
            let (sha, _) = sha256_file(&path, cancel).await?;
            if sha != f.sha256 {
                return Ok(FileState::Bad(ModelsError::ChecksumMismatch {
                    entry: m.name.clone(),
                    file: f.path.clone(),
                }));
            }
            write_stamp(&self.inner.records, &f.sha256, &path);
        }
        if !linked {
            self.link(m, f)?;
        }
        Ok(FileState::Ready)
    }

    /// Moves a verified file into `blobs/`, stamps it and links it into the snapshot.
    pub(crate) fn publish_blob(&self, m: &Manifest, f: &ModelFile, verified: &Path) -> Result<()> {
        let blob = self.blob_path(m, f);
        if let Some(parent) = blob.parent() {
            std::fs::create_dir_all(parent).map_err(ModelsError::io(parent))?;
        }
        std::fs::rename(verified, &blob).map_err(ModelsError::io(&blob))?;
        write_stamp(&self.inner.records, &f.sha256, &blob);
        self.link(m, f)
    }

    pub(crate) fn link(&self, m: &Manifest, f: &ModelFile) -> Result<()> {
        let snap = self.snapshot_file(m, f);
        let target = relative_blob_link(&f.path, f.blob_name());
        link_or_copy(&target, &self.blob_path(m, f), &snap).map_err(ModelsError::io(&snap))
    }

    /// Writes `refs/<branch>` if absent, and saves the manifest in the records.
    pub(crate) fn finish_install(&self, m: &Manifest) -> Result<()> {
        if let Some(branch) = &m.branch {
            let refs = self.repo_dir(m).join("refs").join(branch);
            if std::fs::symlink_metadata(&refs).is_err() {
                write_atomic(&refs, m.revision.as_bytes())?;
            }
        }
        let path = self.record_path(&m.name);
        let text = m.to_toml()?;
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            write_atomic(&path, text.as_bytes())?;
        }
        Ok(())
    }

    fn touch(&self, name: &str) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = write_atomic(&self.usage_path(name), secs.to_string().as_bytes());
    }

    /// The entries recorded in this store, with their size on disk, last use and state.
    /// Cheap: sizes and stamps only, no hashing.
    ///
    /// # Errors
    /// `io` if the records can't be read.
    pub fn list(&self) -> Result<Vec<Listing>> {
        let dir = self.inner.records.join("manifests");
        let mut manifests = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "toml") {
                        if let Ok(Ok(m)) =
                            std::fs::read_to_string(&p).map(|t| Manifest::from_toml(&t))
                        {
                            manifests.push(m);
                        } else {
                            tracing::warn!(path = %p.display(), "skipping an unreadable manifest record");
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(ModelsError::Io {
                    path: dir,
                    source: e,
                });
            }
        }
        manifests.sort_by(|a, b| a.name.cmp(&b.name));
        let mut out: Vec<Listing> = manifests.iter().map(|m| self.listing(m)).collect();
        let present: HashSet<&str> = manifests
            .iter()
            .zip(&out)
            .filter(|(_, l)| l.state == State::Ok)
            .flat_map(|(m, _)| m.files.iter().map(|f| f.sha256.as_str()))
            .collect();
        for (m, l) in manifests.iter().zip(out.iter_mut()) {
            if let (Some(d), State::Ok) = (&m.derived, &l.state) {
                let missing = d
                    .from
                    .iter()
                    .filter(|h| !present.contains(h.as_str()))
                    .count();
                if missing > 0 {
                    l.state = State::Orphaned {
                        missing_sources: missing,
                    };
                }
            }
        }
        Ok(out)
    }

    fn listing(&self, m: &Manifest) -> Listing {
        let mut seen = HashSet::new();
        let (mut size, mut missing, mut damaged) = (0, Vec::new(), Vec::new());
        for f in &m.files {
            let snap = self.snapshot_file(m, f);
            let Ok(md) = std::fs::metadata(&snap) else {
                missing.push(f.path.clone());
                continue;
            };
            let real = std::fs::canonicalize(&snap).unwrap_or_else(|_| snap.clone());
            if seen.insert(real) {
                size += md.len();
            }
            let stamped = verify::stamp_path(&self.inner.records, &f.sha256).exists();
            if md.len() != f.size
                || (stamped && !stamp_matches(&self.inner.records, &f.sha256, &snap))
            {
                damaged.push(f.path.clone());
            }
        }
        let state = if !damaged.is_empty() {
            State::Damaged { files: damaged }
        } else if !missing.is_empty() {
            State::Incomplete { missing }
        } else {
            State::Ok
        };
        let last_used = std::fs::read_to_string(self.usage_path(&m.name))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|s| UNIX_EPOCH + Duration::from_secs(s));
        Listing {
            name: m.name.clone(),
            kind: m.kind,
            repo: match &m.source {
                Source::Huggingface { repo } => repo.clone(),
                _ => format!("local/{}", m.name),
            },
            revision: m.revision.clone(),
            size,
            last_used,
            state,
            converter: m.derived.as_ref().map(|d| d.converter.clone()),
        }
    }

    /// Hashes every file of the entry, stamps the good ones and reports the rest.
    ///
    /// # Errors
    /// `bad_manifest`, `io`.
    pub async fn verify(&self, m: &Manifest) -> Result<VerifyReport> {
        m.validate()?;
        let span = tracing::info_span!("models.verify", entry = %m.name, files = m.files.len(), damaged = tracing::field::Empty);
        async {
            let cancel = CancellationToken::new();
            let mut report = VerifyReport {
                entry: m.name.clone(),
                checked: 0,
                damaged: Vec::new(),
                missing: Vec::new(),
            };
            for f in &m.files {
                let snap = self.snapshot_file(m, f);
                let Ok(md) = std::fs::metadata(&snap) else {
                    report.missing.push(f.path.clone());
                    continue;
                };
                report.checked += 1;
                if md.len() != f.size {
                    report.damaged.push(f.path.clone());
                    continue;
                }
                let (sha, _) = sha256_file(&snap, &cancel).await?;
                if sha == f.sha256 {
                    write_stamp(&self.inner.records, &f.sha256, &snap);
                } else {
                    report.damaged.push(f.path.clone());
                }
            }
            tracing::Span::current().record("damaged", report.damaged.len());
            Ok(report)
        }
        .instrument(span)
        .await
    }

    /// Removes the entry: its snapshot links, the blobs no other snapshot uses, and our
    /// records; an emptied repository folder goes too. Returns the bytes freed.
    ///
    /// # Errors
    /// `in_use` while any [`Installed`] handle (in any process) holds it; `io`.
    pub fn remove(&self, m: &Manifest) -> Result<u64> {
        m.validate()?;
        let Some(_guard) = lock::try_exclusive(&self.inuse_path(&m.name))? else {
            return Err(ModelsError::InUse {
                entry: m.name.clone(),
            });
        };
        let span = tracing::info_span!("models.remove", entry = %m.name, freed_bytes = tracing::field::Empty);
        let _enter = span.enter();
        let snap_dir = self.snapshot_dir(m);
        for f in &m.files {
            let snap = self.snapshot_file(m, f);
            if std::fs::symlink_metadata(&snap).is_ok() {
                std::fs::remove_file(&snap).map_err(ModelsError::io(&snap))?;
            }
            prune_empty(snap.parent(), &snap_dir);
        }
        let _ = std::fs::remove_dir(&snap_dir);
        if let Some(branch) = &m.branch {
            let refs = self.repo_dir(m).join("refs").join(branch);
            if !snap_dir.exists()
                && std::fs::read_to_string(&refs).is_ok_and(|r| r.trim() == m.revision)
            {
                let _ = std::fs::remove_file(&refs);
            }
        }
        let repo = self.repo_dir(m);
        let used = linked_blobs(&repo.join("snapshots"));
        let mut freed = 0;
        for f in &m.files {
            let blob = self.blob_path(m, f);
            if used.contains(f.blob_name()) {
                continue;
            }
            if let Ok(md) = std::fs::metadata(&blob) {
                std::fs::remove_file(&blob).map_err(ModelsError::io(&blob))?;
                freed += md.len();
                let _ = std::fs::remove_file(verify::stamp_path(&self.inner.records, &f.sha256));
            }
        }
        let snapshots_left =
            std::fs::read_dir(repo.join("snapshots")).is_ok_and(|mut rd| rd.next().is_some());
        if !snapshots_left && repo.exists() {
            std::fs::remove_dir_all(&repo).map_err(ModelsError::io(&repo))?;
            let _ = std::fs::remove_dir_all(self.inner.hub.join(".locks").join(m.repo_folder()));
        }
        let _ = std::fs::remove_file(self.record_path(&m.name));
        let _ = std::fs::remove_file(self.usage_path(&m.name));
        span.record("freed_bytes", freed);
        Ok(freed)
    }

    /// One folder of links over several entries (`records/views/<name>`), for consumers
    /// that want files from two repositories side by side. Rebuilt on each call.
    ///
    /// # Errors
    /// `bad_manifest` for a bad name or a path two entries both claim; `io`.
    pub fn view(&self, name: &str, entries: &[&Installed]) -> Result<PathBuf> {
        crate::manifest::check_name(name)?;
        let dir = self.inner.records.join("views").join(name);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(ModelsError::io(&dir))?;
        }
        std::fs::create_dir_all(&dir).map_err(ModelsError::io(&dir))?;
        for inst in entries {
            for f in &inst.manifest.files {
                let dest = join_rel(&dir, &f.path);
                if std::fs::symlink_metadata(&dest).is_ok() {
                    return Err(ModelsError::bad(format!(
                        "view {name}: {} is in more than one entry",
                        f.path
                    )));
                }
                let target = join_rel(&inst.dir, &f.path);
                let real = std::fs::canonicalize(&target).map_err(ModelsError::io(&target))?;
                link_or_copy(&target, &real, &dest).map_err(ModelsError::io(&dest))?;
            }
        }
        Ok(dir)
    }
}

impl StoreBuilder {
    /// Resolves defaults from `env` instead of the process environment (for tests).
    #[must_use]
    pub fn env(mut self, env: impl Env + 'static) -> Self {
        self.env = Arc::new(env);
        self
    }

    /// The hub folder, overriding `HF_HUB_CACHE` and `HF_HOME`.
    #[must_use]
    pub fn hub(mut self, path: impl Into<PathBuf>) -> Self {
        self.hub = Some(path.into());
        self
    }

    /// Our records folder, overriding `$HF_HOME/mbr`.
    #[must_use]
    pub fn records(mut self, path: impl Into<PathBuf>) -> Self {
        self.records = Some(path.into());
        self
    }

    /// Never touch the network (also on when `HF_HUB_OFFLINE` is truthy).
    #[must_use]
    pub const fn offline(mut self, offline: bool) -> Self {
        self.offline = Some(offline);
        self
    }

    /// Replaces the free-space probe (tests).
    #[doc(hidden)]
    #[must_use]
    pub fn free_space(mut self, probe: FreeSpace) -> Self {
        self.free_space = probe;
        self
    }

    /// Builds the store. Creates no folders until something is installed.
    ///
    /// # Errors
    /// With `download`: `unreachable` for an endpoint that isn't a valid URL.
    pub fn finish(self) -> Result<Store> {
        let folders = Folders::resolve(self.env.as_ref());
        let offline = self
            .offline
            .unwrap_or_else(|| truthy(self.env.var("HF_HUB_OFFLINE")));
        #[cfg(feature = "download")]
        let http = crate::download::http::Http::new(self.net, self.env.as_ref(), &folders)?;
        Ok(Store {
            inner: Arc::new(Inner {
                hub: self.hub.unwrap_or(folders.hub),
                records: self.records.unwrap_or(folders.records),
                offline,
                keyed: Keyed::default(),
                free_space: self.free_space,
                #[cfg(feature = "download")]
                http,
            }),
        })
    }
}

/// What [`Store::check_file`] found.
#[derive(Debug)]
pub(crate) enum FileState {
    Ready,
    Missing,
    Bad(ModelsError),
}

/// An entry that has been checked and is held in use until dropped (clones share the hold).
#[derive(Debug, Clone)]
pub struct Installed {
    manifest: Arc<Manifest>,
    dir: PathBuf,
    _lock: Arc<FileLock>,
}

impl Installed {
    /// The snapshot folder, shaped like the entry's repository.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The entry's manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// One file's path, if the entry has it.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<PathBuf> {
        self.manifest
            .file(path)
            .map(|f| join_rel(&self.dir, &f.path))
    }
}

/// One entry in [`Store::list`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Listing {
    /// The manifest's name.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// `org/name`, or `local/<name>`.
    pub repo: String,
    /// The pinned revision.
    pub revision: String,
    /// Bytes on disk, each blob counted once.
    pub size: u64,
    /// The last `open` or `ensure`, if any.
    pub last_used: Option<SystemTime>,
    /// Whether it is usable.
    pub state: State,
    /// For derived entries: the converter that made it.
    pub converter: Option<Converter>,
}

impl Listing {
    /// For a derived entry: whether `expected` differs from the converter that made it.
    #[must_use]
    pub fn stale_against(&self, expected: &Converter) -> bool {
        self.converter.as_ref().is_some_and(|c| c != expected)
    }
}

/// An entry's state in a [`Listing`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum State {
    /// Every file is there with its recorded size and stamp.
    Ok,
    /// Some files are missing.
    Incomplete {
        /// Their paths.
        missing: Vec<String>,
    },
    /// Some files changed since they were verified.
    Damaged {
        /// Their paths.
        files: Vec<String>,
    },
    /// A derived entry whose source files are no longer installed.
    Orphaned {
        /// How many source files are gone.
        missing_sources: usize,
    },
}

/// What [`Store::verify`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VerifyReport {
    /// The manifest's name.
    pub entry: String,
    /// Files hashed.
    pub checked: usize,
    /// Files whose size or hash is wrong.
    pub damaged: Vec<String>,
    /// Files not there.
    pub missing: Vec<String>,
}

impl VerifyReport {
    /// Whether every file is there and intact.
    #[must_use]
    pub const fn is_ok(&self) -> bool {
        self.damaged.is_empty() && self.missing.is_empty()
    }
}

pub(crate) fn join_rel(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(base.to_path_buf(), |p, seg| p.join(seg))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(ModelsError::io(parent))?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(ModelsError::io(&tmp))?;
    std::fs::rename(&tmp, path).map_err(ModelsError::io(path))
}

fn prune_empty(mut dir: Option<&Path>, stop: &Path) {
    while let Some(d) = dir {
        if d == stop || !d.starts_with(stop) || std::fs::remove_dir(d).is_err() {
            return;
        }
        dir = d.parent();
    }
}

/// Blob names that some snapshot link points at.
fn linked_blobs(snapshots: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut stack = vec![snapshots.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            match std::fs::symlink_metadata(&p) {
                Ok(md) if md.is_symlink() => {
                    if let Some(name) = std::fs::read_link(&p)
                        .ok()
                        .and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
                    {
                        out.insert(name);
                    }
                }
                Ok(md) if md.is_dir() => stack.push(p),
                _ => {}
            }
        }
    }
    out
}
