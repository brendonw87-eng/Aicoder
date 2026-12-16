//! The one sign-in GoshCoder performs, and what a stored login is worth.
//!
//! GoshCoder reaches models with an API key, or runs a coding agent the user
//! has installed and signed in to. It does not sign in to a vendor's
//! subscription as that vendor's own program. What is left here is
//! OpenRouter's flow for third-party applications (PKCE in the browser, with
//! a loopback callback), which registers no client and mints an API key the
//! user can see and revoke in their OpenRouter account; requests name
//! GoshCoder as their user agent.
//!
//! The module has no dependency on the terminal UI: callers supply an
//! [`OAuthInteraction`] (the CLI's terminal prompts, or the fullscreen
//! interface's composer). `auth login` and `/login` go through
//! [`OAuthClient::login_and_persist`].
//!
//! How the catalog uses it: a login stored in `auth.json` owns its provider,
//! so it is looked at before any environment key and one that cannot be used
//! never falls back to one. [`stored_login_key`] says whether it can be:
//! nothing is renewed, here or anywhere else in GoshCoder.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fmt,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{
    Method,
    blocking::Client,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

use crate::catalog::{CatalogError, Credential, CredentialStore};

/// The exchange of a code for a key is bounded independently from a model
/// request.
pub const DEFAULT_TOKEN_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The maximum response body of that exchange retained in memory.
pub const MAX_TOKEN_RESPONSE_BYTES: usize = 1024 * 1024;

/// The user agent of every request GoshCoder makes, a sign-in's and a
/// model's alike, so a provider sees that it is GoshCoder asking.
pub const OAUTH_USER_AGENT: &str = concat!("goshcoder/", env!("CARGO_PKG_VERSION"));

/// Result type used by this module.
pub type Result<T> = std::result::Result<T, OAuthError>;

/// Errors intentionally avoid including credential values.
#[derive(Debug)]
pub enum OAuthError {
    Cancelled,
    UnsupportedFlow {
        provider: String,
    },
    InvalidConfiguration(String),
    InvalidUrl(String),
    Transport(String),
    /// The provider refused to exchange the authorization code for a key.
    ExchangeFailed {
        provider: &'static str,
        status: u16,
        detail: String,
    },
    /// The provider answered the exchange with something that holds no key.
    InvalidExchangeResponse {
        provider: &'static str,
    },
    InvalidAuthorizationInput,
    Callback(String),
    Storage(CatalogError),
}

impl fmt::Display for OAuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("OAuth login was cancelled"),
            Self::UnsupportedFlow { provider } => {
                write!(
                    formatter,
                    "no OAuth login flow is available for {provider:?}"
                )
            }
            Self::InvalidConfiguration(message) => formatter.write_str(message),
            Self::InvalidUrl(message) => write!(formatter, "invalid OAuth URL: {message}"),
            Self::Transport(message) => {
                write!(formatter, "OAuth network request failed: {message}")
            }
            Self::ExchangeFailed {
                provider,
                status,
                detail,
            } => write!(
                formatter,
                "{provider} did not exchange the authorization code for a key (status {status}): {detail}; start the login again"
            ),
            Self::InvalidExchangeResponse { provider } => write!(
                formatter,
                "{provider} answered the authorization code with an incomplete or invalid response"
            ),
            Self::InvalidAuthorizationInput => {
                formatter.write_str("no authorization code was provided")
            }
            Self::Callback(message) => {
                write!(formatter, "OAuth loopback callback failed: {message}")
            }
            Self::Storage(error) => write!(formatter, "OAuth credential storage failed: {error}"),
        }
    }
}

impl Error for OAuthError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Storage(error) => Some(error),
            _ => None,
        }
    }
}

/// Cooperative cancellation for prompts and loopback waiting.
#[derive(Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(OAuthError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Environment lookup used for the callback host override.
pub trait OAuthEnvironment: Send + Sync {
    fn value(&self, name: &str) -> Option<String>;
}

impl OAuthEnvironment for BTreeMap<String, String> {
    fn value(&self, name: &str) -> Option<String> {
        self.get(name).filter(|value| !value.is_empty()).cloned()
    }
}

/// Process-backed environment lookup for command-line use.
#[derive(Default)]
pub struct ProcessEnvironment;

impl OAuthEnvironment for ProcessEnvironment {
    fn value(&self, name: &str) -> Option<String> {
        env::var(name).ok().filter(|value| !value.is_empty())
    }
}

/// The providers a login may be stored for in `auth.json` that GoshCoder
/// uses: the one it signs in to, and one another tool does.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum OAuthProviderId {
    OpenRouter,
    Radius,
}

impl OAuthProviderId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter",
            Self::Radius => "radius",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "openrouter" => Some(Self::OpenRouter),
            "radius" => Some(Self::Radius),
            _ => None,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::Radius => "Radius",
        }
    }
}

/// Whether GoshCoder implements a login flow for the provider, or only knows its name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OAuthFlowSupport {
    Implemented,
    MetadataOnly,
}

/// Static provider metadata for login selectors and status views.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProviderMetadata {
    pub id: OAuthProviderId,
    pub display_name: &'static str,
    pub flow_support: OAuthFlowSupport,
}

const PROVIDER_METADATA: &[ProviderMetadata] = &[
    // pi's `auth/oauth/openrouter.ts`: a PKCE browser flow that mints a
    // permanent, user-controlled API key rather than a refreshable token.
    ProviderMetadata {
        id: OAuthProviderId::OpenRouter,
        display_name: "OpenRouter",
        flow_support: OAuthFlowSupport::Implemented,
    },
    // Also `oauth: true` in Go provider metadata, with no flow to port.
    ProviderMetadata {
        id: OAuthProviderId::Radius,
        display_name: "Radius",
        flow_support: OAuthFlowSupport::MetadataOnly,
    },
];

/// Returns every OAuth-marked Go provider, including metadata-only entries.
pub fn provider_metadata() -> &'static [ProviderMetadata] {
    PROVIDER_METADATA
}

/// Looks up OAuth metadata by provider ID.
pub fn metadata_for(provider: OAuthProviderId) -> &'static ProviderMetadata {
    PROVIDER_METADATA
        .iter()
        .find(|metadata| metadata.id == provider)
        .expect("every OAuthProviderId has static metadata")
}

/// Returns the providers GoshCoder has a sign-in for.
pub fn implemented_provider_ids() -> Vec<&'static str> {
    PROVIDER_METADATA
        .iter()
        .filter(|metadata| metadata.flow_support == OAuthFlowSupport::Implemented)
        .map(|metadata| metadata.id.as_str())
        .collect()
}

/// The provider GoshCoder can sign in to under this id, if there is one.
pub fn login_flow(provider_id: &str) -> Option<OAuthProviderId> {
    OAuthProviderId::parse(provider_id)
        .filter(|provider| metadata_for(*provider).flow_support == OAuthFlowSupport::Implemented)
}

/// The key a stored login authenticates requests with, or `None` when the
/// login can no longer be used.
///
/// OpenRouter's is the API key its sign-in minted, which does not expire
/// (pi returns it unchanged where it would refresh a token). Radius's is an
/// access token another tool signed in for and renews; GoshCoder has no flow
/// that could, so the token serves until its expiry and not after.
pub fn stored_login_key(
    provider: OAuthProviderId,
    credential: &Credential,
    now: SystemTime,
) -> Option<&str> {
    let access = credential.access();
    if access.is_empty() {
        return None;
    }
    match provider {
        OAuthProviderId::OpenRouter => Some(access),
        OAuthProviderId::Radius => {
            (unix_millis(now) < credential.expires_at_ms()).then_some(access)
        }
    }
}

fn unix_millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

/// A PKCE verifier and its RFC 7636 S256 challenge.
///
/// The verifier is secret enough to authorize a code exchange and is therefore
/// intentionally not `Debug`.
#[derive(Clone, Eq, PartialEq)]
pub struct PkcePair {
    verifier: String,
    challenge: String,
}

impl PkcePair {
    pub fn verifier(&self) -> &str {
        &self.verifier
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

/// Generates a 32-byte PKCE verifier and the corresponding S256 challenge.
///
/// `uuid` is already a direct dependency with its `v7` feature enabled.
/// Eight v7 UUID samples are hashed to retain at least 256 bits of fresh
/// native CSPRNG material while avoiding a new random-number dependency.
pub fn generate_pkce() -> PkcePair {
    let verifier = URL_SAFE_NO_PAD.encode(random_material(b"goshcoder/oauth/pkce"));
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    PkcePair {
        verifier,
        challenge,
    }
}

/// Generates an opaque value nobody can guess: a callback path, or a token.
pub fn random_state() -> String {
    URL_SAFE_NO_PAD.encode(random_material(b"goshcoder/oauth/state"))
}

fn random_material(domain: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(domain);
    for _ in 0..8 {
        digest.update(Uuid::now_v7().as_bytes());
    }
    digest.finalize().into()
}

/// Finds the authorization code in what was pasted by hand: a complete
/// redirect URI, its query string, or the bare code.
pub fn parse_authorization_input(input: &str) -> Option<String> {
    let value = input.trim();
    if value.is_empty() {
        return None;
    }

    if let Ok(url) = Url::parse(value)
        && !url.scheme().is_empty()
        && url.host_str().is_some()
    {
        return Some(query_value(&url, "code")).filter(|code| !code.is_empty());
    }

    if value.contains("code=") {
        return url::form_urlencoded::parse(value.as_bytes())
            .find(|(name, _)| name == "code")
            .map(|(_, code)| code.into_owned())
            .filter(|code| !code.is_empty());
    }

    Some(value.to_owned())
}

/// The provider's reason when a pasted redirect URL carries `error=` rather
/// than a code.
fn redirect_error(input: &str) -> Option<String> {
    let url = Url::parse(input.trim()).ok()?;
    let error = query_value(&url, "error");
    if error.is_empty() {
        return None;
    }
    let description = query_value(&url, "error_description");
    Some(if description.is_empty() {
        error
    } else {
        description
    })
}

/// The question a sign-in asks while it waits for the browser: for the
/// redirect URL or the code, pasted by hand. `cancellation` is cancelled once
/// the answer is no longer wanted, and a blocking UI must observe it.
#[derive(Clone)]
pub struct OAuthPrompt {
    pub message: String,
    /// An example of what to paste (the redirect URL), not a label.
    pub placeholder: String,
    pub cancellation: CancellationToken,
}

/// Progress data a terminal UI must display without blocking the flow.
///
/// It intentionally does not implement `Debug`: an authorization URL carries
/// the address the code is sent back to.
#[derive(Clone)]
pub struct OAuthEvent {
    pub kind: OAuthEventKind,
    pub message: String,
    pub authorization_url: Option<String>,
    pub instructions: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OAuthEventKind {
    Info,
    AuthorizationUrl,
    Progress,
}

impl OAuthEvent {
    fn info(message: impl Into<String>) -> Self {
        Self {
            kind: OAuthEventKind::Info,
            message: message.into(),
            authorization_url: None,
            instructions: String::new(),
        }
    }

    fn authorization_url(url: &Url) -> Self {
        Self {
            kind: OAuthEventKind::AuthorizationUrl,
            message: String::new(),
            authorization_url: Some(url.as_str().to_owned()),
            instructions: "Complete login in your browser. If the browser is on another machine, paste the final redirect URL here.".to_owned(),
        }
    }

    fn progress(message: impl Into<String>) -> Self {
        Self {
            kind: OAuthEventKind::Progress,
            message: message.into(),
            authorization_url: None,
            instructions: String::new(),
        }
    }
}

/// Abstraction used by OAuth flows to interact with Ratatui, a CLI, or tests.
///
/// `prompt` must return promptly after `prompt.cancellation` is cancelled.
/// That lets a loopback callback win its race with a manual paste prompt.
pub trait OAuthInteraction: Send + Sync {
    fn prompt(&self, prompt: OAuthPrompt) -> Result<String>;
    fn notify(&self, event: OAuthEvent);
}

/// Browser launcher abstraction. Browser launch failure is intentionally
/// non-fatal because the URL is always shown and may be opened elsewhere.
pub trait BrowserOpener: Send + Sync {
    fn open(&self, url: &Url) -> Result<()>;
}

/// Production browser opener using the platform's URL launcher.
#[derive(Default)]
pub struct SystemBrowser;

impl BrowserOpener for SystemBrowser {
    fn open(&self, url: &Url) -> Result<()> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(OAuthError::InvalidUrl(
                "refusing to open a non-HTTP authorization URL".to_owned(),
            ));
        }

        #[cfg(target_os = "windows")]
        let result = Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url.as_str()])
            .spawn();
        #[cfg(target_os = "macos")]
        let result = Command::new("open").arg(url.as_str()).spawn();
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        let result = Command::new("xdg-open").arg(url.as_str()).spawn();

        result
            .map(|_| ())
            .map_err(|error| OAuthError::Transport(format!("could not open browser: {error}")))
    }
}

/// Browser opener suitable for headless use and unit tests.
#[derive(Default)]
pub struct NoopBrowser;

impl BrowserOpener for NoopBrowser {
    fn open(&self, _: &Url) -> Result<()> {
        Ok(())
    }
}

/// A single callback connection may take this long to deliver its request
/// line. Browsers redirect in milliseconds; only a stuck or hostile client
/// needs more.
const CALLBACK_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CALLBACK_REQUEST_LIMIT: usize = 16 * 1024;

/// A validated loopback callback listener. It accepts only the expected
/// path, and returns an escaped, no-store browser response.
///
/// OpenRouter sends no `state` with its redirect, so the path is what a
/// request has to know: the sign-in makes it up at random, and a stray
/// request to the port cannot complete a login.
///
/// Anything one connection does wrong (a malformed or oversized request, a
/// reset socket, a client that never finishes) is answered or dropped and
/// then forgotten: the login keeps waiting for the browser's real callback or
/// the manual paste. Only cancellation ends the wait from here.
pub struct LoopbackCallbackServer {
    listener: TcpListener,
    expected_path: String,
    request_timeout: Duration,
}

impl LoopbackCallbackServer {
    /// Binds a loopback-only callback listener. `localhost` and literal
    /// loopback IPs are accepted; wildcard and remote interfaces are refused.
    pub fn bind(host: &str, port: u16, path: &str) -> Result<Self> {
        if !is_loopback_host(host) {
            return Err(OAuthError::Callback(format!(
                "callback host must be loopback, got {host:?}"
            )));
        }
        if !path.starts_with('/') {
            return Err(OAuthError::Callback(
                "callback path must begin with '/'".to_owned(),
            ));
        }
        let listener = TcpListener::bind((host, port)).map_err(|error| {
            OAuthError::Callback(format!("cannot listen on {host}:{port}: {error}"))
        })?;
        if !listener
            .local_addr()
            .map(|address| address.ip().is_loopback())
            .unwrap_or(false)
        {
            return Err(OAuthError::Callback(
                "callback listener did not bind to loopback".to_owned(),
            ));
        }
        listener.set_nonblocking(true).map_err(|error| {
            OAuthError::Callback(format!("cannot configure callback listener: {error}"))
        })?;
        Ok(Self {
            listener,
            expected_path: path.to_owned(),
            request_timeout: CALLBACK_REQUEST_TIMEOUT,
        })
    }

    /// Bounds how long one connection may take to send its request line.
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        self.listener.local_addr().map_err(|error| {
            OAuthError::Callback(format!("cannot inspect callback address: {error}"))
        })
    }

    /// Accepts and validates at most one pending callback.
    pub fn try_accept(&self, cancellation: &CancellationToken) -> Result<Option<CallbackOutcome>> {
        let (stream, _) = match self.listener.accept() {
            Ok(pair) => pair,
            // A peer that vanished between connect and accept, or a passing
            // resource shortage, is not a reason to abandon the login.
            Err(_) => return Ok(None),
        };
        self.handle_connection(stream, cancellation)
    }

    fn handle_connection(
        &self,
        mut stream: TcpStream,
        cancellation: &CancellationToken,
    ) -> Result<Option<CallbackOutcome>> {
        // macOS and Windows hand out the accepted socket in the listener's
        // non-blocking mode, which would turn the timed reads below into a
        // busy loop and could drop the confirmation page on a full buffer.
        let _ = stream.set_nonblocking(false);
        let request = match read_callback_request(&mut stream, self.request_timeout, cancellation)?
        {
            CallbackRead::Request { line, host } => {
                // A page on another site can reach a loopback port through
                // DNS rebinding; its requests then carry that site's name.
                if host
                    .as_deref()
                    .is_some_and(|host| !is_loopback_authority(host))
                {
                    let _ = write_callback_page(&mut stream, 400, "Unexpected Host header.");
                    return Ok(None);
                }
                line
            }
            CallbackRead::Reject { status, message } => {
                let _ = write_callback_page(&mut stream, status, message);
                return Ok(None);
            }
        };
        let mut fields = request.split_whitespace();
        let method = fields.next().unwrap_or_default();
        let target = fields.next().unwrap_or_default();
        if method != "GET" {
            let _ = write_callback_page(&mut stream, 405, "Only GET callbacks are supported.");
            return Ok(None);
        }

        let Ok(parsed) = Url::parse(&format!("http://localhost{target}")) else {
            let _ = write_callback_page(&mut stream, 400, "Callback request target is invalid.");
            return Ok(None);
        };
        if parsed.path() != self.expected_path {
            let _ = write_callback_page(&mut stream, 404, "Callback route not found.");
            return Ok(None);
        }
        let error = query_value(&parsed, "error");
        if !error.is_empty() {
            let description = query_value(&parsed, "error_description");
            let reason = if description.is_empty() {
                error
            } else {
                description
            };
            let _ = write_callback_page(
                &mut stream,
                400,
                &format!("Sign-in did not complete: {reason}"),
            );
            return Ok(Some(CallbackOutcome::Denied(reason)));
        }
        let code = query_value(&parsed, "code");
        if code.is_empty() {
            let _ = write_callback_page(&mut stream, 400, "Missing authorization code.");
            return Ok(None);
        }
        // The browser waits on this connection while the code is exchanged,
        // so its page reports how the sign-in actually ended.
        Ok(Some(CallbackOutcome::Authorized(PendingCallback {
            code,
            stream,
        })))
    }
}

/// What one valid callback request carried.
pub enum CallbackOutcome {
    /// The provider redirected with a code; the browser is still waiting for
    /// its page.
    Authorized(PendingCallback),
    /// The provider redirected with an error, already shown in the browser.
    Denied(String),
}

/// An authorization code whose browser connection has not been answered yet.
/// Dropping it closes the connection without a page.
///
/// This intentionally avoids `Debug` because `code` is exchangeable for a
/// key.
pub struct PendingCallback {
    pub code: String,
    stream: TcpStream,
}

impl PendingCallback {
    /// Answers the browser with the outcome of the code exchange.
    pub fn finish<T>(mut self, provider: &str, outcome: &Result<T>) {
        let _ = match outcome {
            Ok(_) => write_callback_page(
                &mut self.stream,
                200,
                &format!(
                    "Signed in to {provider}. You can close this window and return to GoshCoder."
                ),
            ),
            // Every error already names its provider.
            Err(error) => write_callback_page(&mut self.stream, 502, &error.to_string()),
        };
    }
}

/// Whether a `Host` header value names this machine, with or without a port.
fn is_loopback_authority(authority: &str) -> bool {
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    };
    is_loopback_host(host)
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .map(|address| address.is_loopback())
            .unwrap_or(false)
}

/// Outcome of reading one callback connection's request line. A rejection
/// carries the response the caller sends, so exactly one response is written
/// per connection.
enum CallbackRead {
    Request {
        line: String,
        /// The `Host` header, checked against DNS rebinding.
        host: Option<String>,
    },
    Reject {
        status: u16,
        message: &'static str,
    },
}

fn read_callback_request(
    stream: &mut TcpStream,
    timeout: Duration,
    cancellation: &CancellationToken,
) -> Result<CallbackRead> {
    if stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .is_err()
    {
        return Ok(CallbackRead::Reject {
            status: 500,
            message: "Callback socket could not be configured.",
        });
    }
    let deadline = Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now);
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        cancellation.check()?;
        // Checked on every pass, not only on idle reads: a client trickling a
        // byte at a time would otherwise keep the login's accept loop busy for
        // as long as it liked.
        if Instant::now() >= deadline {
            return Ok(CallbackRead::Reject {
                status: 408,
                message: "Callback request timed out.",
            });
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                bytes.extend_from_slice(&buffer[..read]);
                if bytes.len() > CALLBACK_REQUEST_LIMIT {
                    return Ok(CallbackRead::Reject {
                        status: 431,
                        message: "Callback request headers are too large.",
                    });
                }
                if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => {
                return Ok(CallbackRead::Reject {
                    status: 400,
                    message: "Callback request could not be read.",
                });
            }
        }
    }
    let Ok(request) = String::from_utf8(bytes) else {
        return Ok(CallbackRead::Reject {
            status: 400,
            message: "Callback request was not UTF-8.",
        });
    };
    match request
        .lines()
        .next()
        .filter(|line| !line.trim().is_empty())
    {
        Some(line) => Ok(CallbackRead::Request {
            line: line.to_owned(),
            host: request.lines().skip(1).find_map(|header| {
                let (name, value) = header.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("host")
                    .then(|| value.trim().to_owned())
            }),
        }),
        None => Ok(CallbackRead::Reject {
            status: 400,
            message: "Callback request was empty.",
        }),
    }
}

fn write_callback_page(stream: &mut TcpStream, status: u16, message: &str) -> io::Result<()> {
    let escaped = escape_html(message);
    let (heading, accent) = if status < 400 {
        ("You're signed in", "#16a34a")
    } else {
        ("Sign-in did not finish", "#dc2626")
    };
    let body = format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width,initial-scale=1\">\
         <title>GoshCoder sign-in</title><style>\
         :root{{color-scheme:light dark;--bg:#f6f7f9;--card:#fff;--fg:#1f2328;--muted:#59636e}}\
         @media (prefers-color-scheme:dark){{:root{{--bg:#0d1117;--card:#161b22;--fg:#e6edf3;--muted:#9198a1}}}}\
         body{{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);\
         color:var(--fg);font:16px/1.5 system-ui,-apple-system,Segoe UI,sans-serif}}\
         main{{max-width:30rem;margin:1rem;padding:2rem 2.25rem;background:var(--card);\
         border-radius:12px;border-top:4px solid {accent};box-shadow:0 1px 3px #0002}}\
         .brand{{font-size:.75rem;letter-spacing:.12em;font-weight:700;color:var(--muted)}}\
         h1{{font-size:1.35rem;margin:.4rem 0 .6rem}}p{{margin:0;color:var(--muted);overflow-wrap:anywhere}}\
         </style><main><div class=brand>GOSHCODER</div><h1>{heading}</h1><p>{escaped}</p></main></html>"
    );
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        status if status >= 500 => "Internal Server Error",
        _ => "Bad Request",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn escape_html(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| match character {
            '&' => "&amp;".chars().collect::<Vec<_>>(),
            '<' => "&lt;".chars().collect::<Vec<_>>(),
            '>' => "&gt;".chars().collect::<Vec<_>>(),
            '"' => "&quot;".chars().collect::<Vec<_>>(),
            '\'' => "&#39;".chars().collect::<Vec<_>>(),
            character => vec![character],
        })
        .collect()
}

fn query_value(url: &Url, name: &str) -> String {
    url.query_pairs()
        .find(|(candidate, _)| candidate == name)
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// What a browser sign-in shows and waits on.
///
/// This intentionally does not implement `Debug`: the authorization URL
/// carries the address the code is sent back to.
pub struct LoopbackLoginRequest {
    /// Names the provider on the browser page and in errors.
    pub provider_name: &'static str,
    pub authorization_url: Url,
    pub redirect_uri: String,
}

fn spawn_manual_prompt(
    interaction: &Arc<dyn OAuthInteraction>,
    prompt: OAuthPrompt,
) -> Result<mpsc::Receiver<Result<String>>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let prompter = interaction.clone();
    thread::Builder::new()
        .name("oauth-manual-code".to_owned())
        .spawn(move || {
            let result = prompter.prompt(prompt);
            let _ = sender.send(result);
        })
        .map_err(|error| {
            OAuthError::Callback(format!("cannot start manual-code prompt: {error}"))
        })?;
    Ok(receiver)
}

/// Runs a browser authorization flow, racing the loopback callback `server`
/// receives against a cancellable manual-paste prompt, and finishes it with
/// `complete`, which exchanges the code. As in pi's callback server, the
/// browser is answered only after the exchange, so its page reports failures
/// too.
pub fn run_loopback_login<T>(
    interaction: Arc<dyn OAuthInteraction>,
    browser: Arc<dyn BrowserOpener>,
    cancellation: &CancellationToken,
    request: LoopbackLoginRequest,
    server: LoopbackCallbackServer,
    complete: impl FnOnce(String) -> Result<T>,
) -> Result<T> {
    interaction.notify(OAuthEvent::authorization_url(&request.authorization_url));
    let _ = browser.open(&request.authorization_url);

    let manual_cancellation = CancellationToken::new();
    let _cancel_manual = CancelOnDrop(manual_cancellation.clone());
    let prompt = OAuthPrompt {
        message: "Waiting for the browser. Or paste the redirect URL / authorization code:"
            .to_owned(),
        placeholder: request.redirect_uri,
        cancellation: manual_cancellation,
    };
    // `None` once the prompt has answered with nothing usable: it is asked
    // once, and the browser callback keeps the login alive.
    let mut manual_receiver = Some(spawn_manual_prompt(&interaction, prompt)?);

    let code = loop {
        cancellation.check()?;
        match server.try_accept(cancellation)? {
            Some(CallbackOutcome::Authorized(pending)) => {
                // The manual prompt is pointless now; stop it before the
                // exchange prints its progress over it.
                drop(_cancel_manual);
                interaction.notify(OAuthEvent::progress(
                    "Browser sign-in received; exchanging the authorization code...",
                ));
                let outcome = complete(pending.code.clone());
                pending.finish(request.provider_name, &outcome);
                return outcome;
            }
            Some(CallbackOutcome::Denied(reason)) => {
                return Err(OAuthError::Callback(format!(
                    "{} sign-in was not authorized in the browser: {reason}",
                    request.provider_name
                )));
            }
            None => {}
        }
        let manual = match manual_receiver.as_ref().map(mpsc::Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => None,
            Some(Ok(result)) => Some(result?),
            Some(Err(TryRecvError::Disconnected)) => {
                manual_receiver = None;
                None
            }
        };
        let Some(input) = manual else {
            thread::sleep(Duration::from_millis(10));
            continue;
        };
        // An empty line, or a stdin that is not a terminal, must not abandon
        // a browser sign-in that is still on its way back.
        if input.trim().is_empty() {
            manual_receiver = None;
            interaction.notify(OAuthEvent::info(
                "Still waiting for the browser sign-in; press Ctrl-C to cancel.",
            ));
            continue;
        }
        if let Some(reason) = redirect_error(&input) {
            return Err(OAuthError::Callback(format!(
                "{} sign-in was not authorized in the browser: {reason}",
                request.provider_name
            )));
        }
        break parse_authorization_input(&input).ok_or(OAuthError::InvalidAuthorizationInput)?;
    };
    interaction.notify(OAuthEvent::progress(
        "Exchanging the authorization code for a key...",
    ));
    complete(code)
}

/// A request the OAuth transport receives. It deliberately has no `Debug`
/// implementation because its body carries an authorization code.
#[derive(Clone)]
pub struct OAuthRequest {
    method: Method,
    url: Url,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    timeout: Duration,
}

impl OAuthRequest {
    pub fn method(&self) -> &Method {
        &self.method
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

/// A bounded OAuth HTTP response.
pub struct OAuthResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Injectable transport for the code exchange.
///
/// A runtime that has an async executor may implement this trait with true
/// in-flight cancellation. The included blocking reqwest transport checks
/// cancellation before and after a request and bounds every request by its
/// configured timeout.
pub trait OAuthTransport: Send + Sync {
    fn execute(
        &self,
        request: OAuthRequest,
        cancellation: &CancellationToken,
    ) -> Result<OAuthResponse>;
}

/// Production transport using the existing blocking `reqwest` dependency.
#[derive(Clone)]
pub struct ReqwestOAuthTransport {
    client: Client,
}

impl ReqwestOAuthTransport {
    pub fn new() -> Result<Self> {
        Client::builder()
            .user_agent(OAUTH_USER_AGENT)
            .build()
            .map(|client| Self { client })
            .map_err(|error| {
                OAuthError::Transport(format!("cannot build OAuth HTTP client: {error}"))
            })
    }

    pub fn with_client(client: Client) -> Self {
        Self { client }
    }
}

impl OAuthTransport for ReqwestOAuthTransport {
    fn execute(
        &self,
        request: OAuthRequest,
        cancellation: &CancellationToken,
    ) -> Result<OAuthResponse> {
        cancellation.check()?;
        let mut headers = HeaderMap::new();
        for (name, value) in &request.headers {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                OAuthError::InvalidConfiguration(format!("invalid OAuth request header {name:?}"))
            })?;
            let value = HeaderValue::from_str(value).map_err(|_| {
                OAuthError::InvalidConfiguration(format!(
                    "invalid OAuth request value for header {:?}",
                    name.as_str()
                ))
            })?;
            headers.insert(name, value);
        }
        let mut response = self
            .client
            .request(request.method, request.url)
            .headers(headers)
            .body(request.body)
            .timeout(request.timeout)
            .send()
            .map_err(|error| OAuthError::Transport(error.to_string()))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        response
            .by_ref()
            .take((MAX_TOKEN_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut body)
            .map_err(|error| {
                OAuthError::Transport(format!("cannot read OAuth response: {error}"))
            })?;
        body.truncate(MAX_TOKEN_RESPONSE_BYTES);
        cancellation.check()?;
        Ok(OAuthResponse { status, body })
    }
}

/// The human-readable part of an error body. Providers disagree on the
/// shape (`error_description`, `{"error":{"message"}}`, `message`, a bare
/// `error` string), so they are tried in the order pi's `errorDetail` uses,
/// and anything else falls back to the raw text.
fn error_detail(body: &[u8]) -> Option<String> {
    let value = serde_json::from_slice::<Value>(body).ok()?;
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    text(value.get("error_description"))
        .or_else(|| text(value.get("error").and_then(|error| error.get("message"))))
        .or_else(|| text(value.get("message")))
        .or_else(|| text(value.get("error")))
}

fn truncate_response(body: &[u8], limit: usize) -> String {
    let detail = error_detail(body);
    let body = match &detail {
        Some(detail) => detail.clone(),
        None => String::from_utf8_lossy(body).into_owned(),
    };
    // A multi-line HTML or JSON dump reads as noise on one terminal line.
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text = body.trim().chars();
    let truncated: String = text.by_ref().take(limit).collect();
    if text.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

fn append_query(url: &Url, fields: &[(&str, &str)]) -> Url {
    let mut url = url.clone();
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        for (name, value) in fields {
            query.append_pair(name, value);
        }
    }
    url
}

/// URLs used by the sign-in.
///
/// Every field is public so integration tests can point a flow at a local
/// fake server without changing global process state.
#[derive(Clone)]
pub struct OAuthEndpoints {
    pub openrouter_authorize_url: Url,
    pub openrouter_key_url: Url,
}

impl Default for OAuthEndpoints {
    fn default() -> Self {
        Self {
            openrouter_authorize_url: fixed_url("https://openrouter.ai/auth"),
            openrouter_key_url: fixed_url("https://openrouter.ai/api/v1/auth/keys"),
        }
    }
}

fn fixed_url(value: &str) -> Url {
    Url::parse(value).expect("compiled OAuth endpoint must be a valid URL")
}

/// Reusable blocking sign-in client.
///
/// It has no global mutable endpoint state: tests can create a separate
/// instance with a fake transport and endpoint configuration.
pub struct OAuthClient {
    transport: Arc<dyn OAuthTransport>,
    browser: Arc<dyn BrowserOpener>,
    endpoints: OAuthEndpoints,
}

impl OAuthClient {
    pub fn new(
        transport: Arc<dyn OAuthTransport>,
        browser: Arc<dyn BrowserOpener>,
        endpoints: OAuthEndpoints,
    ) -> Self {
        Self {
            transport,
            browser,
            endpoints,
        }
    }

    /// Builds the production client using only existing dependencies.
    pub fn system() -> Result<Self> {
        Ok(Self::new(
            Arc::new(ReqwestOAuthTransport::new()?),
            Arc::new(SystemBrowser),
            OAuthEndpoints::default(),
        ))
    }

    /// Starts a provider login but leaves persistence under caller control.
    pub fn login(
        &self,
        provider: OAuthProviderId,
        interaction: Arc<dyn OAuthInteraction>,
        environment: &dyn OAuthEnvironment,
        cancellation: &CancellationToken,
    ) -> Result<Credential> {
        cancellation.check()?;
        match provider {
            OAuthProviderId::OpenRouter => {
                self.login_openrouter(interaction, environment, cancellation)
            }
            OAuthProviderId::Radius => Err(OAuthError::UnsupportedFlow {
                provider: provider.as_str().to_owned(),
            }),
        }
    }

    /// Runs login and persists the exact `auth.json` credential shape through
    /// the existing store.
    pub fn login_and_persist(
        &self,
        provider: OAuthProviderId,
        store: &CredentialStore,
        interaction: Arc<dyn OAuthInteraction>,
        environment: &dyn OAuthEnvironment,
        cancellation: &CancellationToken,
    ) -> Result<Credential> {
        let credential = self.login(provider, interaction, environment, cancellation)?;
        store
            .put(provider.as_str(), credential)
            .map_err(OAuthError::Storage)
    }

    fn post_json(
        &self,
        url: &Url,
        payload: Value,
        cancellation: &CancellationToken,
    ) -> Result<OAuthResponse> {
        let body = serde_json::to_vec(&payload).map_err(|_| {
            OAuthError::InvalidConfiguration("could not encode OAuth JSON request".to_owned())
        })?;
        self.transport.execute(
            OAuthRequest {
                method: Method::POST,
                url: url.clone(),
                headers: BTreeMap::from([
                    ("Content-Type".to_owned(), "application/json".to_owned()),
                    ("Accept".to_owned(), "application/json".to_owned()),
                    ("User-Agent".to_owned(), OAUTH_USER_AGENT.to_owned()),
                ]),
                body,
                timeout: DEFAULT_TOKEN_REQUEST_TIMEOUT,
            },
            cancellation,
        )
    }
}

fn callback_host(environment: &dyn OAuthEnvironment) -> String {
    environment
        .value("GOSHCODER_OAUTH_CALLBACK_HOST")
        .or_else(|| environment.value("PI_OAUTH_CALLBACK_HOST"))
        .unwrap_or_else(|| "127.0.0.1".to_owned())
}

/// pi stores OpenRouter's permanent key with `Number.MAX_SAFE_INTEGER` as its
/// expiry; the same value keeps `auth.json` interchangeable.
const OPENROUTER_KEY_EXPIRES_MS: i64 = 9_007_199_254_740_991;

impl OAuthClient {
    fn login_openrouter(
        &self,
        interaction: Arc<dyn OAuthInteraction>,
        environment: &dyn OAuthEnvironment,
        cancellation: &CancellationToken,
    ) -> Result<Credential> {
        let pkce = generate_pkce();
        // OpenRouter sends no `state`; the random path keeps stray requests
        // from completing the sign-in, and the port is whatever is free.
        let path = format!("/oauth/callback/{}", random_state());
        let host = callback_host(environment);
        let server = LoopbackCallbackServer::bind(&host, 0, &path)?;
        let port = server.local_addr()?.port();
        let redirect_host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        let redirect_uri = format!("http://{redirect_host}:{port}{path}");
        let authorization_url = append_query(
            &self.endpoints.openrouter_authorize_url,
            &[
                ("callback_url", redirect_uri.as_str()),
                ("code_challenge", pkce.challenge()),
                ("code_challenge_method", "S256"),
            ],
        );
        run_loopback_login(
            interaction,
            self.browser.clone(),
            cancellation,
            LoopbackLoginRequest {
                provider_name: OAuthProviderId::OpenRouter.display_name(),
                authorization_url,
                redirect_uri,
            },
            server,
            |code| self.exchange_openrouter_code(&code, pkce.verifier(), cancellation),
        )
    }

    fn exchange_openrouter_code(
        &self,
        code: &str,
        verifier: &str,
        cancellation: &CancellationToken,
    ) -> Result<Credential> {
        let provider = OAuthProviderId::OpenRouter.display_name();
        let response = self.post_json(
            &self.endpoints.openrouter_key_url,
            json!({
                "code": code,
                "code_verifier": verifier,
                "code_challenge_method": "S256",
            }),
            cancellation,
        )?;
        if !(200..300).contains(&response.status) {
            return Err(OAuthError::ExchangeFailed {
                provider,
                status: response.status,
                detail: truncate_response(&response.body, 300),
            });
        }
        let key = serde_json::from_slice::<Value>(&response.body)
            .ok()
            .and_then(|body| body.get("key").and_then(Value::as_str).map(str::to_owned))
            .filter(|key| !key.is_empty())
            .ok_or(OAuthError::InvalidExchangeResponse { provider })?;
        Ok(Credential::oauth(key, "", OPENROUTER_KEY_EXPIRES_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        net::{Shutdown, TcpStream},
        sync::Mutex,
    };

    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    struct FakeTransport {
        requests: Mutex<Vec<OAuthRequest>>,
        responses: Mutex<VecDeque<Result<OAuthResponse>>>,
    }

    impl FakeTransport {
        fn with_responses(responses: impl IntoIterator<Item = OAuthResponse>) -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                responses: Mutex::new(responses.into_iter().map(Ok).collect()),
            }
        }

        fn requests(&self) -> Vec<OAuthRequest> {
            lock_unpoisoned(&self.requests).clone()
        }
    }

    impl OAuthTransport for FakeTransport {
        fn execute(
            &self,
            request: OAuthRequest,
            cancellation: &CancellationToken,
        ) -> Result<OAuthResponse> {
            cancellation.check()?;
            lock_unpoisoned(&self.requests).push(request);
            lock_unpoisoned(&self.responses)
                .pop_front()
                .unwrap_or_else(|| {
                    Err(OAuthError::Transport(
                        "test transport received an unexpected request".to_owned(),
                    ))
                })
        }
    }

    fn response(status: u16, body: impl Into<Vec<u8>>) -> OAuthResponse {
        OAuthResponse {
            status,
            body: body.into(),
        }
    }

    #[test]
    fn pkce_challenge_matches_verifier() {
        let pair = generate_pkce();
        let raw = URL_SAFE_NO_PAD
            .decode(pair.verifier())
            .expect("verifier is URL-safe base64");
        assert_eq!(raw.len(), 32);
        assert_eq!(
            pair.challenge(),
            URL_SAFE_NO_PAD.encode(Sha256::digest(pair.verifier().as_bytes()))
        );
        assert_ne!(random_state(), random_state());
    }

    #[test]
    fn parses_manual_authorization_inputs() {
        let cases = [
            (
                "http://127.0.0.1:53692/oauth/callback/path?code=url-code",
                "url-code",
            ),
            ("code=query-code&other=value", "query-code"),
            ("  bare-code ", "bare-code"),
        ];
        for (input, code) in cases {
            assert_eq!(
                parse_authorization_input(input).as_deref(),
                Some(code),
                "{input}"
            );
        }
        assert!(parse_authorization_input("  ").is_none());
        // A redirect URL that carries no code is not taken for one.
        assert!(parse_authorization_input("http://127.0.0.1:53692/oauth/callback/path").is_none());
    }

    /// The only sign-in GoshCoder performs is OpenRouter's. Every provider it
    /// signed in to as the vendor's own program has no flow here, and no
    /// place a login stored for it could be used from.
    #[test]
    fn openrouter_is_the_only_sign_in() {
        assert_eq!(implemented_provider_ids(), vec!["openrouter"]);
        let openrouter = metadata_for(OAuthProviderId::OpenRouter);
        assert_eq!(openrouter.flow_support, OAuthFlowSupport::Implemented);
        assert_eq!(login_flow("openrouter"), Some(OAuthProviderId::OpenRouter));
        // Radius is known as a provider a login may be stored for, by pi.
        let radius = metadata_for(OAuthProviderId::Radius);
        assert_eq!(radius.flow_support, OAuthFlowSupport::MetadataOnly);
        assert_eq!(login_flow("radius"), None);
        assert_eq!(
            provider_metadata()
                .iter()
                .map(|metadata| metadata.id.as_str())
                .collect::<Vec<_>>(),
            ["openrouter", "radius"]
        );
        for removed in [
            "anthropic",
            "meta",
            "meta-muse",
            "grok-cli",
            "openai-codex",
            "github-copilot",
            "xai",
            "kimi-coding",
        ] {
            assert_eq!(OAuthProviderId::parse(removed), None, "{removed}");
            assert_eq!(login_flow(removed), None, "{removed}");
        }
    }

    #[test]
    fn login_credentials_keep_auth_json_shape_and_provider_extras() {
        let mut credential = Credential::oauth("access", "refresh", 123_456);
        credential
            .set_extra("accountId", Value::String("acct-1".to_owned()))
            .expect("set extra");
        let value = serde_json::to_value(&credential).expect("serialize credential");
        assert_eq!(value["type"], "oauth");
        assert_eq!(value["access"], "access");
        assert_eq!(value["refresh"], "refresh");
        assert_eq!(value["expires"], 123_456);
        assert_eq!(value["accountId"], "acct-1");
    }

    /// OpenRouter's stored login is a key that does not expire. Radius's is
    /// a token another tool renews: used until its expiry, never after, and
    /// never renewed from here.
    #[test]
    fn a_stored_login_is_used_as_it_is_or_not_at_all() {
        let now = UNIX_EPOCH + Duration::from_millis(1_000_000);
        let lapsed = Credential::oauth("key", "", 1);
        assert_eq!(
            stored_login_key(OAuthProviderId::OpenRouter, &lapsed, now),
            Some("key")
        );
        assert_eq!(
            stored_login_key(OAuthProviderId::Radius, &lapsed, now),
            None
        );
        let current = Credential::oauth("token", "refresh", 1_000_001);
        assert_eq!(
            stored_login_key(OAuthProviderId::Radius, &current, now),
            Some("token")
        );
        let at_expiry = Credential::oauth("token", "refresh", 1_000_000);
        assert_eq!(
            stored_login_key(OAuthProviderId::Radius, &at_expiry, now),
            None
        );
        // A login without a token is no credential for either.
        let empty = Credential::oauth("", "refresh", i64::MAX);
        for provider in [OAuthProviderId::OpenRouter, OAuthProviderId::Radius] {
            assert_eq!(stored_login_key(provider, &empty, now), None);
        }
    }

    #[test]
    fn loopback_server_rejects_remote_hosts_and_escapes_messages() {
        assert!(LoopbackCallbackServer::bind("0.0.0.0", 0, "/callback").is_err());
        assert!(LoopbackCallbackServer::bind("127.0.0.1", 0, "callback").is_err());
        assert_eq!(
            escape_html("<script>alert('x')</script>"),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"
        );
    }

    struct CallbackInteraction {
        port: u16,
        /// The query the fake browser sends to the callback.
        query: String,
        events: Mutex<Vec<OAuthEvent>>,
        /// The page the fake browser received.
        page: Arc<Mutex<String>>,
    }

    impl CallbackInteraction {
        fn new(port: u16, query: &str) -> Arc<Self> {
            Arc::new(Self {
                port,
                query: query.to_owned(),
                events: Mutex::new(Vec::new()),
                page: Arc::new(Mutex::new(String::new())),
            })
        }
    }

    impl OAuthInteraction for CallbackInteraction {
        fn prompt(&self, prompt: OAuthPrompt) -> Result<String> {
            while !prompt.cancellation.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            Err(OAuthError::Cancelled)
        }

        fn notify(&self, event: OAuthEvent) {
            if event.kind == OAuthEventKind::AuthorizationUrl {
                let port = self.port;
                let query = self.query.clone();
                let page = self.page.clone();
                thread::spawn(move || {
                    let mut stream =
                        TcpStream::connect(("127.0.0.1", port)).expect("connect callback listener");
                    write!(
                        stream,
                        "GET /callback?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n"
                    )
                    .expect("write callback");
                    let mut body = String::new();
                    let _ = stream.read_to_string(&mut body);
                    *lock_unpoisoned(&page) = body;
                });
            }
            lock_unpoisoned(&self.events).push(event);
        }
    }

    /// A listener on a free port, with the request a login would show.
    fn test_loopback() -> (LoopbackCallbackServer, u16, LoopbackLoginRequest) {
        let server =
            LoopbackCallbackServer::bind("127.0.0.1", 0, "/callback").expect("bind listener");
        let port = server.local_addr().expect("address").port();
        let request = LoopbackLoginRequest {
            provider_name: "Example",
            authorization_url: fixed_url("https://example.test/authorize"),
            redirect_uri: "http://localhost/callback".to_owned(),
        };
        (server, port, request)
    }

    /// Waits for the fake browser thread to store the page it was sent.
    fn received_page(interaction: &CallbackInteraction) -> String {
        let started = Instant::now();
        loop {
            let page = lock_unpoisoned(&interaction.page).clone();
            if !page.is_empty() || started.elapsed() > Duration::from_secs(5) {
                return page;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loopback_login_answers_the_browser_only_after_the_exchange() {
        let (server, port, request) = test_loopback();
        let interaction = CallbackInteraction::new(port, "code=callback-code");
        let exchanged = Arc::new(Mutex::new(false));
        let result = run_loopback_login(
            interaction.clone(),
            Arc::new(NoopBrowser),
            &CancellationToken::new(),
            request,
            server,
            |code| {
                // The browser has no page yet while the exchange runs.
                assert!(lock_unpoisoned(&interaction.page).is_empty());
                *lock_unpoisoned(&exchanged) = true;
                Ok(format!("exchanged {code}"))
            },
        )
        .expect("callback completes login");
        assert_eq!(result, "exchanged callback-code");
        assert!(*lock_unpoisoned(&exchanged));
        let page = received_page(&interaction);
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("Signed in to Example"), "{page}");
        assert!(
            lock_unpoisoned(&interaction.events)
                .iter()
                .any(|event| event.kind == OAuthEventKind::AuthorizationUrl)
        );
    }

    /// A paste answers the login when the browser is on another machine, and
    /// an empty line does not abandon a browser that is still on its way.
    #[test]
    fn a_pasted_redirect_completes_the_login_without_the_browser() {
        struct Pasting(Mutex<VecDeque<&'static str>>);
        impl OAuthInteraction for Pasting {
            fn prompt(&self, _: OAuthPrompt) -> Result<String> {
                lock_unpoisoned(&self.0)
                    .pop_front()
                    .map(str::to_owned)
                    .ok_or(OAuthError::Cancelled)
            }

            fn notify(&self, _: OAuthEvent) {}
        }

        let (server, _, request) = test_loopback();
        let pasted = Arc::new(Pasting(Mutex::new(VecDeque::from([
            "http://127.0.0.1:1/callback?code=pasted-code",
        ]))));
        let code = run_loopback_login(
            pasted,
            Arc::new(NoopBrowser),
            &CancellationToken::new(),
            request,
            server,
            Ok,
        )
        .expect("a pasted redirect completes the login");
        assert_eq!(code, "pasted-code");

        // A redirect that carries the provider's refusal ends the login.
        let (server, _, request) = test_loopback();
        let refused = Arc::new(Pasting(Mutex::new(VecDeque::from([
            "http://127.0.0.1:1/callback?error=access_denied&error_description=No+thanks",
        ]))));
        let error = run_loopback_login(
            refused,
            Arc::new(NoopBrowser),
            &CancellationToken::new(),
            request,
            server,
            |_| -> Result<()> { panic!("a refused login has no code to exchange") },
        )
        .expect_err("refused");
        assert!(error.to_string().contains("No thanks"), "{error}");
    }

    /// Leaves the manual-paste prompt open until the login cancels it.
    struct WaitingInteraction;

    impl OAuthInteraction for WaitingInteraction {
        fn prompt(&self, prompt: OAuthPrompt) -> Result<String> {
            while !prompt.cancellation.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            Err(OAuthError::Cancelled)
        }

        fn notify(&self, _: OAuthEvent) {}
    }

    /// A browser that follows OpenRouter's authorize URL straight back to its
    /// `callback_url`, as a user who approves the request would.
    struct ApprovingOpenRouterBrowser {
        opened: Arc<Mutex<Option<Url>>>,
        page: Arc<Mutex<String>>,
    }

    impl BrowserOpener for ApprovingOpenRouterBrowser {
        fn open(&self, url: &Url) -> Result<()> {
            *lock_unpoisoned(&self.opened) = Some(url.clone());
            let callback = Url::parse(&query_value(url, "callback_url")).expect("callback URL");
            let page = self.page.clone();
            thread::spawn(move || {
                let port = callback.port().expect("callback port");
                let mut stream =
                    TcpStream::connect(("127.0.0.1", port)).expect("connect callback listener");
                write!(
                    stream,
                    "GET {}?code=granted HTTP/1.1\r\nHost: localhost\r\n\r\n",
                    callback.path()
                )
                .expect("write callback");
                let mut body = String::new();
                let _ = stream.read_to_string(&mut body);
                *lock_unpoisoned(&page) = body;
            });
            Ok(())
        }
    }

    /// OpenRouter's sign-in for third-party applications: nothing in it
    /// names a client of anyone's. The browser is sent a callback address
    /// and a PKCE challenge, the exchange sends the code and its verifier,
    /// and the request says it is GoshCoder asking.
    #[test]
    fn openrouter_login_mints_a_permanent_key_through_an_ephemeral_callback() {
        let transport = Arc::new(FakeTransport::with_responses([response(
            200,
            br#"{"key":"sk-or-v1-minted"}"#.to_vec(),
        )]));
        let opened = Arc::new(Mutex::new(None));
        let page = Arc::new(Mutex::new(String::new()));
        let client = OAuthClient::new(
            transport.clone(),
            Arc::new(ApprovingOpenRouterBrowser {
                opened: opened.clone(),
                page: page.clone(),
            }),
            OAuthEndpoints::default(),
        );
        let interaction: Arc<dyn OAuthInteraction> = Arc::new(WaitingInteraction);
        let credential = client
            .login(
                OAuthProviderId::OpenRouter,
                interaction,
                &BTreeMap::new(),
                &CancellationToken::new(),
            )
            .expect("OpenRouter login");
        assert_eq!(credential.access(), "sk-or-v1-minted");
        assert_eq!(credential.refresh(), "");
        assert_eq!(credential.expires_at_ms(), OPENROUTER_KEY_EXPIRES_MS);
        assert_eq!(
            stored_login_key(OAuthProviderId::OpenRouter, &credential, SystemTime::now()),
            Some("sk-or-v1-minted")
        );

        let authorize = lock_unpoisoned(&opened).clone().expect("browser opened");
        assert!(
            authorize
                .as_str()
                .starts_with("https://openrouter.ai/auth?")
        );
        let mut sent = authorize
            .query_pairs()
            .map(|(name, _)| name.into_owned())
            .collect::<Vec<_>>();
        sent.sort();
        assert_eq!(
            sent,
            ["callback_url", "code_challenge", "code_challenge_method"]
        );
        assert!(query_value(&authorize, "callback_url").starts_with("http://127.0.0.1:"));

        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].url().as_str(),
            "https://openrouter.ai/api/v1/auth/keys"
        );
        assert_eq!(
            requests[0]
                .headers()
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Accept", "application/json"),
                ("Content-Type", "application/json"),
                ("User-Agent", OAUTH_USER_AGENT),
            ]
        );
        assert!(OAUTH_USER_AGENT.starts_with("goshcoder/"));
        let body: Value = serde_json::from_slice(requests[0].body()).expect("JSON body");
        let mut fields = body
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        fields.sort_unstable();
        assert_eq!(fields, ["code", "code_challenge_method", "code_verifier"]);
        assert_eq!(body["code"], "granted");
        assert_eq!(body["code_challenge_method"], "S256");
        assert!(
            body["code_verifier"]
                .as_str()
                .is_some_and(|verifier| verifier.len() >= 43)
        );

        let started = Instant::now();
        while lock_unpoisoned(&page).is_empty() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(lock_unpoisoned(&page).contains("Signed in to OpenRouter"));

        // There is no sign-in for a provider that is only known by name.
        let interaction: Arc<dyn OAuthInteraction> = Arc::new(WaitingInteraction);
        assert!(matches!(
            client.login(
                OAuthProviderId::Radius,
                interaction,
                &BTreeMap::new(),
                &CancellationToken::new(),
            ),
            Err(OAuthError::UnsupportedFlow { .. })
        ));
    }

    #[test]
    fn callback_host_header_must_name_this_machine() {
        assert!(is_loopback_authority("localhost:53692"));
        assert!(is_loopback_authority("127.0.0.1:1455"));
        assert!(is_loopback_authority("[::1]:1455"));
        assert!(is_loopback_authority("localhost"));
        assert!(!is_loopback_authority("evil.example:53692"));
        assert!(!is_loopback_authority("127.0.0.1.evil.example"));

        let server = LoopbackCallbackServer::bind("127.0.0.1", 0, "/callback")
            .expect("bind callback listener");
        let port = server.local_addr().expect("address").port();
        let rebound = callback_client(port, |stream| {
            let _ =
                stream.write_all(b"GET /callback?code=x HTTP/1.1\r\nHost: evil.example\r\n\r\n");
        });
        let (accepted, response) = serve_until_done(&server, rebound);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    }

    #[test]
    fn error_bodies_are_reduced_to_their_message() {
        let nested = br#"{
  "error": {
    "message": "Could not validate your code.",
    "type": "invalid_request_error",
    "code": "invalid_code"
  }
}"#;
        assert_eq!(
            truncate_response(nested, 500),
            "Could not validate your code."
        );
        assert_eq!(
            truncate_response(
                br#"{"error":"invalid_grant","error_description":"Bad code"}"#,
                500
            ),
            "Bad code"
        );
        assert_eq!(
            truncate_response(b"<html>\n  <b>oops</b>\n</html>", 500),
            "<html> <b>oops</b> </html>"
        );
        assert_eq!(truncate_response(b"abcdef", 3), "abc...");
    }

    #[test]
    fn loopback_login_shows_a_failed_exchange_in_the_browser() {
        let (server, port, request) = test_loopback();
        let interaction = CallbackInteraction::new(port, "code=callback-code");
        let error = run_loopback_login(
            interaction.clone(),
            Arc::new(NoopBrowser),
            &CancellationToken::new(),
            request,
            server,
            |_| -> Result<()> {
                Err(OAuthError::ExchangeFailed {
                    provider: "Example",
                    status: 400,
                    detail: "Invalid 'code' in request.".to_owned(),
                })
            },
        )
        .expect_err("a rejected code fails the login");
        assert!(error.to_string().contains("Invalid 'code'"), "{error}");
        assert!(
            error.to_string().contains("start the login again"),
            "{error}"
        );
        let page = received_page(&interaction);
        assert!(page.starts_with("HTTP/1.1 502"), "{page}");
        assert!(page.contains("Sign-in did not finish"), "{page}");
        assert!(page.contains("Invalid &#39;code&#39;"), "{page}");
        assert!(!page.contains("Signed in"), "{page}");
    }

    #[test]
    fn loopback_login_ends_when_the_provider_redirects_with_an_error() {
        let (server, port, request) = test_loopback();
        let interaction =
            CallbackInteraction::new(port, "error=access_denied&error_description=User+declined");
        let error = run_loopback_login(
            interaction.clone(),
            Arc::new(NoopBrowser),
            &CancellationToken::new(),
            request,
            server,
            |_| -> Result<()> { panic!("a denied login has no code to exchange") },
        )
        .expect_err("a denied login fails instead of waiting forever");
        assert!(error.to_string().contains("User declined"), "{error}");
        assert!(received_page(&interaction).contains("User declined"));
    }

    /// The path is all a callback has to know, and all that lets one in.
    #[test]
    fn loopback_server_accepts_a_callback_on_its_path_and_no_other() {
        let server = LoopbackCallbackServer::bind("127.0.0.1", 0, "/callback/secret")
            .expect("bind callback listener");
        let port = server.local_addr().expect("address").port();
        let stray = callback_client(port, |stream| {
            let _ = stream.write_all(b"GET /callback?code=abc HTTP/1.1\r\nHost: localhost\r\n\r\n");
        });
        let (accepted, response) = serve_until_done(&server, stray);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");

        let client = callback_client(port, |stream| {
            let _ = stream
                .write_all(b"GET /callback/secret?code=abc HTTP/1.1\r\nHost: localhost\r\n\r\n");
        });
        let (accepted, response) = serve_until_done(&server, client);
        assert_eq!(accepted.as_deref(), Some("abc"));
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    /// Connects to the callback listener, runs `send`, and returns whatever
    /// the server answered.
    fn callback_client(
        port: u16,
        send: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut stream =
                TcpStream::connect(("127.0.0.1", port)).expect("connect callback listener");
            send(&mut stream);
            let mut response = Vec::new();
            let _ = stream.read_to_end(&mut response);
            String::from_utf8_lossy(&response).into_owned()
        })
    }

    /// Drives the non-blocking listener until the client has its answer, and
    /// returns the code it delivered, if it delivered one.
    fn serve_until_done(
        server: &LoopbackCallbackServer,
        client: thread::JoinHandle<String>,
    ) -> (Option<String>, String) {
        let cancellation = CancellationToken::new();
        let started = Instant::now();
        let mut accepted = None;
        while !client.is_finished() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "callback client never finished"
            );
            match server
                .try_accept(&cancellation)
                .expect("a misbehaving connection is not a login failure")
            {
                Some(CallbackOutcome::Authorized(pending)) => {
                    accepted = Some(pending.code.clone());
                    pending.finish("Example", &Ok(()));
                }
                Some(CallbackOutcome::Denied(_)) | None => {}
            }
            thread::sleep(Duration::from_millis(5));
        }
        (accepted, client.join().expect("client thread"))
    }

    #[test]
    fn loopback_server_survives_bad_connections_and_answers_each_once() {
        let server = LoopbackCallbackServer::bind("127.0.0.1", 0, "/callback")
            .expect("bind callback listener")
            .with_request_timeout(Duration::from_millis(200));
        let port = server.local_addr().expect("address").port();

        let garbage = callback_client(port, |stream| {
            let _ = stream.write_all(b"\xff\xfe\x00 GARBAGE\r\n\r\n");
        });
        let (accepted, response) = serve_until_done(&server, garbage);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
        assert_eq!(response.matches("HTTP/1.1").count(), 1);

        let silent = callback_client(port, |stream| {
            let _ = stream.shutdown(Shutdown::Write);
        });
        let (accepted, response) = serve_until_done(&server, silent);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");

        // Exactly the read that tips over the limit consumes the last byte
        // sent, so the reply is not lost to a reset.
        let oversized = callback_client(port, |stream| {
            let _ = stream.write_all(&vec![b'a'; 17 * 1024]);
        });
        let (accepted, response) = serve_until_done(&server, oversized);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 431"), "{response}");
        assert_eq!(
            response.matches("HTTP/1.1").count(),
            1,
            "an oversized request gets one response, not a 431 and a 408"
        );

        // A client trickling one byte per read never idles long enough to hit
        // the socket timeout; only the per-connection deadline stops it.
        let slow = thread::spawn(move || {
            let mut stream =
                TcpStream::connect(("127.0.0.1", port)).expect("connect callback listener");
            stream
                .set_read_timeout(Some(Duration::from_millis(30)))
                .expect("client read timeout");
            let mut response = Vec::new();
            let mut buffer = [0_u8; 1024];
            let mut bytes = b"GET /callback?code=x HTTP/1.1".iter().cycle().take(200);
            let mut idle_reads = 0;
            loop {
                // Once the reply starts, stop trickling: on Windows a write
                // after the server's close fails at once and would cut the
                // read short, whereas Linux buffers it.
                if response.is_empty() {
                    match bytes.next() {
                        Some(byte) if stream.write_all(&[*byte]).is_ok() => {}
                        _ => break,
                    }
                }
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => response.extend_from_slice(&buffer[..read]),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        idle_reads += 1;
                        if idle_reads > 100 {
                            break;
                        }
                    }
                    Err(_) => break,
                }
                if response.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            String::from_utf8_lossy(&response).into_owned()
        });
        let started = Instant::now();
        let (accepted, response) = serve_until_done(&server, slow);
        assert!(accepted.is_none());
        assert!(response.starts_with("HTTP/1.1 408"), "{response}");
        assert!(started.elapsed() < Duration::from_secs(3));

        let genuine = callback_client(port, |stream| {
            let _ = stream
                .write_all(b"GET /callback?code=callback-code HTTP/1.1\r\nHost: localhost\r\n\r\n");
        });
        let (accepted, response) = serve_until_done(&server, genuine);
        assert_eq!(
            accepted.as_deref(),
            Some("callback-code"),
            "the listener still serves the real callback afterwards"
        );
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    #[test]
    fn a_cancelled_login_stops_before_asking_anything() {
        let cancellation = CancellationToken::new();
        assert!(cancellation.check().is_ok());
        cancellation.clone().cancel();
        assert!(cancellation.is_cancelled());
        assert!(matches!(cancellation.check(), Err(OAuthError::Cancelled)));

        let transport = Arc::new(FakeTransport::with_responses([]));
        let client = OAuthClient::new(
            transport.clone(),
            Arc::new(NoopBrowser),
            OAuthEndpoints::default(),
        );
        let interaction: Arc<dyn OAuthInteraction> = Arc::new(WaitingInteraction);
        assert!(matches!(
            client.login(
                OAuthProviderId::OpenRouter,
                interaction,
                &BTreeMap::new(),
                &cancellation,
            ),
            Err(OAuthError::Cancelled)
        ));
        assert!(transport.requests().is_empty());
    }
}

/// First-stage public-client protocol for Sign in with ChatGPT.
/// This module deliberately does not activate credentials or model execution.
pub mod chatgpt_registration {
    use super::{PkcePair, generate_pkce, random_state};
    use std::collections::BTreeMap;
    use url::Url;

    pub const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
    pub const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
    pub const RESOURCE: &str = "https://api.openai.com/v1";
    pub const SCOPES: &str =
        "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

    // No Debug implementation: an attempt contains secret PKCE and state material.
    pub struct RegistrationAttempt {
        redirect: String,
        host_id: String,
        client_id: Option<String>,
        state: String,
        nonce: String,
        pkce: PkcePair,
    }

    // An exchanged code is not an authenticated account.
    pub struct PendingExchange {
        pub issued_client_id: String,
        pub form: BTreeMap<String, String>,
        pub expected_nonce: String,
    }

    impl RegistrationAttempt {
        pub fn new(
            host_id: &str,
            port: u16,
            client_id: Option<&str>,
        ) -> Result<Self, &'static str> {
            let host_uuid = host_id
                .strip_prefix("urn:uuid:")
                .and_then(|value| uuid::Uuid::parse_str(value).ok());
            if port == 0 || host_uuid.is_none_or(|value| value.is_nil()) {
                return Err("Invalid host identity or callback port");
            }
            if client_id.is_some_and(|value| !valid_client(value)) {
                return Err("Invalid issued client identity");
            }
            Ok(Self {
                redirect: format!("http://127.0.0.1:{port}/auth/callback"),
                host_id: host_id.to_owned(),
                client_id: client_id.map(str::to_owned),
                state: random_state(),
                nonce: random_state(),
                pkce: generate_pkce(),
            })
        }

        pub fn authorization_url(&self) -> Url {
            let mut url = Url::parse(AUTHORIZE).expect("constant authorization URL");
            {
                let mut query = url.query_pairs_mut();
                query
                    .append_pair(
                        "client_id",
                        self.client_id.as_deref().unwrap_or("dynamic_agent_client"),
                    )
                    .append_pair("ext_agent_host_id", &self.host_id)
                    .append_pair("response_type", "code")
                    .append_pair("redirect_uri", &self.redirect)
                    .append_pair("scope", SCOPES)
                    .append_pair("resource", RESOURCE)
                    .append_pair("state", &self.state)
                    .append_pair("nonce", &self.nonce)
                    .append_pair("code_challenge_method", "S256")
                    .append_pair("code_challenge", self.pkce.challenge());
                if self.client_id.is_none() {
                    query.append_pair("agent_name_hint", "Aicoder");
                }
            }
            url
        }

        /// Consume an attempt exactly once; validate callback origin and state
        /// before accepting its issued identity or authorization code.
        pub fn accept(self, callback: &Url) -> Result<PendingExchange, &'static str> {
            let mut target = callback.clone();
            target.set_query(None);
            if target.as_str() != self.redirect || callback.fragment().is_some() {
                return Err("Unexpected callback URI");
            }
            let mut fields = BTreeMap::new();
            for (key, value) in callback.query_pairs() {
                if fields
                    .insert(key.into_owned(), value.into_owned())
                    .is_some()
                {
                    return Err("Duplicate callback parameter");
                }
            }
            if fields.get("state") != Some(&self.state) {
                return Err("Invalid authorization state");
            }
            if fields.contains_key("error") {
                return Err("Authorization denied");
            }
            let issued = match (self.client_id, fields.get("client_id")) {
                (Some(saved), Some(returned)) if saved != *returned => {
                    return Err("Changed issued client identity");
                }
                (Some(saved), _) => saved,
                (None, Some(returned)) if valid_client(returned) => returned.clone(),
                _ => return Err("Missing issued client identity"),
            };
            let code = fields
                .remove("code")
                .filter(|value| !value.is_empty() && value.len() <= 8192)
                .ok_or("Missing authorization code")?;
            Ok(PendingExchange {
                issued_client_id: issued.clone(),
                form: BTreeMap::from([
                    ("grant_type".into(), "authorization_code".into()),
                    ("client_id".into(), issued),
                    ("code".into(), code),
                    ("code_verifier".into(), self.pkce.verifier().to_owned()),
                    ("redirect_uri".into(), self.redirect),
                    ("resource".into(), RESOURCE.into()),
                ]),
                expected_nonce: self.nonce,
            })
        }
    }

    /// Stable non-secret host identity. The caller supplies an existing private
    /// application directory. Never replace a malformed or unreadable identity.
    pub fn load_or_create_host_id(directory: &std::path::Path) -> std::io::Result<String> {
        use std::io::{Read, Write};
        let path = directory.join("chatgpt-host-id");
        let read = || -> std::io::Result<String> {
            if !std::fs::symlink_metadata(&path)?.file_type().is_file() {
                return Err(std::io::Error::other("Invalid ChatGPT host identity file"));
            }
            let mut value = String::new();
            std::fs::File::open(&path)?
                .take(128)
                .read_to_string(&mut value)?;
            let value = value.trim();
            if !value
                .strip_prefix("urn:uuid:")
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .is_some_and(|id| !id.is_nil())
            {
                return Err(std::io::Error::other(
                    "Invalid persisted ChatGPT host identity",
                ));
            }
            Ok(value.to_owned())
        };
        match read() {
            Ok(value) => return Ok(value),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let value = format!("urn:uuid:{}", uuid::Uuid::new_v4());
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(value.as_bytes())?;
                file.sync_all()?;
                Ok(value)
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => read(),
            Err(error) => Err(error),
        }
    }

    // An issued registration is not a verified account or a credential.
    // Store only the host and client identifiers, never the code or tokens.
    #[derive(PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct IssuedRegistration {
        version: u32,
        host_id: String,
        client_id: String,
    }

    #[cfg(unix)]
    fn load_registration(
        directory: &std::path::Path,
        host: &str,
    ) -> super::Result<Option<IssuedRegistration>> {
        use std::io::Read;
        use std::os::unix::fs::MetadataExt;
        check_binding_directory(directory)?;
        let path = directory.join("chatgpt-issued-registration.json");
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(invalid("Cannot inspect ChatGPT registration")),
        };
        if !metadata.is_file() || metadata.mode() & 0o777 != 0o600 || metadata.nlink() != 1 {
            return Err(invalid("Insecure ChatGPT registration"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .map_err(|_| invalid("Cannot open ChatGPT registration"))?
            .take(1025)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid("Cannot read ChatGPT registration"))?;
        if bytes.len() > 1024 {
            return Err(invalid("Oversized ChatGPT registration"));
        }
        let registration: IssuedRegistration =
            serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid ChatGPT registration"))?;
        if registration.version != 1
            || registration.host_id != host
            || !valid_client(&registration.client_id)
        {
            return Err(invalid("Invalid ChatGPT registration identity"));
        }
        Ok(Some(registration))
    }

    #[cfg(windows)]
    fn check_registration_directory(directory: &std::path::Path) -> super::Result<()> {
        use std::os::windows::fs::MetadataExt;
        let metadata = std::fs::symlink_metadata(directory)
            .map_err(|_| invalid("Cannot inspect Windows registration directory"))?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("Unsafe Windows registration directory"));
        }
        match std::fs::symlink_metadata(directory.join("chatgpt-host-id")) {
            Ok(metadata) if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 => {
                Err(invalid("Unsafe Windows host identity"))
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(invalid("Cannot inspect Windows host identity")),
        }
    }

    // Current-user DPAPI protects this non-token checkpoint, with host-specific
    // entropy distinct from the credential record backend.
    #[cfg(windows)]
    fn load_registration(
        directory: &std::path::Path,
        host: &str,
    ) -> super::Result<Option<IssuedRegistration>> {
        use protected_storage::{Backend, WindowsDpapi};
        use std::io::Read;
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        check_registration_directory(directory)?;
        let file = match std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(directory.join("chatgpt-issued-registration.dpapi"))
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(invalid("Cannot open Windows registration")),
        };
        let metadata = file
            .metadata()
            .map_err(|_| invalid("Cannot inspect Windows registration"))?;
        if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("Unsafe Windows registration"));
        }
        let mut bytes = Vec::new();
        file.take(8193)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid("Cannot read Windows registration"))?;
        if bytes.is_empty() || bytes.len() > 8192 {
            return Err(invalid("Invalid Windows registration size"));
        }
        let plaintext = WindowsDpapi.open(&format!("aicoder-registration-v1:{host}"), &bytes)?;
        if plaintext.len() > 1024 {
            return Err(invalid("Oversized Windows registration plaintext"));
        }
        let registration: IssuedRegistration = serde_json::from_slice(&plaintext)
            .map_err(|_| invalid("Invalid Windows registration"))?;
        if registration.version != 1
            || registration.host_id != host
            || !valid_client(&registration.client_id)
        {
            return Err(invalid("Invalid Windows registration identity"));
        }
        Ok(Some(registration))
    }

    #[cfg(not(any(unix, windows)))]
    fn load_registration(
        _directory: &std::path::Path,
        _host: &str,
    ) -> super::Result<Option<IssuedRegistration>> {
        Err(invalid(
            "Protected ChatGPT registration storage is unavailable on this platform",
        ))
    }

    #[cfg(unix)]
    fn persist_registration(
        directory: &std::path::Path,
        host: &str,
        client: &str,
    ) -> super::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if !valid_client(client) {
            return Err(invalid("Invalid issued ChatGPT client identity"));
        }
        let registration = IssuedRegistration {
            version: 1,
            host_id: host.to_owned(),
            client_id: client.to_owned(),
        };
        if let Some(saved) = load_registration(directory, host)? {
            if saved != registration {
                return Err(invalid("Changed issued ChatGPT registration identity"));
            }
            return std::fs::File::open(directory)
                .and_then(|directory| directory.sync_all())
                .map_err(|_| invalid("Cannot sync ChatGPT registration directory"));
        }
        let path = directory.join("chatgpt-issued-registration.json");
        let temporary = directory.join(format!(".chatgpt-registration-{}", uuid::Uuid::new_v4()));
        let bytes = serde_json::to_vec(&registration)
            .map_err(|_| invalid("Cannot encode ChatGPT registration"))?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|_| invalid("Cannot create private ChatGPT registration"))?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            // Never overwrite another concurrently published registration.
            std::fs::hard_link(&temporary, &path)?;
            std::fs::remove_file(&temporary)?;
            std::fs::File::open(directory)?.sync_all()
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
            return Err(invalid("Cannot publish ChatGPT registration"));
        }
        Ok(())
    }

    #[cfg(windows)]
    fn persist_registration(
        directory: &std::path::Path,
        host: &str,
        client: &str,
    ) -> super::Result<()> {
        use protected_storage::{Backend, WindowsDpapi};
        use std::io::Write;
        use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(old: *const u16, new: *const u16, flags: u32) -> i32;
        }
        if !valid_client(client) {
            return Err(invalid("Invalid issued ChatGPT client identity"));
        }
        let registration = IssuedRegistration {
            version: 1,
            host_id: host.to_owned(),
            client_id: client.to_owned(),
        };
        if let Some(saved) = load_registration(directory, host)? {
            if saved != registration {
                return Err(invalid("Changed issued ChatGPT registration identity"));
            }
            return Ok(());
        }
        let bytes = serde_json::to_vec(&registration)
            .map_err(|_| invalid("Cannot encode Windows registration"))?;
        let sealed = WindowsDpapi.seal(&format!("aicoder-registration-v1:{host}"), &bytes)?;
        if sealed.is_empty() || sealed.len() > 8192 {
            return Err(invalid("Invalid sealed Windows registration size"));
        }
        let path = directory.join("chatgpt-issued-registration.dpapi");
        let temporary = directory.join(format!(".chatgpt-registration-{}", uuid::Uuid::new_v4()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&temporary)
            .map_err(|_| invalid("Cannot create Windows registration"))?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(&sealed)?;
            file.sync_all()?;
            drop(file);
            let wide = |path: &std::path::Path| {
                path.as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect::<Vec<_>>()
            };
            let old = wide(&temporary);
            let new = wide(&path);
            // SAFETY: live NUL-terminated paths; write-through without replacement
            // or cross-volume copy. A competing registration cannot be overwritten.
            if unsafe { MoveFileExW(old.as_ptr(), new.as_ptr(), 8) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
            return Err(invalid("Cannot publish Windows registration"));
        }
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    fn persist_registration(
        _directory: &std::path::Path,
        _host: &str,
        _client: &str,
    ) -> super::Result<()> {
        Err(invalid(
            "Protected ChatGPT registration storage is unavailable on this platform",
        ))
    }

    fn registration_client(
        directory: &std::path::Path,
        host: &str,
        requested: Option<&str>,
    ) -> super::Result<Option<String>> {
        let saved = load_registration(directory, host)?.map(|registration| registration.client_id);
        // Existing dormant account bindings must also agree with registration.
        let binding_path = directory.join("chatgpt-account-binding.json");
        let bound = match std::fs::symlink_metadata(binding_path) {
            Ok(_) => Some(AccountBinding::load(directory)?.client_id),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(invalid("Cannot inspect ChatGPT account binding")),
        };
        if saved
            .as_ref()
            .zip(bound.as_ref())
            .is_some_and(|(a, b)| a != b)
        {
            return Err(invalid("Changed issued ChatGPT registration identity"));
        }
        let client = saved.or(bound);
        if requested.is_some_and(|value| client.as_deref() != Some(value)) {
            return Err(invalid("Unrecognized issued ChatGPT registration identity"));
        }
        Ok(client)
    }

    // No Debug or Serialize: unverified tokens must not be logged, stored,
    // installed in the catalog, or used for model requests.
    #[derive(serde::Deserialize)]
    pub struct UnverifiedTokens {
        id_token: String,
        access_token: String,
        refresh_token: String,
        token_type: String,
        expires_in: u64,
        scope: String,
    }

    pub struct UnverifiedAuthorization {
        pub issued_client_id: String,
        pub expected_nonce: String,
        pub tokens: UnverifiedTokens,
    }

    fn invalid(message: &'static str) -> super::OAuthError {
        super::OAuthError::InvalidConfiguration(message.to_owned())
    }

    fn parse_tokens(response: super::OAuthResponse) -> super::Result<UnverifiedTokens> {
        if response.status != 200 || response.body.len() >= super::MAX_TOKEN_RESPONSE_BYTES {
            return Err(invalid("ChatGPT token exchange was unsuccessful"));
        }
        let tokens: UnverifiedTokens = serde_json::from_slice(&response.body)
            .map_err(|_| invalid("Invalid ChatGPT token response"))?;
        let valid = |token: &str| {
            !token.is_empty() && token.len() <= 131072 && !token.chars().any(char::is_whitespace)
        };
        if !valid(&tokens.id_token)
            || !valid(&tokens.access_token)
            || !valid(&tokens.refresh_token)
            || !tokens.token_type.eq_ignore_ascii_case("bearer")
            || tokens.expires_in == 0
            || !has_plan_permission(&tokens.scope)
            || tokens.scope.split_ascii_whitespace().any(|scope| {
                !SCOPES
                    .split_ascii_whitespace()
                    .any(|allowed| scope == allowed)
            })
        {
            return Err(invalid("Incomplete or unauthorized ChatGPT token response"));
        }
        Ok(tokens)
    }

    fn exchange(
        pending: PendingExchange,
        transport: &dyn super::OAuthTransport,
        cancellation: &super::CancellationToken,
    ) -> super::Result<UnverifiedAuthorization> {
        cancellation.check()?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&pending.form)
            .finish();
        let response = transport
            .execute(
                super::OAuthRequest {
                    method: reqwest::Method::POST,
                    url: Url::parse(TOKEN).expect("constant token endpoint"),
                    headers: BTreeMap::from([
                        (
                            "content-type".into(),
                            "application/x-www-form-urlencoded".into(),
                        ),
                        ("accept".into(), "application/json".into()),
                    ]),
                    body: body.into_bytes(),
                    timeout: super::DEFAULT_TOKEN_REQUEST_TIMEOUT,
                },
                cancellation,
            )
            .map_err(|_| invalid("ChatGPT token transport failed"))?;
        cancellation.check()?;
        Ok(UnverifiedAuthorization {
            issued_client_id: pending.issued_client_id,
            expected_nonce: pending.expected_nonce,
            tokens: parse_tokens(response)?,
        })
    }

    /// Fixed HTTPS destination, no redirects or environment proxy, no API key.
    /// The result is deliberately unverified and cannot authorize inference.
    pub fn authorize(
        directory: &std::path::Path,
        client_id: Option<&str>,
        cancellation: &super::CancellationToken,
    ) -> super::Result<UnverifiedAuthorization> {
        cancellation.check()?;
        let client = reqwest::blocking::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .user_agent(super::OAUTH_USER_AGENT)
            .build()
            .map_err(|_| invalid("Cannot build ChatGPT HTTPS transport"))?;
        let transport = super::ReqwestOAuthTransport::with_client(client);
        authorize_with(
            directory,
            client_id,
            &super::SystemBrowser,
            &transport,
            cancellation,
        )
    }

    fn authorize_with(
        directory: &std::path::Path,
        client_id: Option<&str>,
        browser: &dyn super::BrowserOpener,
        transport: &dyn super::OAuthTransport,
        cancellation: &super::CancellationToken,
    ) -> super::Result<UnverifiedAuthorization> {
        use std::net::{Ipv4Addr, TcpListener};
        use std::time::{Duration, Instant};
        cancellation.check()?;
        // Require protected storage before opening a browser or exchanging a code.
        #[cfg(unix)]
        check_binding_directory(directory)?;
        #[cfg(windows)]
        check_registration_directory(directory)?;
        #[cfg(not(any(unix, windows)))]
        let _ = load_registration(directory, "")?;
        let host = load_or_create_host_id(directory)
            .map_err(|_| invalid("Cannot load stable ChatGPT host identity"))?;
        let saved_client = registration_client(directory, &host, client_id)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| invalid("Cannot bind ChatGPT loopback callback"))?;
        listener
            .set_nonblocking(true)
            .map_err(|_| invalid("Cannot configure ChatGPT callback"))?;
        let port = listener
            .local_addr()
            .map_err(|_| invalid("Cannot inspect ChatGPT callback"))?
            .port();
        let attempt =
            RegistrationAttempt::new(&host, port, saved_client.as_deref()).map_err(invalid)?;
        let deadline = Instant::now() + Duration::from_secs(180);
        browser.open(&attempt.authorization_url())?;
        loop {
            cancellation.check()?;
            if Instant::now() >= deadline {
                return Err(invalid("ChatGPT authorization timed out"));
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let callback = receive_callback(&mut stream, port, deadline, cancellation)?;
                    let Some(callback) = callback else {
                        reply(&mut stream, false);
                        continue;
                    };
                    // Ignore unrelated requests; valid-state denials end the attempt.
                    let states: Vec<_> = callback
                        .query_pairs()
                        .filter(|(key, _)| key == "state")
                        .map(|(_, value)| value.into_owned())
                        .collect();
                    if states.as_slice() != [attempt.state.as_str()] {
                        reply(&mut stream, false);
                        continue;
                    }
                    let pending = attempt
                        .accept(&callback)
                        .map_err(invalid)
                        .and_then(|pending| {
                            cancellation.check()?;
                            persist_registration(directory, &host, &pending.issued_client_id)?;
                            Ok(pending)
                        });
                    reply(&mut stream, pending.is_ok());
                    drop(listener);
                    return exchange(pending?, transport, cancellation);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return Err(invalid("ChatGPT callback listener failed")),
            }
        }
    }

    fn receive_callback(
        stream: &mut std::net::TcpStream,
        port: u16,
        deadline: std::time::Instant,
        cancellation: &super::CancellationToken,
    ) -> super::Result<Option<Url>> {
        use std::io::Read;
        use std::time::{Duration, Instant};
        if stream.set_nonblocking(false).is_err()
            || stream
                .set_read_timeout(Some(Duration::from_millis(100)))
                .is_err()
        {
            return Ok(None);
        }
        let deadline = deadline.min(Instant::now() + Duration::from_secs(5));
        let mut bytes = Vec::new();
        let mut buffer = [0; 1024];
        while Instant::now() < deadline {
            cancellation.check()?;
            match stream.read(&mut buffer) {
                Ok(0) => return Ok(None),
                Ok(size) => {
                    bytes.extend_from_slice(&buffer[..size]);
                    if bytes.len() > 16384 {
                        return Ok(None);
                    }
                    if bytes.ends_with(b"\r\n\r\n") {
                        return Ok(parse_callback_headers(&bytes, port));
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) => {}
                Err(_) => return Ok(None),
            }
        }
        Ok(None)
    }

    fn parse_callback_headers(bytes: &[u8], port: u16) -> Option<Url> {
        let mut lines = std::str::from_utf8(bytes)
            .ok()?
            .strip_suffix("\r\n\r\n")?
            .split("\r\n");
        let mut request = lines.next()?.split(' ');
        if request.next()? != "GET" {
            return None;
        }
        let target = request.next()?;
        if !target.starts_with("/auth/callback?")
            || request.next()? != "HTTP/1.1"
            || request.next().is_some()
        {
            return None;
        }
        let mut fields = BTreeMap::new();
        for line in lines {
            let (key, value) = line.split_once(':')?;
            if key.is_empty()
                || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || value.bytes().any(|b| b < 32 || b == 127)
                || fields
                    .insert(key.to_ascii_lowercase(), value.trim())
                    .is_some()
            {
                return None;
            }
        }
        let authority = format!("127.0.0.1:{port}");
        if fields.get("host") != Some(&authority.as_str())
            || fields.contains_key("transfer-encoding")
            || fields
                .get("content-length")
                .is_some_and(|value| *value != "0")
        {
            return None;
        }
        Url::parse(&format!("http://{authority}{target}")).ok()
    }

    fn reply(stream: &mut std::net::TcpStream, accepted: bool) {
        use std::io::Write;
        let (status, body) = if accepted {
            (
                "200 OK",
                "Authorization received. Account verification is still required.",
            )
        } else {
            ("400 Bad Request", "Authorization callback rejected.")
        };
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(1)));
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }

    pub const ISSUER: &str = "https://auth.openai.com";
    pub const JWKS: &str = "https://auth.openai.com/.well-known/jwks.json";

    #[derive(serde::Deserialize)]
    struct IdentityHeader {
        alg: String,
        kid: String,
        #[serde(default)]
        crit: Vec<String>,
    }

    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Audience {
        Single(String),
        Multiple(Vec<String>),
    }

    #[derive(serde::Deserialize)]
    struct IdentityClaims {
        iss: String,
        sub: String,
        aud: Audience,
        exp: u64,
        iat: u64,
        nonce: String,
        azp: Option<String>,
        nbf: Option<u64>,
    }

    #[derive(serde::Deserialize)]
    struct KeySet {
        keys: Vec<SigningKey>,
    }

    #[derive(serde::Deserialize)]
    struct SigningKey {
        kid: Option<String>,
        kty: String,
        alg: Option<String>,
        #[serde(rename = "use")]
        usage: Option<String>,
        key_ops: Option<Vec<String>>,
        n: Option<String>,
        e: Option<String>,
    }

    /// Verified identity alone is not a subscription billing entitlement.
    #[derive(Clone, PartialEq, Eq)]
    pub struct VerifiedIdentity {
        subject: String,
        client_id: String,
    }

    impl VerifiedIdentity {
        pub fn subject(&self) -> &str {
            &self.subject
        }

        pub fn client_id(&self) -> &str {
            &self.client_id
        }
    }

    fn verify_identity(
        token: &str,
        jwks: &[u8],
        client_id: &str,
        nonce: &str,
        now: u64,
        returning: Option<&VerifiedIdentity>,
    ) -> super::Result<VerifiedIdentity> {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        use rsa::signature::Verifier;

        let reject = || invalid("ChatGPT signed identity verification failed");
        if token.len() > 131072
            || jwks.len() >= super::MAX_TOKEN_RESPONSE_BYTES
            || !valid_client(client_id)
            || nonce.is_empty()
        {
            return Err(reject());
        }
        let mut parts = token.split('.');
        let header = parts.next().ok_or_else(reject)?;
        let payload = parts.next().ok_or_else(reject)?;
        let signature = parts.next().ok_or_else(reject)?;
        if parts.next().is_some() || signature.is_empty() {
            return Err(reject());
        }
        let decode = |value: &str| URL_SAFE_NO_PAD.decode(value).map_err(|_| reject());
        let metadata: IdentityHeader =
            serde_json::from_slice(&decode(header)?).map_err(|_| reject())?;
        if metadata.alg != "RS256" || metadata.kid.is_empty() || !metadata.crit.is_empty() {
            return Err(reject());
        }
        let keys: KeySet = serde_json::from_slice(jwks).map_err(|_| reject())?;
        let mut matching = keys
            .keys
            .iter()
            .filter(|key| key.kid.as_deref() == Some(metadata.kid.as_str()));
        let key = matching.next().ok_or_else(reject)?;
        if matching.next().is_some()
            || key.kty != "RSA"
            || key.alg.as_deref().is_some_and(|alg| alg != "RS256")
            || key.usage.as_deref().is_some_and(|usage| usage != "sig")
            || key
                .key_ops
                .as_ref()
                .is_some_and(|ops| !ops.iter().any(|op| op == "verify"))
        {
            return Err(reject());
        }
        let n = decode(key.n.as_deref().ok_or_else(reject)?)?;
        let e = decode(key.e.as_deref().ok_or_else(reject)?)?;
        if !(256..=512).contains(&n.len()) || e.is_empty() || e.len() > 4 {
            return Err(reject());
        }
        // JWK integers are minimally encoded unsigned big-endian values.
        if n[0] == 0 || e[0] == 0 || (n.len() == 256 && n[0] < 128) {
            return Err(reject());
        }
        let modulus =
            rsa::BoxedUint::from_be_slice(&n, (n.len() * 8) as u32).map_err(|_| reject())?;
        let exponent = rsa::BoxedUint::from_be_slice(&e, 32).map_err(|_| reject())?;
        let public = rsa::PublicKey::new(modulus, exponent).map_err(|_| reject())?;
        let signature = rsa::pkcs1v15::Signature::try_from(decode(signature)?.as_slice())
            .map_err(|_| reject())?;
        let verifier = rsa::pkcs1v15::VerifyingKey::<sha2::Sha256>::new(public);
        verifier
            .verify(format!("{header}.{payload}").as_bytes(), &signature)
            .map_err(|_| reject())?;

        let claims: IdentityClaims =
            serde_json::from_slice(&decode(payload)?).map_err(|_| reject())?;
        let audience_ok = match claims.aud {
            Audience::Single(audience) => audience == client_id,
            Audience::Multiple(audiences) => audiences.len() == 1 && audiences[0] == client_id,
        };
        if claims.iss != ISSUER
            || !audience_ok
            || claims.azp.as_deref().is_some_and(|azp| azp != client_id)
            || claims.exp <= now
            || claims.iat > now.saturating_add(60)
            || claims.iat >= claims.exp
            || claims.nbf.is_some_and(|nbf| nbf > now)
            || claims.nonce != nonce
            || claims.sub.is_empty()
            || claims.sub.len() > 512
            || claims
                .sub
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
        {
            return Err(reject());
        }
        let identity = VerifiedIdentity {
            subject: claims.sub,
            client_id: client_id.to_owned(),
        };
        if returning.is_some_and(|expected| expected != &identity) {
            return Err(reject());
        }
        Ok(identity)
    }

    impl UnverifiedAuthorization {
        /// Consumes the authorization and discards the tokens after identity
        /// verification. Protected credential activation is a later stage.
        pub fn verify(
            self,
            returning: Option<&VerifiedIdentity>,
            cancellation: &super::CancellationToken,
        ) -> super::Result<VerifiedIdentity> {
            cancellation.check()?;
            let client = reqwest::blocking::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .user_agent(super::OAUTH_USER_AGENT)
                .build()
                .map_err(|_| invalid("Cannot build ChatGPT JWKS transport"))?;
            let transport = super::ReqwestOAuthTransport::with_client(client);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| invalid("Invalid host clock"))?
                .as_secs();
            self.verify_with(returning, cancellation, &transport, now)
        }

        fn verify_with(
            self,
            returning: Option<&VerifiedIdentity>,
            cancellation: &super::CancellationToken,
            transport: &dyn super::OAuthTransport,
            now: u64,
        ) -> super::Result<VerifiedIdentity> {
            cancellation.check()?;
            let response = super::OAuthTransport::execute(
                transport,
                super::OAuthRequest {
                    method: reqwest::Method::GET,
                    url: Url::parse(JWKS).expect("constant JWKS endpoint"),
                    headers: BTreeMap::from([("accept".into(), "application/json".into())]),
                    body: Vec::new(),
                    timeout: super::DEFAULT_TOKEN_REQUEST_TIMEOUT,
                },
                cancellation,
            )
            .map_err(|_| invalid("ChatGPT JWKS retrieval failed"))?;
            cancellation.check()?;
            if response.status != 200 {
                return Err(invalid("ChatGPT JWKS retrieval was unsuccessful"));
            }
            verify_identity(
                &self.tokens.id_token,
                &response.body,
                &self.issued_client_id,
                &self.expected_nonce,
                now,
                returning,
            )
        }
    }

    /// Dormant account binding, not an active credential or billing grant.
    /// No access, refresh or ID token is persisted by this stage.
    #[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct AccountBinding {
        version: u32,
        host_id: String,
        subject: String,
        client_id: String,
    }

    impl AccountBinding {
        pub fn from_verified(
            directory: &std::path::Path,
            identity: &VerifiedIdentity,
        ) -> super::Result<Self> {
            let host_id = load_or_create_host_id(directory)
                .map_err(|_| invalid("Cannot establish ChatGPT host identity"))?;
            Ok(Self {
                version: 1,
                host_id,
                subject: identity.subject.clone(),
                client_id: identity.client_id.clone(),
            })
        }

        /// A persisted binding is never sufficient to activate credentials.
        pub fn matches_verified(&self, identity: &VerifiedIdentity) -> bool {
            self.version == 1
                && self.subject == identity.subject
                && self.client_id == identity.client_id
        }

        /// Requires a trusted owner-controlled private application directory.
        /// Existing bindings are immutable: replacement requires an explicit
        /// account reset flow, which is not implemented here.
        #[cfg(unix)]
        pub fn persist(&self, directory: &std::path::Path) -> super::Result<()> {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            check_binding_directory(directory)?;
            if load_or_create_host_id(directory).ok().as_deref() != Some(&self.host_id) {
                return Err(invalid("ChatGPT account host mismatch"));
            }
            let path = directory.join("chatgpt-account-binding.json");
            let bytes = serde_json::to_vec(self)
                .map_err(|_| invalid("Cannot encode ChatGPT account binding"))?;
            let temporary = directory.join(format!(".chatgpt-binding-{}", uuid::Uuid::new_v4()));
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)
                .map_err(|_| invalid("Cannot create private ChatGPT binding"))?;
            let result = (|| {
                file.write_all(&bytes)?;
                file.sync_all()?;
                drop(file);
                // Atomic publication without replacing an existing identity.
                std::fs::hard_link(&temporary, &path)?;
                std::fs::remove_file(&temporary)?;
                std::fs::File::open(directory)?.sync_all()
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&temporary);
                return Err(invalid("Cannot publish ChatGPT account binding"));
            }
            Ok(())
        }

        #[cfg(not(unix))]
        pub fn persist(&self, _directory: &std::path::Path) -> super::Result<()> {
            Err(invalid(
                "Protected ChatGPT account storage is unavailable on this platform",
            ))
        }

        #[cfg(unix)]
        pub fn load(directory: &std::path::Path) -> super::Result<Self> {
            use std::io::Read;
            use std::os::unix::fs::MetadataExt;
            check_binding_directory(directory)?;
            let path = directory.join("chatgpt-account-binding.json");
            let metadata = std::fs::symlink_metadata(&path)
                .map_err(|_| invalid("Cannot inspect ChatGPT account binding"))?;
            if !metadata.is_file() || metadata.mode() & 0o777 != 0o600 || metadata.nlink() != 1 {
                return Err(invalid("Insecure ChatGPT account binding"));
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .map_err(|_| invalid("Cannot open ChatGPT account binding"))?
                .take(8193)
                .read_to_end(&mut bytes)
                .map_err(|_| invalid("Cannot read ChatGPT account binding"))?;
            if bytes.len() > 8192 {
                return Err(invalid("Oversized ChatGPT account binding"));
            }
            let binding: Self = serde_json::from_slice(&bytes)
                .map_err(|_| invalid("Invalid ChatGPT account binding"))?;
            if binding.version != 1
                || !valid_client(&binding.client_id)
                || binding.subject.is_empty()
                || binding.subject.len() > 512
                || binding
                    .subject
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
                || load_or_create_host_id(directory).ok().as_deref() != Some(&binding.host_id)
            {
                return Err(invalid("Invalid ChatGPT account identity binding"));
            }
            Ok(binding)
        }

        #[cfg(not(unix))]
        pub fn load(_directory: &std::path::Path) -> super::Result<Self> {
            Err(invalid(
                "Protected ChatGPT account storage is unavailable on this platform",
            ))
        }
    }

    #[cfg(unix)]
    fn check_binding_directory(directory: &std::path::Path) -> super::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::symlink_metadata(directory)
            .map_err(|_| invalid("Cannot inspect ChatGPT account directory"))?;
        if !metadata.is_dir() || metadata.mode() & 0o077 != 0 {
            return Err(invalid("ChatGPT account directory must be private"));
        }
        Ok(())
    }

    /// Isolated OS protection primitive. Not wired to credentials or inference.
    /// A successful operation does not establish subscription entitlement.
    pub mod protected_storage {
        use super::{AccountBinding, VerifiedIdentity, invalid};
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        use sha2::{Digest, Sha256};

        const MAX_SECRET: usize = 131072;

        // Never use identity strings as executable arguments or file paths.
        fn binding_key(
            binding: &AccountBinding,
            identity: &VerifiedIdentity,
        ) -> super::super::Result<String> {
            if !binding.matches_verified(identity) {
                return Err(invalid("Protected storage identity mismatch"));
            }
            let encoded = serde_json::to_vec(binding)
                .map_err(|_| invalid("Cannot encode protected storage binding"))?;
            Ok(URL_SAFE_NO_PAD.encode(Sha256::digest(encoded)))
        }

        /// OS adapters must not fall back to plaintext or environment keys.
        pub trait Backend {
            fn seal(&self, key: &str, secret: &[u8]) -> super::super::Result<Vec<u8>>;
            fn open(&self, key: &str, record: &[u8]) -> super::super::Result<Vec<u8>>;
            fn delete(&self, _key: &str, _record: &[u8]) -> super::super::Result<()> {
                Err(invalid("Protected backend deletion unavailable"))
            }
        }

        pub fn seal(
            backend: &dyn Backend,
            binding: &AccountBinding,
            identity: &VerifiedIdentity,
            secret: &[u8],
        ) -> super::super::Result<Vec<u8>> {
            if secret.is_empty() || secret.len() > MAX_SECRET {
                return Err(invalid("Invalid protected secret size"));
            }
            let key = binding_key(binding, identity)?;
            let record = backend.seal(&key, secret)?;
            if record.is_empty() || record.len() > MAX_SECRET * 4 {
                return Err(invalid("Invalid protected storage record"));
            }
            Ok(record)
        }

        pub fn open(
            backend: &dyn Backend,
            binding: &AccountBinding,
            identity: &VerifiedIdentity,
            record: &[u8],
        ) -> super::super::Result<Vec<u8>> {
            if record.is_empty() || record.len() > MAX_SECRET * 4 {
                return Err(invalid("Invalid protected storage record"));
            }
            let key = binding_key(binding, identity)?;
            let secret = backend.open(&key, record)?;
            if secret.is_empty() || secret.len() > MAX_SECRET {
                return Err(invalid("Invalid protected secret size"));
            }
            Ok(secret)
        }

        /// A durable opaque record, never a plaintext credential.
        /// The caller must supply a trusted owner-controlled application directory.
        /// Creation never overwrites; deletion must be explicitly requested.
        #[derive(serde::Serialize, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct ProtectedRecord {
            version: u32,
            binding: String,
            payload: String,
        }

        impl ProtectedRecord {
            pub fn create(
                backend: &dyn Backend,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
                secret: &[u8],
            ) -> super::super::Result<Self> {
                Ok(Self {
                    version: 1,
                    binding: binding_key(binding, identity)?,
                    payload: URL_SAFE_NO_PAD.encode(seal(backend, binding, identity, secret)?),
                })
            }

            fn checked_payload(
                &self,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
            ) -> super::super::Result<Vec<u8>> {
                if self.version != 1
                    || self.binding != binding_key(binding, identity)?
                    || self.payload.len() > MAX_SECRET * 6
                {
                    return Err(invalid("Invalid protected record binding or version"));
                }
                let bytes = URL_SAFE_NO_PAD
                    .decode(&self.payload)
                    .map_err(|_| invalid("Invalid protected record encoding"))?;
                if bytes.is_empty() || bytes.len() > MAX_SECRET * 4 {
                    return Err(invalid("Invalid protected record length"));
                }
                Ok(bytes)
            }

            pub fn recover(
                &self,
                backend: &dyn Backend,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
            ) -> super::super::Result<Vec<u8>> {
                let bytes = self.checked_payload(binding, identity)?;
                open(backend, binding, identity, &bytes)
            }

            #[cfg(unix)]
            pub fn persist(&self, directory: &std::path::Path) -> super::super::Result<()> {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                super::check_binding_directory(directory)?;
                let path = directory.join("chatgpt-protected-record.json");
                let temporary = directory.join(format!(".protected-{}", uuid::Uuid::new_v4()));
                let bytes = serde_json::to_vec(self)
                    .map_err(|_| invalid("Cannot encode protected record"))?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&temporary)
                    .map_err(|_| invalid("Cannot create protected record"))?;
                let result = (|| {
                    file.write_all(&bytes)?;
                    file.sync_all()?;
                    drop(file);
                    std::fs::hard_link(&temporary, &path)?;
                    std::fs::remove_file(&temporary)?;
                    std::fs::File::open(directory)?.sync_all()
                })();
                if result.is_err() {
                    let _ = std::fs::remove_file(&temporary);
                    return Err(invalid("Cannot publish protected record"));
                }
                Ok(())
            }

            #[cfg(unix)]
            pub fn load(directory: &std::path::Path) -> super::super::Result<Self> {
                use std::io::Read;
                use std::os::unix::fs::MetadataExt;
                super::check_binding_directory(directory)?;
                let path = directory.join("chatgpt-protected-record.json");
                let metadata = std::fs::symlink_metadata(&path)
                    .map_err(|_| invalid("Cannot inspect protected record"))?;
                if !metadata.is_file() || metadata.mode() & 0o777 != 0o600 || metadata.nlink() != 1
                {
                    return Err(invalid("Insecure protected record"));
                }
                let mut bytes = Vec::new();
                std::fs::File::open(path)
                    .map_err(|_| invalid("Cannot open protected record"))?
                    .take((MAX_SECRET * 6 + 1025) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| invalid("Cannot read protected record"))?;
                if bytes.len() > MAX_SECRET * 6 + 1024 {
                    return Err(invalid("Oversized protected record"));
                }
                serde_json::from_slice(&bytes).map_err(|_| invalid("Malformed protected record"))
            }

            #[cfg(unix)]
            pub fn delete(
                directory: &std::path::Path,
                backend: &dyn Backend,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
            ) -> super::super::Result<()> {
                let record = Self::load(directory)?;
                let payload = record.checked_payload(binding, identity)?;
                backend.delete(&record.binding, &payload)?;
                std::fs::remove_file(directory.join("chatgpt-protected-record.json"))
                    .map_err(|_| invalid("Cannot remove protected record"))?;
                std::fs::File::open(directory)
                    .and_then(|file| file.sync_all())
                    .map_err(|_| invalid("Cannot sync protected record removal"))
            }
        }

        /// Windows-only durable state. Only the native DPAPI adapter may create
        /// or recover its payload. A tombstone is retained after deletion so a
        /// missing or interrupted write cannot silently resurrect an old record.
        #[cfg(windows)]
        pub mod windows_record {
            use super::{AccountBinding, ProtectedRecord, VerifiedIdentity, WindowsDpapi, invalid};
            use std::{
                fs::{self, File, OpenOptions},
                io::{Read, Write},
                os::windows::fs::{MetadataExt, OpenOptionsExt},
                path::{Path, PathBuf},
            };

            const LIMIT: usize = super::MAX_SECRET * 6 + 4096;
            const REPARSE_POINT: u32 = 0x400;

            #[derive(serde::Serialize, serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct State {
                version: u32,
                binding: String,
                generation: u64,
                record: Option<ProtectedRecord>,
            }

            /// Open the exclusive, non-inheritable OS file handle for this
            /// transaction. A process crash releases the handle automatically.
            fn lock(directory: &Path) -> super::super::super::Result<File> {
                let metadata = fs::symlink_metadata(directory)
                    .map_err(|_| invalid("Cannot inspect Windows credential directory"))?;
                if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
                    return Err(invalid("Unsafe Windows credential directory"));
                }
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .custom_flags(0x00200000)
                    .open(directory.join("chatgpt-record.lock"))
                    .map_err(|_| invalid("Windows credential transaction unavailable"))?;
                let metadata = file
                    .metadata()
                    .map_err(|_| invalid("Cannot inspect Windows credential lock"))?;
                if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
                    return Err(invalid("Unsafe Windows credential lock"));
                }
                Ok(file)
            }

            fn state_path(directory: &Path) -> PathBuf {
                directory.join("chatgpt-protected-state.json")
            }

            fn read_state(directory: &Path) -> super::super::super::Result<Option<State>> {
                let path = state_path(directory);
                let file = match OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .custom_flags(0x00200000)
                    .open(path)
                {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(_) => return Err(invalid("Cannot open Windows credential state")),
                };
                let metadata = file
                    .metadata()
                    .map_err(|_| invalid("Cannot inspect Windows credential state"))?;
                if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
                    return Err(invalid("Unsafe Windows credential state"));
                }
                let mut bytes = Vec::new();
                file.take((LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| invalid("Cannot read Windows credential state"))?;
                if bytes.len() > LIMIT {
                    return Err(invalid("Oversized Windows credential state"));
                }
                let state: State = serde_json::from_slice(&bytes)
                    .map_err(|_| invalid("Malformed Windows credential state"))?;
                if state.version != 1 || state.generation == 0 {
                    return Err(invalid("Invalid Windows credential state"));
                }
                Ok(Some(state))
            }

            fn write_state(directory: &Path, state: &State) -> super::super::super::Result<()> {
                use std::os::windows::ffi::OsStrExt;
                #[link(name = "kernel32")]
                unsafe extern "system" {
                    fn MoveFileExW(old: *const u16, new: *const u16, flags: u32) -> i32;
                }
                let bytes = serde_json::to_vec(state)
                    .map_err(|_| invalid("Cannot encode Windows credential state"))?;
                if bytes.len() > LIMIT {
                    return Err(invalid("Oversized Windows credential state"));
                }
                let temp = directory.join(format!(".dpapi-{}.tmp", uuid::Uuid::new_v4()));
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .share_mode(0)
                    .open(&temp)
                    .map_err(|_| invalid("Cannot create Windows credential state"))?;
                let result = (|| {
                    file.write_all(&bytes)?;
                    file.sync_all()?;
                    drop(file);
                    let wide = |path: &Path| {
                        path.as_os_str()
                            .encode_wide()
                            .chain(std::iter::once(0))
                            .collect::<Vec<_>>()
                    };
                    let old = wide(&temp);
                    let new = wide(&state_path(directory));
                    // SAFETY: both buffers are NUL-terminated and live for the
                    // call. Same-directory replacement; no cross-volume copy.
                    if unsafe { MoveFileExW(old.as_ptr(), new.as_ptr(), 1 | 8) } == 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&temp);
                    return Err(invalid("Cannot commit Windows credential state"));
                }
                Ok(())
            }

            fn verify_state(
                state: &State,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
            ) -> super::super::super::Result<()> {
                if state.binding != super::binding_key(binding, identity)? {
                    return Err(invalid("Windows credential identity mismatch"));
                }
                Ok(())
            }

            /// The caller supplies an owner-controlled directory. DPAPI, not
            /// inherited directory permissions, protects credential contents.
            pub fn create(
                directory: &Path,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
                secret: &[u8],
            ) -> super::super::super::Result<()> {
                let _guard = lock(directory)?;
                if read_state(directory)?.is_some() {
                    return Err(invalid("Windows credential state already exists"));
                }
                let record = ProtectedRecord::create(&WindowsDpapi, binding, identity, secret)?;
                write_state(
                    directory,
                    &State {
                        version: 1,
                        binding: super::binding_key(binding, identity)?,
                        generation: 1,
                        record: Some(record),
                    },
                )
            }

            pub fn recover(
                directory: &Path,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
            ) -> super::super::super::Result<(u64, Vec<u8>)> {
                let _guard = lock(directory)?;
                let state = read_state(directory)?
                    .ok_or_else(|| invalid("Windows credential state absent"))?;
                verify_state(&state, binding, identity)?;
                let record = state
                    .record
                    .ok_or_else(|| invalid("Windows credential state deleted"))?;
                Ok((
                    state.generation,
                    record.recover(&WindowsDpapi, binding, identity)?,
                ))
            }

            /// Compare-and-swap the current generation. Validate the old
            /// ciphertext before replacing it; stale writers fail closed.
            pub fn rotate(
                directory: &Path,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
                expected_generation: u64,
                secret: &[u8],
            ) -> super::super::super::Result<()> {
                let _guard = lock(directory)?;
                let mut state = read_state(directory)?
                    .ok_or_else(|| invalid("Windows credential state absent"))?;
                verify_state(&state, binding, identity)?;
                if state.generation != expected_generation {
                    return Err(invalid("Stale Windows credential generation"));
                }
                let old = state
                    .record
                    .as_ref()
                    .ok_or_else(|| invalid("Windows credential state deleted"))?;
                old.recover(&WindowsDpapi, binding, identity)?;
                state.generation = state
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| invalid("Windows credential generation exhausted"))?;
                state.record = Some(ProtectedRecord::create(
                    &WindowsDpapi,
                    binding,
                    identity,
                    secret,
                )?);
                write_state(directory, &state)
            }

            /// Publish a tombstone instead of unlinking the active state.
            /// This is logical deletion, not secure erasure or token revocation.
            pub fn delete(
                directory: &Path,
                binding: &AccountBinding,
                identity: &VerifiedIdentity,
                expected_generation: u64,
            ) -> super::super::super::Result<()> {
                let _guard = lock(directory)?;
                let mut state = read_state(directory)?
                    .ok_or_else(|| invalid("Windows credential state absent"))?;
                verify_state(&state, binding, identity)?;
                if state.generation != expected_generation || state.record.is_none() {
                    return Err(invalid("Stale or deleted Windows credential state"));
                }
                state.generation = state
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| invalid("Windows credential generation exhausted"))?;
                state.record = None;
                write_state(directory, &state)
            }
        }

        #[cfg(windows)]
        pub struct WindowsDpapi;

        #[cfg(windows)]
        impl Backend for WindowsDpapi {
            fn seal(&self, key: &str, secret: &[u8]) -> super::super::Result<Vec<u8>> {
                bounded_dpapi(key, secret, false)
            }

            fn open(&self, key: &str, record: &[u8]) -> super::super::Result<Vec<u8>> {
                bounded_dpapi(key, record, true)
            }
        }

        // At most one native operation may remain in flight after a timeout.
        // DPAPI itself is synchronous and cannot safely be cancelled by killing a thread.
        #[cfg(windows)]
        fn bounded_dpapi(key: &str, data: &[u8], decrypt: bool) -> super::super::Result<Vec<u8>> {
            use std::sync::atomic::{AtomicBool, Ordering};
            static BUSY: AtomicBool = AtomicBool::new(false);
            if key.len() > 1024 || data.is_empty() || data.len() > MAX_SECRET * 4 {
                return Err(invalid("Invalid DPAPI request size"));
            }
            if BUSY.swap(true, Ordering::AcqRel) {
                return Err(invalid("DPAPI operation already in flight"));
            }
            let key = key.to_owned();
            let data = data.to_vec();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let worker = std::thread::Builder::new().spawn(move || {
                struct Release;
                impl Drop for Release {
                    fn drop(&mut self) {
                        BUSY.store(false, Ordering::Release);
                    }
                }
                let release = Release;
                let result = dpapi(&key, &data, decrypt);
                drop(release);
                let _ = tx.send(result);
            });
            if worker.is_err() {
                BUSY.store(false, Ordering::Release);
                return Err(invalid("Cannot start DPAPI operation"));
            }
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .map_err(|_| invalid("DPAPI operation timed out or failed"))?
        }

        // Native current-user DPAPI; no machine scope, UI, subprocess or key file.
        #[cfg(windows)]
        fn dpapi(key: &str, data: &[u8], decrypt: bool) -> super::super::Result<Vec<u8>> {
            use std::{ffi::c_void, ptr};
            #[repr(C)]
            struct Blob {
                size: u32,
                data: *mut u8,
            }
            #[link(name = "crypt32")]
            unsafe extern "system" {
                fn CryptProtectData(
                    input: *const Blob,
                    description: *const u16,
                    entropy: *const Blob,
                    reserved: *mut c_void,
                    prompt: *mut c_void,
                    flags: u32,
                    output: *mut Blob,
                ) -> i32;
                fn CryptUnprotectData(
                    input: *const Blob,
                    description: *mut *mut u16,
                    entropy: *const Blob,
                    reserved: *mut c_void,
                    prompt: *mut c_void,
                    flags: u32,
                    output: *mut Blob,
                ) -> i32;
            }
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn LocalFree(memory: *mut c_void) -> *mut c_void;
            }
            let input = Blob {
                size: data.len() as u32,
                data: data.as_ptr().cast_mut(),
            };
            let entropy = Blob {
                size: key.len() as u32,
                data: key.as_ptr().cast_mut(),
            };
            let mut output = Blob {
                size: 0,
                data: ptr::null_mut(),
            };
            // SAFETY: buffers remain live throughout synchronous DPAPI call;
            // returned allocation belongs to LocalFree.
            let result = unsafe {
                if decrypt {
                    CryptUnprotectData(
                        &input,
                        ptr::null_mut(),
                        &entropy,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        1,
                        &mut output,
                    )
                } else {
                    CryptProtectData(
                        &input,
                        ptr::null(),
                        &entropy,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        1,
                        &mut output,
                    )
                }
            };
            if result == 0 || output.data.is_null() {
                return Err(invalid("Windows DPAPI operation failed"));
            }
            let bytes = if output.size as usize <= MAX_SECRET * 4 {
                // SAFETY: DPAPI owns a valid buffer of the returned length.
                Some(unsafe {
                    std::slice::from_raw_parts(output.data, output.size as usize).to_vec()
                })
            } else {
                None
            };
            // SAFETY: release the allocation exactly once using its allocator.
            unsafe {
                LocalFree(output.data.cast());
            }
            bytes.ok_or_else(|| invalid("Oversized DPAPI response"))
        }

        /// Linux Secret Service adapter using the installed libsecret helper.
        /// The opaque reference is not a secret; actual bytes live in the keyring.
        #[cfg(target_os = "linux")]
        pub struct LinuxSecretService;

        #[cfg(target_os = "linux")]
        impl Backend for LinuxSecretService {
            fn seal(&self, key: &str, secret: &[u8]) -> super::super::Result<Vec<u8>> {
                let reference = uuid::Uuid::new_v4().to_string();
                let encoded = URL_SAFE_NO_PAD.encode(secret);
                secret_tool("store", key, &reference, Some(encoded.as_bytes()))?;
                Ok(reference.into_bytes())
            }

            fn open(&self, key: &str, record: &[u8]) -> super::super::Result<Vec<u8>> {
                let reference = std::str::from_utf8(record)
                    .map_err(|_| invalid("Invalid Secret Service reference"))?;
                let id = uuid::Uuid::parse_str(reference)
                    .map_err(|_| invalid("Invalid Secret Service reference"))?;
                if id.is_nil() || id.to_string() != reference {
                    return Err(invalid("Invalid Secret Service reference"));
                }
                let output = secret_tool("lookup", key, reference, None)?;
                let encoded = std::str::from_utf8(&output)
                    .map_err(|_| invalid("Invalid Secret Service response"))?;
                URL_SAFE_NO_PAD
                    .decode(encoded.trim_end_matches(['\r', '\n']))
                    .map_err(|_| invalid("Invalid Secret Service response"))
            }

            fn delete(&self, key: &str, record: &[u8]) -> super::super::Result<()> {
                let reference = std::str::from_utf8(record)
                    .map_err(|_| invalid("Invalid Secret Service reference"))?;
                let id = uuid::Uuid::parse_str(reference)
                    .map_err(|_| invalid("Invalid Secret Service reference"))?;
                if id.is_nil() || id.to_string() != reference {
                    return Err(invalid("Invalid Secret Service reference"));
                }
                secret_tool("clear", key, reference, None)?;
                Ok(())
            }
        }

        #[cfg(target_os = "linux")]
        fn secret_tool(
            operation: &str,
            key: &str,
            reference: &str,
            input: Option<&[u8]>,
        ) -> super::super::Result<Vec<u8>> {
            use std::{
                io::{Read, Write},
                process::{Command, Stdio},
                thread,
                time::{Duration, Instant},
            };
            // Fixed executable path; no shell, no secret in argv or environment.
            let mut command = Command::new("/usr/bin/secret-tool");
            command.arg(operation);
            if operation == "store" {
                command.arg("--label=Aicoder dormant credential");
            }
            let mut child = command
                .args([
                    "application",
                    "aicoder",
                    "binding",
                    key,
                    "record",
                    reference,
                ])
                .stdin(if input.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| invalid("Secret Service helper unavailable"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| invalid("Secret Service output unavailable"))?;
            let reader = thread::spawn(move || {
                let mut bytes = Vec::new();
                stdout
                    .take((MAX_SECRET * 4 + 1) as u64)
                    .read_to_end(&mut bytes)?;
                Ok::<_, std::io::Error>(bytes)
            });
            let writer = input.map(|bytes| {
                let bytes = bytes.to_vec();
                let stdin = child.stdin.take();
                thread::spawn(move || {
                    stdin
                        .ok_or_else(|| std::io::Error::other("missing stdin"))?
                        .write_all(&bytes)
                })
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(invalid("Secret Service operation timed out or failed"));
                    }
                }
            };
            if !status.success() {
                return Err(invalid("Secret Service operation failed"));
            }
            while !reader.is_finished() || writer.as_ref().is_some_and(|w| !w.is_finished()) {
                if Instant::now() >= deadline {
                    return Err(invalid("Secret Service pipe timed out"));
                }
                thread::sleep(Duration::from_millis(10));
            }
            if let Some(writer) = writer {
                writer
                    .join()
                    .map_err(|_| invalid("Secret Service input failed"))?
                    .map_err(|_| invalid("Secret Service input failed"))?;
            }
            let output = reader
                .join()
                .map_err(|_| invalid("Secret Service output failed"))?
                .map_err(|_| invalid("Secret Service output failed"))?;
            if output.len() > MAX_SECRET * 4 {
                return Err(invalid("Oversized Secret Service response"));
            }
            Ok(output)
        }
    }

    fn valid_client(value: &str) -> bool {
        value.starts_with("oaiapp_")
            && value.len() > 7
            && value.len() <= 256
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    }

    /// Check the token response's grants, never the callback's scope hint.
    pub fn has_plan_permission(granted: &str) -> bool {
        let scopes: std::collections::BTreeSet<_> = granted.split_ascii_whitespace().collect();
        [
            "openid",
            "offline_access",
            "resource.invoke",
            "chatgpt.tokens.use.direct",
        ]
        .iter()
        .all(|scope| scopes.contains(scope))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const HOST: &str = "urn:uuid:12345678-1234-4234-8234-123456789abc";

        fn callback(attempt: &RegistrationAttempt, client: Option<&str>) -> Url {
            let mut url = Url::parse(&attempt.redirect).unwrap();
            url.query_pairs_mut()
                .append_pair("state", &attempt.state)
                .append_pair("code", "fixture-code");
            if let Some(client) = client {
                url.query_pairs_mut().append_pair("client_id", client);
            }
            url
        }

        #[test]
        fn registration_and_exchange_use_issued_identity_and_exact_redirect() {
            let attempt = RegistrationAttempt::new(HOST, 12345, None).unwrap();
            let url = attempt.authorization_url();
            let fields: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(fields["client_id"], "dynamic_agent_client");
            assert_eq!(fields["agent_name_hint"], "Aicoder");
            assert_eq!(fields["scope"], SCOPES);
            assert_eq!(fields["ext_agent_host_id"], HOST);
            assert_eq!(fields["resource"], RESOURCE);
            assert_eq!(fields["code_challenge_method"], "S256");
            assert!(!url.as_str().contains("credit"));
            let response = callback(&attempt, Some("oaiapp_fixture"));
            let exchange = attempt.accept(&response).unwrap();
            assert_eq!(exchange.issued_client_id, "oaiapp_fixture");
            assert_eq!(exchange.form["client_id"], "oaiapp_fixture");
            assert_eq!(exchange.form["redirect_uri"], fields["redirect_uri"]);
            assert_eq!(exchange.expected_nonce, fields["nonce"]);
            assert!(!exchange.form.contains_key("client_secret"));
        }

        #[test]
        fn rejects_wrong_state_duplicate_callback_and_identity_replacement() {
            let attempt = RegistrationAttempt::new(HOST, 12345, None).unwrap();
            let mut response = callback(&attempt, Some("oaiapp_fixture"));
            response.query_pairs_mut().append_pair("state", "forged");
            assert!(attempt.accept(&response).is_err());
            let attempt = RegistrationAttempt::new(HOST, 12345, Some("oaiapp_original")).unwrap();
            let response = callback(&attempt, Some("oaiapp_other"));
            assert!(attempt.accept(&response).is_err());
            let attempt = RegistrationAttempt::new(HOST, 12345, None).unwrap();
            let response = callback(&attempt, Some("dynamic_agent_client"));
            assert!(attempt.accept(&response).is_err());
            let attempt = RegistrationAttempt::new(HOST, 12345, None).unwrap();
            let mut response = callback(&attempt, Some("oaiapp_fixture"));
            response.set_path("/other");
            assert!(attempt.accept(&response).is_err());
        }

        #[test]
        fn callback_headers_require_exact_host_and_complete_request() {
            let good =
                "GET /auth/callback?code=a&state=b HTTP/1.1\r\nHost: 127.0.0.1:12345\r\n\r\n";
            assert!(parse_callback_headers(good.as_bytes(), 12345).is_some());
            assert!(parse_callback_headers(good.as_bytes(), 12346).is_none());
            assert!(parse_callback_headers(good.trim_end().as_bytes(), 12345).is_none());
            let duplicate = good.replace("\r\n\r\n", "\r\nHost: evil.example\r\n\r\n");
            assert!(parse_callback_headers(duplicate.as_bytes(), 12345).is_none());
        }

        #[cfg(windows)]
        static DPAPI_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

        #[cfg(any(unix, windows))]
        #[test]
        fn issued_registration_survives_failed_exchange_and_rejects_identity_change() {
            use std::io::Write;
            #[cfg(unix)]
            use std::os::unix::fs::PermissionsExt;
            use std::sync::atomic::{AtomicUsize, Ordering};
            #[cfg(windows)]
            let _guard = DPAPI_TEST_LOCK.lock().unwrap();

            struct Browser<'a> {
                expected: &'a str,
                returned: Option<&'a str>,
                obstruct: Option<&'a std::path::Path>,
            }
            impl super::super::BrowserOpener for Browser<'_> {
                fn open(&self, url: &Url) -> super::super::Result<()> {
                    let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
                    assert_eq!(query["client_id"], self.expected);
                    assert_eq!(
                        query.contains_key("agent_name_hint"),
                        self.expected == "dynamic_agent_client"
                    );
                    if let Some(path) = self.obstruct {
                        std::fs::create_dir(path).unwrap();
                    }
                    let mut callback = Url::parse(&query["redirect_uri"]).unwrap();
                    callback
                        .query_pairs_mut()
                        .append_pair("state", &query["state"])
                        .append_pair("code", "fixture-code");
                    if let Some(client) = self.returned {
                        callback.query_pairs_mut().append_pair("client_id", client);
                    }
                    let port = callback.port().unwrap();
                    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    write!(
                        stream,
                        "GET {}?{} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
                        callback.path(),
                        callback.query().unwrap()
                    )
                    .unwrap();
                    Ok(())
                }
            }
            struct Transport<'a> {
                directory: &'a std::path::Path,
                calls: AtomicUsize,
                fail: bool,
            }
            impl super::super::OAuthTransport for Transport<'_> {
                fn execute(
                    &self,
                    request: super::super::OAuthRequest,
                    _: &super::super::CancellationToken,
                ) -> super::super::Result<super::super::OAuthResponse> {
                    self.calls.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(request.url().as_str(), TOKEN);
                    let host = load_or_create_host_id(self.directory).unwrap();
                    let persisted = load_registration(self.directory, &host).unwrap().unwrap();
                    let form: BTreeMap<_, _> = url::form_urlencoded::parse(request.body())
                        .into_owned()
                        .collect();
                    assert_eq!(persisted.client_id, "oaiapp_fixture");
                    assert_eq!(form["client_id"], persisted.client_id);
                    assert_eq!(form["code"], "fixture-code");
                    assert!(!form["code_verifier"].is_empty());
                    if self.fail {
                        return Err(invalid("Offline fixture transport failure"));
                    }
                    Ok(super::super::OAuthResponse {
                        status: 200,
                        body: serde_json::to_vec(&serde_json::json!({
                            "id_token": "fixture.id.token",
                            "access_token": "fixture-access",
                            "refresh_token": "fixture-refresh",
                            "token_type": "Bearer",
                            "expires_in": 3600,
                            "scope": SCOPES
                        }))
                        .unwrap(),
                    })
                }
            }
            let directory =
                std::env::temp_dir().join(format!("aicoder-registration-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            #[cfg(unix)]
            let path = directory.join("chatgpt-issued-registration.json");
            #[cfg(windows)]
            let path = directory.join("chatgpt-issued-registration.dpapi");
            let cancellation = super::super::CancellationToken::new();
            let mut transport = Transport {
                directory: &directory,
                calls: AtomicUsize::new(0),
                fail: true,
            };

            // A storage failure blocks the exchange, even after a valid callback.
            let browser = Browser {
                expected: "dynamic_agent_client",
                returned: Some("oaiapp_fixture"),
                obstruct: Some(&path),
            };
            let result = authorize_with(&directory, None, &browser, &transport, &cancellation);
            assert!(result.is_err());
            assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
            std::fs::remove_dir(&path).unwrap();

            let browser = Browser {
                expected: "dynamic_agent_client",
                returned: Some("oaiapp_fixture"),
                obstruct: None,
            };
            let result = authorize_with(&directory, None, &browser, &transport, &cancellation);
            assert!(result.is_err());
            assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
            let original = std::fs::read(&path).unwrap();
            assert!(!String::from_utf8_lossy(&original).contains("fixture-code"));
            assert!(!String::from_utf8_lossy(&original).contains("token"));
            transport.fail = false;

            // Fresh sign-in reuses the durable identity; changed callback and
            // caller-supplied identities do not reach the token endpoint.
            let changed = Browser {
                expected: "oaiapp_fixture",
                returned: Some("oaiapp_other"),
                obstruct: None,
            };
            let result = authorize_with(&directory, None, &changed, &transport, &cancellation);
            assert!(result.is_err());
            assert!(
                authorize_with(
                    &directory,
                    Some("oaiapp_other"),
                    &changed,
                    &transport,
                    &cancellation
                )
                .is_err()
            );
            assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
            let returning = Browser {
                expected: "oaiapp_fixture",
                returned: None,
                obstruct: None,
            };
            let authorization =
                authorize_with(&directory, None, &returning, &transport, &cancellation).unwrap();
            assert_eq!(authorization.issued_client_id, "oaiapp_fixture");
            assert_eq!(transport.calls.load(Ordering::SeqCst), 2);
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert!(!directory.join("chatgpt-account-binding.json").exists());
            assert!(!directory.join("chatgpt-protected-record.json").exists());

            // Corrupt or insecure records are not replaced or bypassed.
            std::fs::write(&path, b"corrupt").unwrap();
            let result = authorize_with(&directory, None, &returning, &transport, &cancellation);
            assert!(result.is_err());
            assert_eq!(std::fs::read(&path).unwrap().as_slice(), b"corrupt");
            std::fs::write(&path, original).unwrap();
            #[cfg(unix)]
            {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
                let result =
                    authorize_with(&directory, None, &returning, &transport, &cancellation);
                assert!(result.is_err());
            }
            #[cfg(windows)]
            {
                assert!(load_registration(&directory, HOST).is_err());
                let host = load_or_create_host_id(&directory).unwrap();
                assert!(persist_registration(&directory, &host, "oaiapp_other").is_err());
                assert!(load_registration(&directory, &host).unwrap().is_some());
                assert!(!directory.join("chatgpt-protected-state.json").exists());
            }
            assert_eq!(transport.calls.load(Ordering::SeqCst), 2);
            std::fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn token_response_is_unverified_and_requires_exact_plan_grants() {
            let body = serde_json::json!({
                "id_token": "fixture.id.token",
                "access_token": "fixture-access",
                "refresh_token": "fixture-refresh",
                "token_type": "Bearer",
                "expires_in": 3600,
                "scope": SCOPES
            });
            let response = |status, body: &serde_json::Value| super::super::OAuthResponse {
                status,
                body: serde_json::to_vec(body).unwrap(),
            };
            assert!(parse_tokens(response(200, &body)).is_ok());
            assert!(parse_tokens(response(302, &body)).is_err());
            let mut invalid = body.clone();
            invalid["scope"] = serde_json::json!("openid offline_access resource.invoke");
            assert!(parse_tokens(response(200, &invalid)).is_err());
            invalid["scope"] = serde_json::json!(format!("{SCOPES} unexpected.credit"));
            assert!(parse_tokens(response(200, &invalid)).is_err());
            invalid = body;
            invalid["refresh_token"] = serde_json::json!("");
            assert!(parse_tokens(response(200, &invalid)).is_err());
        }

        #[test]
        fn host_identity_persists_and_corruption_is_not_replaced() {
            let directory =
                std::env::temp_dir().join(format!("aicoder-host-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            let first = load_or_create_host_id(&directory).unwrap();
            assert_eq!(load_or_create_host_id(&directory).unwrap(), first);
            std::fs::write(directory.join("chatgpt-host-id"), "corrupt").unwrap();
            assert!(load_or_create_host_id(&directory).is_err());
            assert_eq!(
                std::fs::read_to_string(directory.join("chatgpt-host-id")).unwrap(),
                "corrupt"
            );
            std::fs::remove_dir_all(directory).unwrap();
        }

        // Public, offline-only RSA-2048 fixture; no live account or private key.
        const SIGNED_IDENTITY: &str = r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSJ9.qU9gm02Beav2c_c5kISLW-kwSzg65mXRLMWp3qJL54-58HOlbCs9wiWiUQkx1gxCdxU49RwQu658IK4qkWCmh1ssGpXnW6MF6JHOz403TGXrW0OaFuj_Hb5haqCk544mT1wJDC__3pVNAmWANPPDLCgxs0hrfGmN0wkf92xR0FHPnIKhwhsp9qwElyCLRp0VO8M3OXrDLSEzQixREozku6d7h-cHkq1RqD52SW_zZiyOb0p6lO_JrV1_XlLMWzjSpfAD3sWgvC1qO5uPxUvrf63hbhcjXt5oqHr4lc32z0REUfvqkymCcb89usFAHE01VFjS-4xirPz-jAu7k5U7wA"#;
        const FIXTURE_JWKS: &[u8] = br#"{"keys":[{"kid":"offline-fixture","kty":"RSA","alg":"RS256","use":"sig","key_ops":["verify"],"n":"r0peJGL9YybwbKCm-z23rMU985Hocn2mrO0hI3sQ0Zz3nHaX5V3jcWmAakzx4x5-Oz6XrOPWQPf1T4hbU7xpd6-nVh9XEkSTdUmTftMj-fitbIyotg2xAByzSaCCcteSsqmiYmiFFJ0hEg__gKU_U3bVc2eCakNdKWq0VZdQRJ1PAPoCrG-q3FKCN5ZMQtQFqfLMrpGS3dqBqmJ3lh-POyDw6BnFYVKbeE4lYdz5vDt46dPP8Ho4zraMI4aNwECcn-3Ofl78Ma20jRpxSIBHxWroNPAOU-H1uN_cM7thobdpBAsAGACczHFEYZNv9jSUTZKrgEeeqGD1xnDo81UwzQ","e":"AQAB"}]}"#;

        #[test]
        fn signed_identity_accepts_valid_and_rejects_signed_invalid_claims() {
            let verified = verify_identity(
                SIGNED_IDENTITY,
                FIXTURE_JWKS,
                "oaiapp_fixture",
                "fixture-nonce",
                100,
                None,
            )
            .unwrap();
            assert_eq!(verified.subject(), "fixture-subject");
            assert_eq!(verified.client_id(), "oaiapp_fixture");
            let invalid = [
                (
                    "issuer",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2ludmFsaWQuZXhhbXBsZSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSJ9.BHvFxSLgvLa4rW4S7DxgbvCrz4D1NVUK1tQZX8N1v_SM2WnDFlTGVVxcmLaRkQARA5RLXTWWVnCN0nLOur6RAuWf0Qnsyzn6qs_DIFvlYutnrQJWOs-5PVfmXhbLfqEDJrSB-jg4z4cuIlhK5MNL4GH1EKNBr-bn9OzvmtwNUOk6PGdijwod3r6aUdtEG-go5FHMXyocQqh7iZKG2CqN0dFSDmzFHm6Z5IDLzMTKAWjkODRI6ITJLuJHYguEcCCz_XNO0CIQq4-9mOMhh2aRePIw6hxUmrhZEQumKbOilz-DT1q27osKr5pixDi6TihlFZpmI3YFg4x6lqNOGHuu_w"#,
                ),
                (
                    "audience",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9vdGhlciIsImV4cCI6MjAwLCJpYXQiOjkwLCJub25jZSI6ImZpeHR1cmUtbm9uY2UifQ.q2XHhvx8-QRIGlGa463W4GuHYVcEp9JspHLjjT66kluwcqyi6gMUV1qdeVVJkNQtd96VhdGJ1Ip0Q42gPD_JzkgwjBy49ucAUc0I3NNGFlLtKNqBu4kQwu6nmv5-YKL0LYeuJgT_fuAzJWA7eZuEvG7XFdMGngh4gA_lG2jYtSipFVCJRaifXn1dhKOfCOK0Dhg4Cc9o0h4EQ3_b0O_SskGXl2BXvjSK-sE_ioaf-EE5XDG5z32YiOFBeCeBqYmvvRCLayp6e5nr3Z-x92DNMPMvlqoK-JvMqcGZ882pD2A_2DWazSN2_H0hYps4sm5Pr4E4dG6lpLDvT61UiE3E_w"#,
                ),
                (
                    "nonce",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoib3RoZXIifQ.h7pCR-0eRsQyZ4PVTbvS955B-EaDgfnnD7Y5l5PbcIyyvZ87EgQyOi1FJgu4uMzXl8xzTMSrOphcf2wqzk9xjyU56QuFWLiixUn0GxZh3dAhPl6vuGBcPM-WI8R_XIXB9uR2Wgtsnd4O5Qm6oC83Dz1rPgDbSSWV4pSOyhLbsOseIIPaK9zlJXzEfFhZeFH3YVNUVGe194hXlpNiwlW5EWQGyLIGZ4OaCJ8olmuUg_mM_xwVU8HKXkxXqgsBXcj7GfDIxGdJ4F2lelzzcp237slzSa4QfgtdzucFqXC2fWfgpxZZNQDBkpjxdfrJxKLUt-K2pNU3vMxq0kv-v0y2xw"#,
                ),
                (
                    "expiry",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoxMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSJ9.hg8RzF6vkYmA8gXXnqRDDUYrnMRKqAm-jmiRxP86iacySAzMdWh4SQxfxj5fI9gKEB-cq83LschKc15R6Ka7FkHrFvDj6s8cTqUpC8BmzqjCKf_M-6U6QDb5hOOXtEqvcfG42QQs0WdyC2i7hBaXxo0HQdtkiF01oFOXuxDQ2gEesIIOj11XAg4QXrqITDVys1G1szOty6FYc88aK0x-ftIy5XsUcLk7KhEEJ2G3smYqOYqyvVdoBsHbAbyVire3gXHCNO7ns7HZz533TAruAuSlcuvcSR5Ie15xVRsx4hKkrJNNrygiWxOQZekJs75TPq7mzytGnw7Ra10Or11Cng"#,
                ),
                (
                    "future iat",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6MTYxLCJub25jZSI6ImZpeHR1cmUtbm9uY2UifQ.cJRkgbqpTA-46svIf9W6UkOa84Hh_oGt8qCt0ZK0ESswDSaLcVkVoJxxiDbUdlixn7JQIF4fLiXk_ZK83alRF9IYtEOD_ieT9QXKo3fX-3cGSRQ_G0cZGpEqA32fHf-UrGVufW27MCKJagDCOk8QLUK6FYJmoWoKOhmAZUvrocMTDGkK0pQ7INumZO43EbITeg8wj0_kJmOISX154g7_sSjpt9lcKpT6UF1u1i26JF6JDFtYJ_L0WmeB3bSEYr-vXiCaYADc0GcNOg1p0hx1x22HpP3Enm_Hk922Mkx19pwpux4jRNqEOCXRGYW2-XweY3ccEGD1XLNn3AFO_RlLgw"#,
                ),
                (
                    "future nbf",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSIsIm5iZiI6MTAxfQ.Gd3Cntk-9QnfHLOGKM7qk3bTasECNFAZ9-ASChKiWQExZDDl7P_sNl5p5SJN7jF4dyKCjyq02h2RSVAnkmSnYNLAMXuZ3CXgXlvXeQAfoUTomizLlKTeNBs6Fb7PY47hDfCR-yohueeWs0ARR4Kyeesv22OeYcF9G-AQKyI7tpMPs7ke8NkKGJi05HxQuBmDvqO7tc8A1RrexnAmIoKib8lXQIDuA1LlQmcvnXhI_mzya0_5pD93RMSfr12SQkrNoFdPTMQLhKuA8n0hbKruH9uG5Igwqe0eGZ0ruU2TYT2eCe4gLmxN_7Czi1a81eWAX1bZpIP60h6t-kXaOl47sg"#,
                ),
                (
                    "subject",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6IiIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSJ9.nzFrU4dYnZw6QoSu8dUNLpdELQFopqeHLvPBgIM63Dyhf1Dz2mSaKBHLuoth2aAod-eNQa8YnxenUgLcBu2eR4v1dWqn6_feg84DP2tYnn2Lh7HAdTOx1T82RAlK3Q-FXBKkQusoFzBX0vxlbcYLPDzqEONBoQVOEYGtdFWpvhaxq_Etnd26bj_Kp5nVixGw1HCf3k8pIy6HKp2wqj4G8sp62-L-x8Y-nZ0yKm2E3S6VDE-mJqBSSy3vpr68Ec_5V_p9p21zwEaue1GQg44p2xwooyNx505bbvyG_vmiPeVM6T1SU0T7Z4u4A4WE3HC389DX8YBM_D4mfDDMa0y4DQ"#,
                ),
                (
                    "azp",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwiZXhwIjoyMDAsImlhdCI6OTAsIm5vbmNlIjoiZml4dHVyZS1ub25jZSIsImF6cCI6Im9haWFwcF9vdGhlciJ9.eWqPj90TSl1Q5xXSdmixBvvpg4VbIpntUmmcc4mBxOvLvjDehqw71g_kJQhfwj8IpXE8KXWUnAZGrNP6cyTt1RRo-WKYeUFPA7HnWID-FnvVqRcRR45VDKECkgkuD2DBmR2AN4_lOI2W_XYITa7Tj01PGqt6Xsi5Mq5PqCl2tgSQ6lzoV_babydWeI1YBQaYdW6Uto-plKpBlLp8QrL0V4L2_6pKWDedJLuQNdAgSy8CRWVUgeQDXqcggGMI-wkA_TPMBTodorBkzNVuTaKFSV9rCcl9aBJObO1SHmig7-fXFKS0FlqBeIwTEAW7k6SpvZmpVw-7XWq8p8wwx9hsXA"#,
                ),
                (
                    "multiple audience",
                    r#"eyJhbGciOiJSUzI1NiIsImtpZCI6Im9mZmxpbmUtZml4dHVyZSJ9.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6ImZpeHR1cmUtc3ViamVjdCIsImF1ZCI6WyJvYWlhcHBfZml4dHVyZSIsIm90aGVyIl0sImV4cCI6MjAwLCJpYXQiOjkwLCJub25jZSI6ImZpeHR1cmUtbm9uY2UifQ.X3GGXwvM074QVJIjwQ1qlsM1JOn47aHD5Z2EtN3TqQNNqBvXSc8FEr8Zij4CjRYOKxwAdJLDjCrAtOjx6xarrPK524um8sU1kv2G9oCosrEwdA8n72WF2qsJchQBOe_4XSwfSpWgqV8yJQMvNRgvQHwpKpFKoMhCOLM5YlhQJM6QqszumOC474AYiA2PqvYXBr0RQLhkV3P8P99cKY-VuLmHiydn2HCMXU8gQHV3rJ7AZvHz_tTgr94xs4F-Vl1Pe34MW247kHv8xgHe0zm5wRj0SHNOz4TrGI04PQREiNdYSEHpmsOn6nxtu0i7Dp5-kl5NigX66K5nL5qKxs95yg"#,
                ),
            ];
            for (label, token) in invalid {
                assert!(
                    verify_identity(
                        token,
                        FIXTURE_JWKS,
                        "oaiapp_fixture",
                        "fixture-nonce",
                        100,
                        None,
                    )
                    .is_err(),
                    "{label}"
                );
            }
            assert!(
                verify_identity(
                    SIGNED_IDENTITY,
                    FIXTURE_JWKS,
                    "oaiapp_fixture",
                    "fixture-nonce",
                    100,
                    Some(&verified),
                )
                .is_ok()
            );
            let other = VerifiedIdentity {
                subject: "other-subject".into(),
                client_id: "oaiapp_fixture".into(),
            };
            assert!(
                verify_identity(
                    SIGNED_IDENTITY,
                    FIXTURE_JWKS,
                    "oaiapp_fixture",
                    "fixture-nonce",
                    100,
                    Some(&other),
                )
                .is_err()
            );
        }

        #[test]
        fn signed_identity_rejects_tampering_and_ambiguous_keys() {
            use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
            let parts: Vec<_> = SIGNED_IDENTITY.split('.').collect();
            let mut signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
            signature[0] ^= 1;
            let bad_signature = format!(
                "{}.{}.{}",
                parts[0],
                parts[1],
                URL_SAFE_NO_PAD.encode(signature)
            );
            let mut claims: serde_json::Value =
                serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
            claims["sub"] = serde_json::json!("tampered-subject");
            let bad_payload = format!(
                "{}.{}.{}",
                parts[0],
                URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap()),
                parts[2]
            );
            let mut keys: serde_json::Value = serde_json::from_slice(FIXTURE_JWKS).unwrap();
            let duplicate = keys["keys"][0].clone();
            keys["keys"].as_array_mut().unwrap().push(duplicate);
            let duplicate_keys = serde_json::to_vec(&keys).unwrap();
            for (token, jwks) in [
                (bad_signature.as_str(), FIXTURE_JWKS),
                (bad_payload.as_str(), FIXTURE_JWKS),
                (SIGNED_IDENTITY, duplicate_keys.as_slice()),
            ] {
                assert!(
                    verify_identity(token, jwks, "oaiapp_fixture", "fixture-nonce", 100, None)
                        .is_err()
                );
            }
        }

        struct SignedMockTransport;

        impl super::super::OAuthTransport for SignedMockTransport {
            fn execute(
                &self,
                request: super::super::OAuthRequest,
                cancellation: &super::super::CancellationToken,
            ) -> super::super::Result<super::super::OAuthResponse> {
                cancellation.check()?;
                let body = if request.url().as_str() == TOKEN {
                    assert_eq!(request.method(), reqwest::Method::POST);
                    let form: BTreeMap<_, _> = url::form_urlencoded::parse(request.body())
                        .into_owned()
                        .collect();
                    assert_eq!(form["client_id"], "oaiapp_fixture");
                    assert_eq!(form["code"], "fixture-code");
                    assert_eq!(form["redirect_uri"], "http://127.0.0.1:12345/auth/callback");
                    assert!(!form["code_verifier"].is_empty());
                    assert!(!form.contains_key("client_secret"));
                    serde_json::to_vec(&serde_json::json!({
                        "id_token": SIGNED_IDENTITY,
                        "access_token": "offline-access-fixture",
                        "refresh_token": "offline-refresh-fixture",
                        "token_type": "Bearer",
                        "expires_in": 3600,
                        "scope": SCOPES
                    }))
                    .unwrap()
                } else {
                    assert_eq!(request.url().as_str(), JWKS);
                    assert_eq!(request.method(), reqwest::Method::GET);
                    assert!(request.body().is_empty());
                    assert!(!request.headers().contains_key("authorization"));
                    FIXTURE_JWKS.to_vec()
                };
                Ok(super::super::OAuthResponse { status: 200, body })
            }
        }

        #[test]
        fn mock_registration_exchange_and_signed_identity_verification() {
            let mut attempt = RegistrationAttempt::new(HOST, 12345, None).unwrap();
            // Fixed nonce only for this pre-signed offline fixture.
            attempt.nonce = "fixture-nonce".into();
            let response = callback(&attempt, Some("oaiapp_fixture"));
            let pending = attempt.accept(&response).unwrap();
            let cancellation = super::super::CancellationToken::new();
            let authorization = exchange(pending, &SignedMockTransport, &cancellation).unwrap();
            let identity = authorization
                .verify_with(None, &cancellation, &SignedMockTransport, 100)
                .unwrap();
            assert_eq!(identity.subject(), "fixture-subject");
            assert_eq!(identity.client_id(), "oaiapp_fixture");
        }

        #[cfg(unix)]
        #[test]
        fn protected_record_lifecycle_rejects_overwrite_and_corruption() {
            use protected_storage::{Backend, ProtectedRecord};
            use std::os::unix::fs::PermissionsExt;
            struct Fixture;
            impl Backend for Fixture {
                fn seal(&self, key: &str, _: &[u8]) -> super::super::Result<Vec<u8>> {
                    Ok(key.as_bytes().to_vec())
                }

                fn open(&self, key: &str, record: &[u8]) -> super::super::Result<Vec<u8>> {
                    if key.as_bytes() != record {
                        return Err(invalid("Fixture mismatch"));
                    }
                    Ok(b"synthetic-only".to_vec())
                }

                fn delete(&self, key: &str, record: &[u8]) -> super::super::Result<()> {
                    self.open(key, record).map(|_| ())
                }
            }
            let directory =
                std::env::temp_dir().join(format!("protected-record-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            let identity = VerifiedIdentity {
                subject: "fixture".into(),
                client_id: "oaiapp_fixture".into(),
            };
            let binding = AccountBinding::from_verified(&directory, &identity).unwrap();
            let record =
                ProtectedRecord::create(&Fixture, &binding, &identity, b"synthetic-only").unwrap();
            record.persist(&directory).unwrap();
            assert!(record.persist(&directory).is_err());
            let loaded = ProtectedRecord::load(&directory).unwrap();
            assert_eq!(
                loaded.recover(&Fixture, &binding, &identity).unwrap(),
                b"synthetic-only"
            );
            let mut wrong = identity.clone();
            wrong.subject = "other".into();
            assert!(ProtectedRecord::delete(&directory, &Fixture, &binding, &wrong).is_err());
            let path = directory.join("chatgpt-protected-record.json");
            let original = std::fs::read(&path).unwrap();
            std::fs::write(&path, b"corrupt").unwrap();
            assert!(ProtectedRecord::load(&directory).is_err());
            std::fs::write(&path, original).unwrap();
            ProtectedRecord::delete(&directory, &Fixture, &binding, &identity).unwrap();
            assert!(!path.exists());
            std::fs::remove_dir_all(directory).unwrap();
        }

        #[cfg(windows)]
        #[test]
        fn native_dpapi_synthetic_roundtrip_rejects_wrong_entropy() {
            use protected_storage::{Backend, WindowsDpapi};
            let _guard = DPAPI_TEST_LOCK.lock().unwrap();
            let backend = WindowsDpapi;
            let secret = b"aicoder synthetic fixture only";
            let record = backend.seal("fixture-a", secret).unwrap();
            assert_ne!(record.as_slice(), secret);
            assert_eq!(backend.open("fixture-a", &record).unwrap(), secret);
            assert!(backend.open("fixture-b", &record).is_err());
            let mut corrupt = record;
            corrupt.truncate(1);
            assert!(backend.open("fixture-a", &corrupt).is_err());

            use protected_storage::windows_record;
            let directory =
                std::env::temp_dir().join(format!("aicoder-dpapi-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            let identity = VerifiedIdentity {
                subject: "fixture-subject".into(),
                client_id: "oaiapp_fixture".into(),
            };
            let binding = AccountBinding::from_verified(&directory, &identity).unwrap();
            windows_record::create(&directory, &binding, &identity, b"first").unwrap();
            assert!(windows_record::create(&directory, &binding, &identity, b"other").is_err());
            assert_eq!(
                windows_record::recover(&directory, &binding, &identity).unwrap(),
                (1, b"first".to_vec())
            );
            windows_record::rotate(&directory, &binding, &identity, 1, b"second").unwrap();
            assert!(windows_record::rotate(&directory, &binding, &identity, 1, b"stale").is_err());
            assert_eq!(
                windows_record::recover(&directory, &binding, &identity).unwrap(),
                (2, b"second".to_vec())
            );
            let mut wrong = identity.clone();
            wrong.subject = "other".into();
            assert!(windows_record::delete(&directory, &binding, &wrong, 2).is_err());
            let path = directory.join("chatgpt-protected-state.json");
            let original = std::fs::read(&path).unwrap();
            std::fs::write(&path, b"broken").unwrap();
            assert!(windows_record::recover(&directory, &binding, &identity).is_err());
            std::fs::write(&path, original).unwrap();
            windows_record::delete(&directory, &binding, &identity, 2).unwrap();
            assert!(windows_record::recover(&directory, &binding, &identity).is_err());
            assert!(windows_record::create(&directory, &binding, &identity, b"resurrect").is_err());
            assert!(windows_record::rotate(&directory, &binding, &identity, 2, b"stale").is_err());
            std::fs::remove_dir_all(directory).unwrap();
        }

        #[cfg(target_os = "linux")]
        #[test]
        #[ignore = "requires an isolated unlocked Secret Service test keyring"]
        fn native_secret_service_synthetic_roundtrip() {
            use protected_storage::{Backend, LinuxSecretService};
            let backend = LinuxSecretService;
            let key = format!("aicoder-test-{}", uuid::Uuid::new_v4());
            let secret = b"aicoder synthetic fixture only";
            let record = backend.seal(&key, secret).unwrap();
            let result = backend.open(&key, &record);
            let wrong = backend.open("wrong-fixture", &record);
            let reference = std::str::from_utf8(&record).unwrap();
            let cleanup = std::process::Command::new("/usr/bin/secret-tool")
                .args([
                    "clear",
                    "application",
                    "aicoder",
                    "binding",
                    &key,
                    "record",
                    reference,
                ])
                .status()
                .unwrap();
            assert!(cleanup.success());
            assert_eq!(result.unwrap(), secret);
            assert!(wrong.is_err());
            assert!(backend.open(&key, &record).is_err());
        }

        #[test]
        fn protected_storage_rejects_wrong_identity_and_backend_failure() {
            use protected_storage::{Backend, open, seal};
            struct FixtureBackend;
            impl Backend for FixtureBackend {
                fn seal(&self, key: &str, _: &[u8]) -> super::super::Result<Vec<u8>> {
                    Ok(key.as_bytes().to_vec())
                }

                fn open(&self, key: &str, record: &[u8]) -> super::super::Result<Vec<u8>> {
                    if key.as_bytes() != record {
                        return Err(invalid("Fixture binding mismatch"));
                    }
                    Ok(b"synthetic-secret".to_vec())
                }
            }
            let identity = VerifiedIdentity {
                subject: "fixture-subject".into(),
                client_id: "oaiapp_fixture".into(),
            };
            let binding = AccountBinding {
                version: 1,
                host_id: HOST.into(),
                subject: identity.subject.clone(),
                client_id: identity.client_id.clone(),
            };
            let record = seal(&FixtureBackend, &binding, &identity, b"synthetic-secret").unwrap();
            assert_eq!(
                open(&FixtureBackend, &binding, &identity, &record).unwrap(),
                b"synthetic-secret"
            );
            let mut wrong = identity.clone();
            wrong.subject = "another-subject".into();
            assert!(open(&FixtureBackend, &binding, &wrong, &record).is_err());
            let mut other_host = binding.clone();
            other_host.host_id = "urn:uuid:another-host".into();
            assert!(open(&FixtureBackend, &other_host, &identity, &record).is_err());
            assert!(open(&FixtureBackend, &binding, &identity, b"corrupt").is_err());
            assert!(seal(&FixtureBackend, &binding, &identity, b"").is_err());
            assert!(seal(&FixtureBackend, &binding, &identity, &vec![0; 131073]).is_err());
        }

        #[test]
        fn dormant_binding_matches_only_verified_identity() {
            let directory =
                std::env::temp_dir().join(format!("aicoder-binding-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            let identity = verify_identity(
                SIGNED_IDENTITY,
                FIXTURE_JWKS,
                "oaiapp_fixture",
                "fixture-nonce",
                100,
                None,
            )
            .unwrap();
            let binding = AccountBinding::from_verified(&directory, &identity).unwrap();
            assert!(binding.matches_verified(&identity));
            let other = VerifiedIdentity {
                subject: "another-subject".into(),
                client_id: "oaiapp_fixture".into(),
            };
            assert!(!binding.matches_verified(&other));
            let other = VerifiedIdentity {
                subject: identity.subject.clone(),
                client_id: "oaiapp_other".into(),
            };
            assert!(!binding.matches_verified(&other));
            #[cfg(not(unix))]
            {
                assert!(binding.persist(&directory).is_err());
                assert!(AccountBinding::load(&directory).is_err());
                assert!(!directory.join("chatgpt-account-binding.json").exists());
            }
            std::fs::remove_dir_all(directory).unwrap();
        }

        #[cfg(unix)]
        #[test]
        fn private_binding_roundtrip_rejects_overwrite_and_insecure_storage() {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let directory =
                std::env::temp_dir().join(format!("aicoder-binding-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            let identity = verify_identity(
                SIGNED_IDENTITY,
                FIXTURE_JWKS,
                "oaiapp_fixture",
                "fixture-nonce",
                100,
                None,
            )
            .unwrap();
            let binding = AccountBinding::from_verified(&directory, &identity).unwrap();
            binding.persist(&directory).unwrap();
            let loaded = AccountBinding::load(&directory).unwrap();
            assert!(loaded == binding);
            let path = directory.join("chatgpt-account-binding.json");
            let original = std::fs::read(&path).unwrap();
            assert!(binding.persist(&directory).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), original);
            let json: serde_json::Value = serde_json::from_slice(&original).unwrap();
            assert!(json.get("access_token").is_none());
            assert!(json.get("refresh_token").is_none());
            assert!(json.get("id_token").is_none());
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(AccountBinding::load(&directory).is_err());
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::fs::write(directory.join("chatgpt-host-id"), "corrupt").unwrap();
            assert!(AccountBinding::load(&directory).is_err());
            std::fs::remove_file(&path).unwrap();
            symlink(directory.join("chatgpt-host-id"), &path).unwrap();
            assert!(AccountBinding::load(&directory).is_err());
            std::fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn unsigned_identity_and_missing_signing_key_are_rejected() {
            use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
            let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","kid":"fixture"}"#);
            let token = format!("{header}.e30.AA");
            assert!(
                verify_identity(
                    &token,
                    br#"{"keys":[]}"#,
                    "oaiapp_fixture",
                    "nonce",
                    100,
                    None,
                )
                .is_err()
            );
            let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","kid":"fixture"}"#);
            let token = format!("{header}.e30.AA");
            assert!(
                verify_identity(
                    &token,
                    br#"{"keys":[]}"#,
                    "oaiapp_fixture",
                    "nonce",
                    100,
                    None,
                )
                .is_err()
            );
        }

        #[test]
        fn returning_client_and_scope_checks_fail_closed() {
            let attempt = RegistrationAttempt::new(HOST, 12345, Some("oaiapp_original")).unwrap();
            assert!(
                !attempt
                    .authorization_url()
                    .as_str()
                    .contains("agent_name_hint")
            );
            let response = callback(&attempt, None);
            assert_eq!(
                attempt.accept(&response).unwrap().issued_client_id,
                "oaiapp_original"
            );
            assert!(has_plan_permission(SCOPES));
            assert!(!has_plan_permission(
                "openid offline_access resource.invoke"
            ));
            assert!(!has_plan_permission(
                "openid offline_access resource.invoke chatgpt.tokens.use.direct.fake"
            ));
            assert!(RegistrationAttempt::new("invalid", 12345, None).is_err());
        }
    }
}
