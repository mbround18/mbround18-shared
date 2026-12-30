//! The token file and its lock.

use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize, Serializer};
use sha2::{Digest as _, Sha256};
use tempfile::NamedTempFile;
use url::Url;

use crate::error::Result;

/// What the file says.
#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum Saved {
    SignedIn(SignedIn),
    /// The host said that the sign-in is over.
    Ended,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SignedIn {
    pub client_id: String,
    #[serde(serialize_with = "expose")]
    pub access_token: SecretString,
    #[serde(serialize_with = "expose_some")]
    pub refresh_token: Option<SecretString>,
    /// Seconds since 1970.
    pub expires_at: u64,
}

fn expose<S: Serializer>(secret: &SecretString, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(secret.expose_secret())
}

#[allow(clippy::ref_option)] // serde's signature
fn expose_some<S: Serializer>(secret: &Option<SecretString>, to: S) -> Result<S::Ok, S::Error> {
    secret
        .as_ref()
        .map(ExposeSecret::expose_secret)
        .serialize(to)
}

/// The place of the file for one host and one resource.
#[derive(Clone)]
pub(crate) struct Place {
    folder: PathBuf,
    /// The file's name without its extension.
    name: String,
}

/// Held while it is this program's turn. Dropping it, or the end of the process, ends the turn.
pub(crate) struct Turn {
    _file: File,
}

impl Place {
    pub(crate) fn new(folder: PathBuf, origin: &Url, resource: &Url) -> Self {
        let hash = hex::encode(Sha256::digest(format!("{origin}\n{resource}")));
        let plain = |c: char| {
            if c.is_ascii_alphanumeric() || ".-".contains(c) {
                c
            } else {
                '_'
            }
        };
        let host: String = origin
            .host_str()
            .unwrap_or_default()
            .chars()
            .map(plain)
            .collect();
        // The host is for people who look into the folder; the hash tells the files apart.
        let name = format!("{}-{}", host.get(..60).unwrap_or(&host), &hash[..32]);
        Self { folder, name }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    fn path(&self, extension: &str) -> PathBuf {
        self.folder.join(format!("{}.{extension}", self.name))
    }

    /// The saved sign-in, or `None` if there never was one. Needs no turn, because the file is
    /// only ever replaced whole.
    pub(crate) async fn read(&self) -> Result<Option<Saved>> {
        let path = self.path("json");
        blocking(move || match std::fs::read(path) {
            // The error is dropped, because it could quote a token.
            Ok(text) => Ok(Some(serde_json::from_slice(&text).unwrap_or(Saved::Ended))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        })
        .await
    }

    /// Waits until no other program is working on this file.
    pub(crate) async fn turn(&self) -> Result<Turn> {
        let place = self.clone();
        blocking(move || {
            place.make_folder()?;
            let mut options = File::options();
            options.create(true).truncate(false).write(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let file = options.open(place.path("lock"))?;
            file.lock()?;
            Ok(Turn { _file: file })
        })
        .await
    }

    /// A new file, readable by its owner only, that [`Self::save`] puts in place.
    pub(crate) async fn new_file(&self) -> Result<NamedTempFile> {
        let place = self.clone();
        blocking(move || {
            place.make_folder()?;
            NamedTempFile::with_prefix_in(".new-", &place.folder)
        })
        .await
    }

    pub(crate) async fn save(&self, _: &Turn, mut file: NamedTempFile, saved: Saved) -> Result<()> {
        let path = self.path("json");
        blocking(move || {
            serde_json::to_writer(&mut file, &saved)?;
            file.flush()?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            Ok(())
        })
        .await
    }

    fn make_folder(&self) -> std::io::Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.folder)
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    Ok(tokio::task::spawn_blocking(work)
        .await
        .map_err(std::io::Error::other)??)
}
