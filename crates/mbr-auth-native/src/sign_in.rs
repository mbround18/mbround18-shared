//! One sign-in: the loopback listener and the code exchange (RFC 8252).

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use mbr_auth_core::pkce::{self, Verifier};
use mbr_testkit::RandomSourceExt as _;
use secrecy::{ExposeSecret as _, SecretString};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::NativeAuth;
use crate::error::{NativeAuthError, Result};
use crate::host::error_code;
use crate::saved::Saved;

/// How long the person has.
const WAIT: Duration = Duration::from_secs(600);
/// How long a connection has to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 64;
const PATH: &str = "/signed-in";

/// A sign-in that waits for the person.
///
/// Open [`url`](Self::url) in their browser or show it to them, then call
/// [`finish`](Self::finish). Dropping it gives up.
#[must_use = "nobody is signed in until `finish` returns"]
pub struct SignIn {
    auth: NativeAuth,
    listener: TcpListener,
    url: Url,
    redirect: Url,
    issuer: Url,
    token_endpoint: Url,
    client_id: String,
    state: SecretString,
    verifier: Verifier,
}

impl std::fmt::Debug for SignIn {
    /// Without the address, which contains the state.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn")
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

/// What the browser brought back.
struct Answer {
    code: Option<SecretString>,
    error: Option<String>,
    issuer: Option<String>,
}

impl SignIn {
    pub(crate) async fn start(auth: NativeAuth) -> Result<Self> {
        // Fails now rather than after the person has signed in, if the folder can't be used.
        drop(auth.place.new_file().await?);
        let metadata = auth.host.metadata().await?;
        let registration = metadata
            .registration_endpoint
            .ok_or(NativeAuthError::RegistrationClosed)?;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let redirect =
            Url::parse(&format!("http://127.0.0.1:{port}{PATH}")).map_err(std::io::Error::other)?;
        let client_id = auth
            .host
            .register(&registration, &auth.name, &redirect, &auth.scope)
            .await?;

        let state = URL_SAFE_NO_PAD.encode(auth.random.bytes::<32>());
        let verifier = Verifier::new(&*auth.random);
        let mut url = metadata.authorization_endpoint;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", redirect.as_str())
            .append_pair("scope", &auth.scope)
            .append_pair("resource", auth.resource.as_str())
            .append_pair("state", &state)
            .append_pair("code_challenge", verifier.challenge().as_str())
            .append_pair("code_challenge_method", pkce::METHOD);
        Ok(Self {
            auth,
            listener,
            url,
            redirect,
            issuer: metadata.issuer,
            token_endpoint: metadata.token_endpoint,
            client_id,
            state: state.into(),
            verifier,
        })
    }

    /// Where the person signs in. It works once and only for this program, but don't log it.
    #[must_use]
    pub const fn url(&self) -> &Url {
        &self.url
    }

    /// Waits up to 10 minutes for the person, then saves the tokens for every program that
    /// shares the folder.
    ///
    /// # Errors
    ///
    /// [`Declined`](NativeAuthError::Declined) and [`TimedOut`](NativeAuthError::TimedOut) if the
    /// person didn't sign in; [`WrongIssuer`](NativeAuthError::WrongIssuer) if the answer isn't
    /// from this host; otherwise what went wrong with the host or the folder.
    pub async fn finish(self) -> Result<()> {
        let (mut browser, answer) = tokio::time::timeout(WAIT, self.answer())
            .await
            .map_err(|_| NativeAuthError::TimedOut)??;
        let outcome = self.complete(answer).await;
        let (status, text) = if outcome.is_ok() {
            ("200 OK", "You are signed in. You can close this page.")
        } else {
            (
                "400 Bad Request",
                "The sign-in didn't work. Go back to the program to see why.",
            )
        };
        // The tokens are saved or not, whether or not the browser is still there.
        let _ = tokio::time::timeout(REQUEST_TIMEOUT, reply(&mut browser, status, text)).await;
        outcome
    }

    /// The first request with the right path and state. All others get a 404.
    async fn answer(&self) -> Result<(TcpStream, Answer)> {
        let mut connections = FuturesUnordered::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                    connections.push(self.connection(accepted?.0));
                }
                Some(answer) = connections.next() => {
                    if let Some(answer) = answer {
                        return Ok(answer);
                    }
                }
            }
        }
    }

    async fn connection(&self, mut stream: TcpStream) -> Option<(TcpStream, Answer)> {
        let answer = tokio::time::timeout(REQUEST_TIMEOUT, async {
            let target = request_target(&mut stream).await?;
            let answer = self.parse(&target);
            if answer.is_none() {
                reply(&mut stream, "404 Not Found", "There is nothing here.")
                    .await
                    .ok()?;
            }
            answer
        });
        let answer = answer.await.ok()??;
        Some((stream, answer))
    }

    fn parse(&self, target: &str) -> Option<Answer> {
        let url = self.redirect.join(target).ok()?;
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let ours = url.path() == PATH && get("state")? == self.state.expose_secret();
        ours.then(|| Answer {
            code: get("code").map(Into::into),
            error: get("error"),
            issuer: get("iss"),
        })
    }

    async fn complete(&self, answer: Answer) -> Result<()> {
        // RFC 9207. mbr-auth-server writes its issuer with and without a trailing slash.
        let plain = |issuer: &str| issuer.trim_end_matches('/').to_owned();
        if answer.issuer.as_deref().map(plain) != Some(plain(self.issuer.as_str())) {
            return Err(NativeAuthError::WrongIssuer);
        }
        if let Some(error) = answer.error {
            return Err(if error == "access_denied" {
                NativeAuthError::Declined
            } else {
                let code = error_code(&error);
                NativeAuthError::Refused(code.unwrap_or_else(|| "it gave no reason".into()))
            });
        }
        let code = answer
            .code
            .ok_or_else(|| NativeAuthError::Refused("it sent no code".into()))?;
        let auth = &self.auth;
        let asked = auth.now();
        let tokens = auth
            .host
            .tokens(
                &self.token_endpoint,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code.expose_secret()),
                    ("redirect_uri", self.redirect.as_str()),
                    ("client_id", &self.client_id),
                    ("code_verifier", self.verifier.expose()),
                    ("resource", auth.resource.as_str()),
                ],
            )
            .await?;
        let signed_in = crate::signed_in(self.client_id.clone(), tokens, None, asked);
        let turn = auth.place.turn().await?;
        let file = auth.place.new_file().await?;
        auth.place
            .save(&turn, file, Saved::SignedIn(signed_in))
            .await?;
        tracing::info!(host = %auth.host.origin(), "signed in");
        Ok(())
    }
}

/// Reads a request up to the end of its headers and returns the target of a `GET`.
async fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST || stream.read_buf(&mut request).await.ok()? == 0 {
            return None;
        }
    }
    let line = request.split(|b| *b == b'\r').next()?;
    let mut words = std::str::from_utf8(line).ok()?.split(' ');
    let (method, target) = (words.next()?, words.next()?);
    // Only a path: `//other` or a whole address would replace the host.
    let path = target.starts_with('/') && !target.starts_with("//");
    (method == "GET" && path).then(|| target.to_owned())
}

async fn reply(stream: &mut TcpStream, status: &str, text: &str) -> std::io::Result<()> {
    let answer = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\n\
         content-length: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\n\
         x-content-type-options: nosniff\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
    stream.write_all(answer.as_bytes()).await?;
    stream.shutdown().await
}
