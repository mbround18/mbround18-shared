#![cfg_attr(docsrs, feature(doc_cfg))]
//! Signs a person in to an [`mbr-auth-server`] host from a program on their own computer, such as
//! a command-line tool or a local MCP server, and shares the tokens between programs.
//!
//! ```no_run
//! use mbr_auth_native::{NativeAuth, NativeAuthError};
//!
//! # async fn example(home: std::path::PathBuf) -> Result<(), Box<dyn std::error::Error>> {
//! let auth = NativeAuth::new(
//!     &"https://assets.example.org".parse()?,
//!     "https://assets.example.org/mcp".parse()?,
//!     ["assets:read"],
//!     "Asset tools",
//!     home.join(".config/asset-tools"),
//! )?;
//! let token = match auth.token().await {
//!     Err(NativeAuthError::NeverSignedIn | NativeAuthError::NoLongerSignedIn) => {
//!         let sign_in = auth.sign_in().await?;
//!         println!("Sign in here: {}", sign_in.url());
//!         sign_in.finish().await?;
//!         auth.token().await?
//!     }
//!     other => other?,
//! };
//! // Send `token.expose_secret()` as the bearer token. If the API answers 401:
//! let token = auth.token_after_refusal(&token).await?;
//! # drop(token);
//! # Ok(())
//! # }
//! ```
//!
//! Refresh tokens work once, and using one twice ends the sign-in. Programs that share a folder
//! therefore take turns, across processes too, and a refresh that has begun is finished even if
//! its caller gives up.
//!
//! [`mbr-auth-server`]: https://github.com/mbround18/mbround18-shared/tree/main/crates/mbr-auth-server

mod error;
mod host;
mod saved;
mod sign_in;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use mbr_testkit::{Clock, OsRandom, RandomSource, SystemClock};
use secrecy::{ExposeSecret as _, SecretString};
use url::Url;

pub use error::{NativeAuthError, Result};
pub use sign_in::SignIn;

use host::{Host, Tokens};
use saved::{Place, Saved, SignedIn};

/// Tokens with less time left than this are replaced, in seconds.
const MARGIN: u64 = 60;

/// Tokens for one host and one resource.
///
/// Clones are cheap. Programs that give the same folder, host and resource share one sign-in.
#[derive(Clone)]
pub struct NativeAuth {
    host: Host,
    resource: Url,
    scope: String,
    name: String,
    place: Place,
    clock: Arc<dyn Clock>,
    random: Arc<dyn RandomSource>,
    /// Keeps tasks from each blocking a thread on the file lock.
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for NativeAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeAuth")
            .field("origin", &self.host.origin().as_str())
            .field("resource", &self.resource.as_str())
            .field("folder", &self.place.folder())
            .finish_non_exhaustive()
    }
}

impl NativeAuth {
    /// A program that signs in to the host at `origin` and asks for tokens for `resource`.
    ///
    /// The person sees `program` on the consent page. The tokens are saved in `folder`, which is
    /// created when it is first needed. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// [`InsecureOrigin`](NativeAuthError::InsecureOrigin) unless `origin` is `https`, or `http`
    /// on this computer.
    pub fn new(
        origin: &Url,
        resource: Url,
        scopes: impl IntoIterator<Item = impl Into<String>>,
        program: impl Into<String>,
        folder: impl Into<PathBuf>,
    ) -> Result<Self> {
        let host = Host::new(origin)?;
        let scopes: Vec<String> = scopes.into_iter().map(Into::into).collect();
        Ok(Self {
            place: Place::new(folder.into(), host.origin(), &resource),
            host,
            resource,
            scope: scopes.join(" "),
            name: program.into(),
            clock: Arc::new(SystemClock),
            random: Arc::new(OsRandom),
            turn: Arc::default(),
        })
    }

    /// Replaces the clock, for tests.
    #[must_use]
    pub fn with_clock(mut self, clock: impl Clock + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// Replaces the random source, for tests.
    #[must_use]
    pub fn with_random(mut self, random: impl RandomSource + 'static) -> Self {
        self.random = Arc::new(random);
        self
    }

    /// Starts a sign-in: registers this program with the host and listens for the browser on a
    /// free port of this computer.
    ///
    /// # Errors
    ///
    /// If the host can't be reached or can't be used, or the folder can't be written to.
    pub async fn sign_in(&self) -> Result<SignIn> {
        SignIn::start(self.clone()).await
    }

    /// An access token with some time left. It is refreshed first if it has to be.
    ///
    /// # Errors
    ///
    /// [`NeverSignedIn`](NativeAuthError::NeverSignedIn) and
    /// [`NoLongerSignedIn`](NativeAuthError::NoLongerSignedIn) ask for a new sign-in.
    /// [`Unreachable`](NativeAuthError::Unreachable) and
    /// [`Refused`](NativeAuthError::Refused) keep the one there is.
    pub async fn token(&self) -> Result<SecretString> {
        let saved = self.saved().await?;
        if self.now() + MARGIN <= saved.expires_at {
            return Ok(saved.access_token);
        }
        self.replace(saved.access_token).await
    }

    /// Another token, after the API refused `refused` with a 401.
    ///
    /// If another program has replaced that token already, its new one is returned. Call this
    /// once per request, not in a loop: a second refusal has another reason.
    ///
    /// # Errors
    ///
    /// As for [`token`](Self::token).
    pub async fn token_after_refusal(&self, refused: &SecretString) -> Result<SecretString> {
        self.replace(refused.clone()).await
    }

    /// Runs in a task of its own: once the host has seen the refresh token, the answer has to be
    /// saved, even if the caller is gone.
    async fn replace(&self, old: SecretString) -> Result<SecretString> {
        let this = self.clone();
        tokio::spawn(async move { this.replace_in_turn(&old).await })
            .await
            .map_err(std::io::Error::other)?
    }

    async fn replace_in_turn(&self, old: &SecretString) -> Result<SecretString> {
        let _here = self.turn.lock().await;
        let turn = self.place.turn().await?;
        let saved = self.saved().await?;
        if saved.access_token.expose_secret() != old.expose_secret()
            && self.now() < saved.expires_at
        {
            return Ok(saved.access_token);
        }
        // Before the request: if this fails, the refresh token hasn't been used.
        let file = self.place.new_file().await?;
        let asked = self.now();
        match self.refresh(&saved).await {
            Ok(tokens) => {
                let new = signed_in(saved.client_id, tokens, saved.refresh_token, asked);
                let token = new.access_token.clone();
                self.place.save(&turn, file, Saved::SignedIn(new)).await?;
                tracing::debug!(host = %self.host.origin(), "token refreshed");
                Ok(token)
            }
            Err(NativeAuthError::NoLongerSignedIn) => {
                self.place.save(&turn, file, Saved::Ended).await?;
                tracing::info!(host = %self.host.origin(), "no longer signed in");
                Err(NativeAuthError::NoLongerSignedIn)
            }
            Err(e) => Err(e),
        }
    }

    async fn refresh(&self, saved: &SignedIn) -> Result<Tokens> {
        let refresh_token = saved
            .refresh_token
            .as_ref()
            .ok_or(NativeAuthError::NoLongerSignedIn)?;
        let endpoint = self.host.metadata().await?.token_endpoint;
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose_secret()),
            ("client_id", &saved.client_id),
            ("resource", self.resource.as_str()),
        ];
        self.host
            .tokens(&endpoint, &form)
            .await
            .map_err(|e| match e {
                NativeAuthError::Refused(code)
                    if code == "invalid_grant" || code == "invalid_client" =>
                {
                    NativeAuthError::NoLongerSignedIn
                }
                other => other,
            })
    }

    async fn saved(&self) -> Result<SignedIn> {
        match self.place.read().await? {
            Some(Saved::SignedIn(saved)) => Ok(saved),
            Some(Saved::Ended) => Err(NativeAuthError::NoLongerSignedIn),
            None => Err(NativeAuthError::NeverSignedIn),
        }
    }

    fn now(&self) -> u64 {
        unix(self.clock.now())
    }
}

fn unix(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What to save after an answer to a request sent at `asked`. A host that sends no new refresh
/// token lets the `old` one go on.
fn signed_in(client_id: String, tokens: Tokens, old: Option<SecretString>, asked: u64) -> SignedIn {
    SignedIn {
        client_id,
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token.or(old),
        expires_at: asked.saturating_add(tokens.expires_in),
    }
}
