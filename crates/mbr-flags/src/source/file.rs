//! Flags from a TOML or JSON file, optionally watched for changes.

use std::path::{Path, PathBuf};

#[cfg(feature = "watch")]
use futures::stream::BoxStream;
use serde_json::Value;

use super::FlagsSource;
use crate::{FlagValue, FlagsError, Partial, Result};

/// A `.toml` or `.json` file whose top-level keys are flag names.
///
/// With the `watch` feature, [`FlagsSource::changes`] watches the file's parent directory, so
/// editor rename-over writes, delete-then-recreate and Kubernetes `ConfigMap` symlink swaps all
/// trigger a reload.
#[derive(Debug, Clone)]
pub struct FileSource {
    path: PathBuf,
}

#[derive(Clone, Copy)]
enum Format {
    Toml,
    Json,
}

impl FileSource {
    /// A source reading `path`. The format comes from the extension when loading.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The file this source reads.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn format(&self) -> Result<Format> {
        match self.path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("toml") => Ok(Format::Toml),
            Some(e) if e.eq_ignore_ascii_case("json") => Ok(Format::Json),
            _ => Err(FlagsError::UnsupportedFormat {
                path: self.path.clone(),
            }),
        }
    }

    fn parse_error(&self, reason: String) -> FlagsError {
        FlagsError::Parse {
            source_name: "file",
            key: self.path.display().to_string(),
            reason,
        }
    }

    fn load_now(&self) -> Result<Partial> {
        let format = self.format()?;
        let text = std::fs::read_to_string(&self.path).map_err(|source| FlagsError::Read {
            path: self.path.clone(),
            source,
        })?;
        self.parse(format, &text)
    }

    fn parse(&self, format: Format, text: &str) -> Result<Partial> {
        let doc: Value = match format {
            // The `toml` error message quotes the offending line, which may hold a value.
            Format::Toml => toml::from_str(text).map_err(|e| {
                self.parse_error(e.span().map_or_else(
                    || "invalid TOML".to_owned(),
                    |s| format!("invalid TOML at byte {}", s.start),
                ))
            })?,
            Format::Json => serde_json::from_str(text).map_err(|e| {
                self.parse_error(format!(
                    "invalid JSON at line {} column {}",
                    e.line(),
                    e.column()
                ))
            })?,
        };
        match doc {
            Value::Object(m) => Ok(m
                .into_iter()
                .map(|(k, v)| (k, FlagValue::from(v)))
                .collect()),
            _ => Err(self.parse_error("top level is not a table".to_owned())),
        }
    }
}

impl FlagsSource for FileSource {
    fn load(&self) -> impl Future<Output = Result<Partial>> + Send {
        std::future::ready(self.load_now())
    }

    #[cfg(feature = "watch")]
    fn changes(&self) -> Option<BoxStream<'static, ()>> {
        match watch::changes(&self.path) {
            Ok(s) => Some(s),
            Err(e) => {
                let kind = e.kind();
                tracing::warn!(target: "mbr_flags", path = %self.path.display(), error.kind = kind, error = %e, "flags.watch_failed");
                None
            }
        }
    }

    fn name(&self) -> &'static str {
        "file"
    }
}

#[cfg(feature = "watch")]
mod watch {
    use std::path::{Path, PathBuf};

    use futures::StreamExt as _;
    use futures::channel::mpsc;
    use futures::stream::BoxStream;
    use notify::{RecursiveMode, Watcher as _};

    use crate::{FlagsError, Result};

    /// Watch `path`'s parent directory; yield once per event that touches `path`.
    pub(super) fn changes(path: &Path) -> Result<BoxStream<'static, ()>> {
        let abs = std::path::absolute(path).map_err(|e| err(path, &e))?;
        let dir = abs
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let name = abs.file_name().map(ToOwned::to_owned);
        let (tx, rx) = mpsc::unbounded::<()>();
        let mut watcher = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
            let Ok(ev) = ev else { return };
            if ev.kind.is_access() {
                return;
            }
            if ev.paths.iter().any(|p| p.file_name() == name.as_deref()) {
                let _ = tx.unbounded_send(());
            }
        })
        .map_err(|e| err(path, &e))?;
        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .map_err(|e| err(path, &e))?;
        // The watcher lives as long as the stream; dropping the stream stops watching.
        Ok(rx
            .map(move |()| {
                let _keep = &watcher;
            })
            .boxed())
    }

    fn err(path: &Path, e: &dyn std::fmt::Display) -> FlagsError {
        FlagsError::Watch {
            path: path.to_path_buf(),
            reason: e.to_string(),
        }
    }
}
