//! The venue sign-in ceremony: authorization code + PKCE, on a loopback
//! listener this process owns.
//!
//! It runs HERE, in the engine, rather than in `taji-link` or the MCP bridge,
//! so that the code the venue redirects with never crosses a terminal or a
//! tool — the browser hands it straight to Taji. A client posts
//! `link/venue/oauth` and blocks for the verdict; the kernel opens the URL and
//! `link.linking.url` carries it. A refresh token given on the verb, where the
//! venue takes one, skips the sign-in: the venue's check refreshes it and
//! lists the accounts, with no page and no listener.
//!
//! **No secret is ever formatted.** Every failure collapses to one of the bare
//! words below before it leaves this module ([`TIMEOUT`](crate::entitlements::oauth::TIMEOUT), [`DENIED`](crate::entitlements::oauth::DENIED),
//! [`EXCHANGE`](crate::entitlements::oauth::EXCHANGE), [`INVALID_KEY`](crate::entitlements::oauth::INVALID_KEY)); no status body, no token, no code. The one
//! value that reaches a client is the authorization URL, which carries a public
//! client id and a hash.
//!
//! **The client id and secret are the user's**: their own API key and
//! secret arrive on the verb, sign in and exchange as
//! `client_id` and `client_secret`, and are sealed in the record so every
//! refresh presents them. No build carries either.
//!
//! A venue may refuse a non-HTTPS callback, so its loopback serves TLS, on the
//! callback the user registered with their app, from one leaf certificate for
//! `127.0.0.1` kept in the state dir. macOS and Windows each ask the user once
//! to trust it, so the browser loads the redirect without a warning (a browser
//! already open may need a restart). On Linux, or refused, the browser warns
//! once and going on past it, or pasting the address, completes the sign-in.
//!
//! A process plugin's `[sign_in]` runs the same ceremony off its manifest
//! ([`begin_declared`](crate::entitlements::oauth::begin_declared)): the user's own client, the declared endpoints and
//! callback, and a record its process refreshes for itself.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::{Digest, Sha256};
use taji_plugin::vendor::{Auth, LinkMethod};
use taji_plugin::{ClientAuth, SignInDecl};
use taji_secrets::oauth::OAuthRecord;
use taji_types::Venue;

use super::CeremonyOutcome;
use super::ceremony::Proving;
use crate::wire::Code;

/// No sign-in was completed inside [`WAIT`].
pub const TIMEOUT: Code = Code::Timeout;
/// The venue redirected with `error=` under our `state`.
pub const DENIED: Code = Code::Denied;
/// The token endpoint refused, answered nothing usable, or could not be reached.
pub const EXCHANGE: Code = Code::Exchange;
/// The fresh access token was refused by the venue's own account read — the one
/// place this ceremony concludes "the credential is no good".
pub const INVALID_KEY: Code = Code::InvalidKey;
/// The venue is linked by a key, not by a sign-in.
pub const METHOD: Code = Code::Method;
/// The loopback port the venue redirects to is already taken.
pub const PORT: Code = Code::Port;
/// The venue refused to register a client for the sign-in.
pub const REGISTER: Code = Code::RegisterRefused;
/// The callback given is off the declared one's scheme and host or names no
/// port, or the venue fixes its own.
pub const CALLBACK: Code = Code::Callback;
/// A re-link with nothing typed, and no sealed sign-in to take the key from.
pub const KEY: Code = Code::Key;
/// No sign-in is waiting for a pasted redirect.
pub const IDLE: Code = Code::Idle;
/// A pasted URL that carries no code, or lands on another path.
pub const REDIRECT: Code = Code::Redirect;

/// The sign-in waiting on its loopback: its `state`, its path and where
/// a pasted redirect's code goes. One at a time, as the link lock allows.
struct Waiting {
    state: String,
    path: String,
    code: std::sync::mpsc::Sender<Result<String, Code>>,
}

static WAITING: std::sync::Mutex<Option<Waiting>> = std::sync::Mutex::new(None);

/// `link/venue/redirect`: the address bar's URL when the loopback page never
/// loaded, checked as the loopback checks it and handed to the sign-in in
/// flight. The URL is never kept or formatted.
pub fn paste(url: &str) -> Result<(), Code> {
    let waiting = WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let waiting = waiting.as_ref().ok_or(IDLE)?;
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let target = rest.find(['/', '?']).map_or("/", |at| &rest[at..]);
    let target = if target.starts_with('?') {
        format!("/{target}")
    } else {
        target.to_string()
    };
    match redirect_of(&target, &waiting.state, &waiting.path) {
        Redirect::Code(code) => {
            let _ = waiting.code.send(Ok(code));
            Ok(())
        }
        Redirect::Denied => Err(DENIED),
        // User-pasted URL on the wire never ends the sign-in in flight; keep
        // `denied` for a wrong-state code or `error=` as `link/venue/redirect` documents.
        Redirect::Stray => match parse_redirect(&target, &waiting.path) {
            Some((Some(_), _, _)) | Some((_, _, true)) => Err(DENIED),
            _ => Err(REDIRECT),
        },
    }
}

/// How long a sign-in may take. The user has to reach a browser, log in, and
/// approve.
const WAIT: Duration = Duration::from_secs(900);
/// How often the listener wakes to check the deadline. The socket is
/// non-blocking so the wait CAN end — a blocking `accept` would hold its thread
/// past every timeout, and the port with it.
const POLL: Duration = Duration::from_millis(200);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// A sign-in in flight: on a sign-in, the loopback socket is already bound and
/// the URL already printable, so the client is answered before anything blocks.
pub struct Ceremony {
    venue: Venue,
    auth: Arc<dyn Auth>,
    given: Given,
}

/// What a sign-in proves: the code its redirect carries, or the refresh token
/// the user already holds.
enum Given {
    Declared(Declared),
    Tokens(Tokens),
}

impl Ceremony {
    /// What the user opens. A public client id and a hash — nothing secret.
    /// `None` when there is nothing to open (a refresh token was given).
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        match &self.given {
            Given::Declared(declared) => Some(declared.url()),
            Given::Tokens(_) => None,
        }
    }
}

/// `venue`'s sign-in as its `auth` declares it, refused off its `LinkFacts`:
/// the loopback listener bound and the URL composed. Synchronous and
/// immediate — the caller is on the main thread and `link.linking.url`
/// carries this URL. A refresh token, where the venue takes one, binds no
/// port. Nothing typed signs in again off the sealed record where the venue
/// bounds a sign-in's life. A callback, where the venue takes the user's,
/// keeps the declared one's scheme and host.
pub fn begin(
    venue: Venue,
    auth: Option<Arc<dyn Auth>>,
    key: Option<String>,
    secret: Option<String>,
    callback: Option<String>,
    refresh_token: Option<String>,
) -> Result<Ceremony, Code> {
    begin_at(
        venue,
        auth,
        (key, secret),
        callback,
        refresh_token,
        &taji_persist::state_dir(),
    )
}

fn begin_at(
    venue: Venue,
    auth: Option<Arc<dyn Auth>>,
    (key, secret): (Option<String>, Option<String>),
    callback: Option<String>,
    refresh_token: Option<String>,
    state_dir: &Path,
) -> Result<Ceremony, Code> {
    let facts = (taji_trading::venues::facts(venue).link)
        .filter(|link| matches!(link.method, LinkMethod::Oauth))
        .ok_or(METHOD)?;
    let auth = auth.ok_or(METHOD)?;
    if let Some(refresh_token) = refresh_token {
        if !facts.refresh_given {
            return Err(METHOD);
        }
        if callback.is_some() {
            return Err(CALLBACK);
        }
        let (Some(key), Some(secret)) = (key, secret) else {
            return Err(KEY);
        };
        let given = Given::Tokens(Tokens {
            client_id: key.trim().to_string(),
            client_secret: secret.trim().to_string(),
            refresh_token,
            access_token: String::new(),
            expires_at_unix: 0,
            issued_at_unix: now_unix(),
            redirect_uri: String::new(),
        });
        return Ok(Ceremony { venue, auth, given });
    }
    let (key, secret, callback) = match (key, secret) {
        (Some(key), Some(secret)) => (key, secret, callback),
        _ if facts.lapses_s.is_some() => relink(super::read_venue_oauth(venue).as_ref(), callback)?,
        _ => return Err(KEY),
    };
    let mut decl = auth.sign_in().ok_or(METHOD)?;
    if let Some(given) = callback {
        if !facts.callback {
            return Err(CALLBACK);
        }
        let declared = decl.callback.as_deref().ok_or(METHOD)?;
        decl.callback = Some(callback_of(declared, Some(&given))?.0);
    }
    let declared = begin_declared_at(&decl, venue.wire(), key, secret, state_dir)?;
    Ok(Ceremony {
        venue,
        auth,
        given: Given::Declared(declared),
    })
}

/// A sign-in again with nothing retyped: the sealed record's client and
/// callback, a callback given winning. No record is [`KEY`].
fn relink(
    record: Option<&OAuthRecord>,
    callback: Option<String>,
) -> Result<(String, String, Option<String>), Code> {
    let record = record.ok_or(KEY)?;
    let callback =
        callback.or_else(|| (!record.redirect_uri.is_empty()).then(|| record.redirect_uri.clone()));
    Ok((
        record.client_id.clone(),
        record.client_secret.clone(),
        callback,
    ))
}

/// The callback a sign-in binds, `declared` where `given` is none: the URI
/// kept verbatim (the venue matches the user's registration byte for byte),
/// its port and the path the redirect lands on. A `given` off `declared`'s
/// scheme and host, or without a port, is [`CALLBACK`].
fn callback_of(declared: &str, given: Option<&str>) -> Result<(String, u16, String), Code> {
    let uri = given
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .unwrap_or(declared);
    let origin = (declared.find("://"))
        .and_then(|at| Some(&declared[..=at + 3 + declared[at + 3..].find(':')?]))
        .ok_or(CALLBACK)?;
    let (port, path) = port_and_path(uri.strip_prefix(origin).ok_or(CALLBACK)?)?;
    Ok((uri.to_string(), port, path))
}

/// A loopback callback's `<port>[/path]`: the port, and the path the
/// redirect lands on (`/` when none).
fn port_and_path(rest: &str) -> Result<(u16, String), Code> {
    let (port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CALLBACK);
    }
    let port: u16 = port.parse().ok().filter(|p| *p > 0).ok_or(CALLBACK)?;
    if path.contains(['?', '#', ' ']) {
        return Err(CALLBACK);
    }
    let path = if path.is_empty() { "/" } else { path };
    Ok((port, path.to_string()))
}

/// A process plugin's `[sign_in]` in flight: its loopback bound and its URL
/// composed, as a [`Ceremony`]'s.
pub struct Declared {
    url: String,
    token: String,
    /// `None`: a public client, presenting its `client_id` in the form and no secret.
    client_auth: Option<ClientAuth>,
    /// The user's own app: `client_id` and `client_secret`.
    client_id: String,
    client_secret: String,
    listeners: Vec<TcpListener>,
    /// An `https` callback's: the state dir's loopback leaf.
    tls: Option<Arc<rustls::ServerConfig>>,
    state: String,
    /// The PKCE verifier, where the manifest asks for PKCE.
    verifier: Option<String>,
    /// RFC 8707's resource indicator, where the sign-in declares one.
    resource: Option<String>,
    /// The callback as declared, presented byte for byte at the exchange.
    redirect_uri: String,
    path: String,
    /// The minted certificate, which a test's client trusts.
    #[cfg(test)]
    cert: Option<rustls::pki_types::CertificateDer<'static>>,
}

/// `decl`'s sign-in with the user's `client_id` and `client_secret`: its
/// callback's port bound (an `https` one on the state dir's loopback leaf,
/// trusted on macOS) and the authorize URL composed. A
/// manifest without `authorize`, `token`, `callback` or `client_auth` is
/// [`METHOD`]; a callback that is not `http://localhost:<port>[/path]` or
/// `https://127.0.0.1:<port>[/path]` is [`CALLBACK`].
pub fn begin_declared(
    decl: &SignInDecl,
    id: &str,
    client_id: String,
    client_secret: String,
) -> Result<Declared, Code> {
    begin_declared_at(
        decl,
        id,
        client_id,
        client_secret,
        &taji_persist::state_dir(),
    )
}

fn begin_declared_at(
    decl: &SignInDecl,
    id: &str,
    client_id: String,
    client_secret: String,
    state_dir: &Path,
) -> Result<Declared, Code> {
    let (Some(authorize), Some(token), Some(callback), Some(client_auth)) = (
        &decl.authorize,
        &decl.token,
        &decl.callback,
        decl.client_auth,
    ) else {
        return Err(METHOD);
    };
    let (client_id, client_secret) = (
        client_id.trim().to_string(),
        client_secret.trim().to_string(),
    );
    if client_id.is_empty() || client_secret.is_empty() {
        return Err(KEY);
    }
    let (tls, localhost, rest) = match (
        callback.strip_prefix("https://127.0.0.1:"),
        callback.strip_prefix("http://localhost:"),
    ) {
        (Some(rest), _) => (true, false, rest),
        (None, Some(rest)) => (false, true, rest),
        (None, None) => return Err(CALLBACK),
    };
    let (port, path) = port_and_path(rest)?;
    let leaf = tls.then(|| loopback_tls(state_dir, id)).transpose()?;
    #[cfg(all(any(target_os = "macos", windows), not(test)))]
    if let Some((_, cert)) = &leaf {
        trust(cert, id);
    }
    let listeners = bind(port, localhost)?;
    let state = B64URL.encode(random_32());
    let verifier = decl.pkce.then(|| B64URL.encode(random_32()));
    let pkce = verifier.as_deref().map(challenge);
    Ok(Declared {
        url: authorize_url(authorize, decl, &client_id, pkce.as_deref(), &state),
        token: token.clone(),
        client_auth: Some(client_auth),
        client_id,
        client_secret,
        listeners,
        #[cfg(test)]
        cert: leaf.as_ref().map(|(_, cert)| cert.clone()),
        tls: leaf.map(|(tls, _)| tls),
        state,
        verifier,
        resource: decl.resource.clone(),
        redirect_uri: callback.clone(),
        path,
    })
}

/// A public client's sign-in before its client is registered: the vault open,
/// the loopback bound, no URL yet (the redirect URI is part of what is
/// registered).
pub struct Unregistered {
    decl: SignInDecl,
    listener: TcpListener,
    redirect_uri: String,
}

/// `decl`'s sign-in as a public client: `vault` where the vault is not open
/// (its refresh token seals there), then `127.0.0.1:0` bound. A manifest
/// without `authorize` or `token`, or with a `callback` or `client_auth`, is
/// [`METHOD`].
pub fn begin_registered(decl: &SignInDecl) -> Result<Unregistered, Code> {
    if super::vault::state() != super::vault::VaultState::Unlocked {
        return Err(Code::Vault);
    }
    begin_registered_at(decl)
}

/// [`begin_registered`] with no vault check: a sign-in whose tokens are held
/// elsewhere (a provider's live suite, in its memory).
pub fn begin_registered_at(decl: &SignInDecl) -> Result<Unregistered, Code> {
    if decl.authorize.is_none()
        || decl.token.is_none()
        || decl.callback.is_some()
        || decl.client_auth.is_some()
    {
        return Err(METHOD);
    }
    let mut listeners = bind(0, false)?;
    let listener = listeners.pop().ok_or(PORT)?;
    let port = listener.local_addr().map_err(|_| PORT)?.port();
    Ok(Unregistered {
        decl: decl.clone(),
        listener,
        redirect_uri: format!("http://127.0.0.1:{port}/"),
    })
}

impl Unregistered {
    /// What the client is registered for.
    #[must_use]
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// The sign-in as `client_id`: its URL composed, its exchange carrying
    /// `client_id` and the PKCE verifier and no secret.
    #[must_use]
    pub fn registered(self, client_id: String) -> Declared {
        let Self {
            mut decl,
            listener,
            redirect_uri,
        } = self;
        decl.callback = Some(redirect_uri.clone());
        let state = B64URL.encode(random_32());
        let verifier = decl.pkce.then(|| B64URL.encode(random_32()));
        let pkce = verifier.as_deref().map(challenge);
        Declared {
            url: authorize_url(
                decl.authorize.as_deref().unwrap_or_default(),
                &decl,
                &client_id,
                pkce.as_deref(),
                &state,
            ),
            token: decl.token.unwrap_or_default(),
            client_auth: None,
            client_id,
            client_secret: String::new(),
            listeners: vec![listener],
            #[cfg(test)]
            cert: None,
            tls: None,
            state,
            verifier,
            resource: decl.resource,
            redirect_uri,
            path: "/".to_string(),
        }
    }
}

impl Declared {
    /// What the user opens: the user's client id and a hash, nothing secret.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// [`Self::tokens`] as the record to seal under a process plugin's id. It
    /// lists no account and keeps no access token: the process refreshes
    /// before its first call.
    pub async fn finish(self) -> Result<OAuthRecord, Code> {
        let tokens = self.tokens().await?;
        Ok(OAuthRecord {
            env: String::new(),
            client_id: tokens.client_id,
            client_secret: tokens.client_secret,
            refresh_token: tokens.refresh_token,
            access_token: String::new(),
            expires_at_unix: 0,
            account: String::new(),
            redirect_uri: tokens.redirect_uri,
            issued_at_unix: tokens.issued_at_unix,
        })
    }

    /// Waits for the redirect and exchanges its code, the client presented by
    /// Basic or in the form as declared.
    pub async fn tokens(self) -> Result<Tokens, Code> {
        let Declared {
            token,
            client_auth,
            client_id,
            client_secret,
            listeners,
            tls,
            state,
            verifier,
            resource,
            redirect_uri,
            path,
            ..
        } = self;
        // A plain thread: a dropped (cancelled) task closes the channel, which
        // ends the wait and frees the port.
        let (sent, code) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let deadline = Instant::now() + WAIT;
            let got = match &tls {
                Some(tls) => {
                    wait_for_tls_redirect(&listeners, tls, &state, &path, deadline, || {
                        sent.is_closed()
                    })
                }
                None => wait_for_redirect(&listeners, &state, &path, deadline, || sent.is_closed()),
            };
            let _ = sent.send(got);
        });
        let code = code.await.map_err(|_| TIMEOUT)??;
        // The order every vendor was measured sending: the client, then PKCE.
        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", code),
            ("redirect_uri", redirect_uri.clone()),
        ];
        let mut post = ceremony_http()?
            .post(&token)
            .header("Accept", "application/json");
        match client_auth {
            Some(ClientAuth::Basic) => post = post.basic_auth(&client_id, Some(&client_secret)),
            Some(ClientAuth::Form) => {
                form.push(("client_id", client_id.clone()));
                form.push(("client_secret", client_secret.clone()));
            }
            None => form.push(("client_id", client_id.clone())),
        }
        form.extend(verifier.map(|v| ("code_verifier", v)));
        form.extend(resource.map(|r| ("resource", r)));
        // Before the post: a venue that bounds a sign-in's life counts it from the request.
        let issued_at_unix = now_unix();
        let answer = post.form(&form).send().await.map_err(|_| EXCHANGE)?;
        // Status only, never the body: a token-endpoint error echoes the code.
        if !answer.status().is_success() {
            return Err(EXCHANGE);
        }
        let tokens: serde_json::Value = answer.json().await.map_err(|_| EXCHANGE)?;
        super::linking::stage("token exchanged");
        Ok(Tokens {
            client_id,
            client_secret,
            refresh_token: string_of(&tokens, "refresh_token").ok_or(EXCHANGE)?,
            access_token: string_of(&tokens, "access_token").ok_or(EXCHANGE)?,
            expires_at_unix: (tokens.get("expires_in"))
                .and_then(serde_json::Value::as_i64)
                .map_or(0, |life| issued_at_unix + life),
            issued_at_unix,
            redirect_uri,
        })
    }
}

/// What a code exchange answered, 0 where it gave no life.
pub struct Tokens {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub access_token: String,
    /// 0 where it holds none or its life is unknown: refresh before the first call.
    pub expires_at_unix: i64,
    pub issued_at_unix: i64,
    pub redirect_uri: String,
}

/// The loopback leaf's files in the state dir.
const LOOPBACK_CERT: &str = "loopback-cert.pem";
const LOOPBACK_KEY: &str = "loopback-key.pem";
/// A held leaf this close to its expiry is minted anew.
const LOOPBACK_RENEW: Duration = Duration::from_secs(30 * 86_400);
const LOOPBACK_VALID: Duration = Duration::from_secs(3_650 * 86_400);

/// A TLS server config on the state dir's leaf for `127.0.0.1`, the same one
/// every sign-in so a trust given once holds. Minted when missing, unparsable,
/// wrong-shaped or within [`LOOPBACK_RENEW`] of expiry.
fn loopback_tls(
    state_dir: &Path,
    id: &str,
) -> Result<
    (
        Arc<rustls::ServerConfig>,
        rustls::pki_types::CertificateDer<'static>,
    ),
    Code,
> {
    let (cert_file, key_file) = (state_dir.join(LOOPBACK_CERT), state_dir.join(LOOPBACK_KEY));
    if let Some(held) = held_leaf(&cert_file, &key_file) {
        return Ok(held);
    }
    let (cert, key) = mint_leaf(LOOPBACK_VALID).map_err(|_| PORT)?;
    // Unwritable, this sign-in still serves the minted leaf; the next mints again.
    if let Err(err) = write_leaf(state_dir, &cert, &key) {
        log::warn!("link {id}: loopback certificate not kept: {err}");
    }
    loopback_config(cert, &key)
}

fn held_leaf(
    cert_file: &Path,
    key_file: &Path,
) -> Option<(
    Arc<rustls::ServerConfig>,
    rustls::pki_types::CertificateDer<'static>,
)> {
    use rustls::pki_types::pem::PemObject as _;
    let cert = rustls::pki_types::CertificateDer::from_pem_file(cert_file).ok()?;
    let (_, parsed) = x509_parser::parse_x509_certificate(&cert).ok()?;
    if !leaf_shaped(&parsed) {
        return None;
    }
    let renew = i64::try_from(LOOPBACK_RENEW.as_secs()).ok()?;
    if parsed.validity().not_after.timestamp() <= now_unix() + renew {
        return None;
    }
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from_pem_file(key_file).ok()?;
    loopback_config(cert, key.secret_pkcs8_der()).ok()
}

/// Whether `cert` has the narrow shape [`mint_leaf`] produces: explicit
/// `CA:FALSE`, a single `IP:127.0.0.1` SAN, and `serverAuth` EKU alone.
fn leaf_shaped(cert: &x509_parser::certificate::X509Certificate<'_>) -> bool {
    let not_ca = matches!(cert.basic_constraints(), Ok(Some(bc)) if !bc.value.ca);
    let one_loopback_san = matches!(
        cert.subject_alternative_name(),
        Ok(Some(san))
            if matches!(
                san.value.general_names.as_slice(),
                [x509_parser::extensions::GeneralName::IPAddress(ip)] if *ip == [127, 0, 0, 1]
            )
    );
    let server_auth_only = matches!(
        cert.extended_key_usage(),
        Ok(Some(eku))
            if eku.value.server_auth
                && !eku.value.any
                && !eku.value.client_auth
                && !eku.value.code_signing
                && !eku.value.email_protection
                && !eku.value.time_stamping
                && !eku.value.ocsp_signing
                && eku.value.other.is_empty()
    );
    not_ca && one_loopback_san && server_auth_only
}

/// A leaf, not a CA: `IP:127.0.0.1` alone, so it vouches for no other name.
fn mint_leaf(
    valid: Duration,
) -> Result<(rustls::pki_types::CertificateDer<'static>, Vec<u8>), rcgen::Error> {
    use chrono::Datelike as _;
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
    let mut params = rcgen::CertificateParams::default();
    params.subject_alt_names = vec![rcgen::SanType::IpAddress(
        std::net::Ipv4Addr::LOCALHOST.into(),
    )];
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Taji sign-in on 127.0.0.1");
    params.is_ca = rcgen::IsCa::ExplicitNoCa;
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    let today = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).date_naive();
    #[allow(clippy::cast_possible_truncation)]
    let start = rcgen::date_time_ymd(today.year(), today.month() as u8, today.day() as u8);
    params.not_before = start;
    params.not_after = start + valid;
    let cert = params.self_signed(&key)?;
    Ok((cert.der().clone(), key.serialize_der()))
}

/// The key first and owner-only, as `wire::mint_tokens` writes, then the cert.
fn write_leaf(
    state_dir: &Path,
    cert: &rustls::pki_types::CertificateDer<'_>,
    key: &[u8],
) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(state_dir.join(LOOPBACK_KEY))?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(pem("PRIVATE KEY", key).as_bytes())?;
    std::fs::write(state_dir.join(LOOPBACK_CERT), pem("CERTIFICATE", cert))
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----");
    for (i, c) in body.chars().enumerate() {
        if i % 64 == 0 {
            out.push('\n');
        }
        out.push(c);
    }
    out + &format!("\n-----END {label}-----\n")
}

fn loopback_config(
    cert: rustls::pki_types::CertificateDer<'static>,
    key: &[u8],
) -> Result<
    (
        Arc<rustls::ServerConfig>,
        rustls::pki_types::CertificateDer<'static>,
    ),
    Code,
> {
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
        key.to_vec(),
    ));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| PORT)?
    .with_no_client_auth()
    .with_single_cert(vec![cert.clone()], key)
    .map_err(|_| PORT)?;
    Ok((Arc::new(config), cert))
}

/// macOS trust-settings constraints for the loopback leaf: SSL policy
/// (`kSecPolicyAppleSSL`) and policy string `127.0.0.1` alone, rather than
/// unconditional trust for every policy and host.
#[cfg(target_os = "macos")]
mod macos_trust {
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    pub(super) struct CfOpaque([u8; 0]);

    pub(super) type CfTypeRef = *const c_void;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_CF_NUMBER_SINT32_TYPE: isize = 3;
    #[cfg(not(test))]
    const K_SEC_TRUST_SETTINGS_DOMAIN_USER: u32 = 0;
    pub(super) const K_SEC_TRUST_SETTINGS_RESULT_TRUST_ROOT: i32 = 1;

    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: CfOpaque;
        static kCFTypeDictionaryValueCallBacks: CfOpaque;
        pub(super) static kSecPolicyAppleSSL: CfTypeRef;
        #[cfg(test)]
        pub(super) static kSecPolicyOid: CfTypeRef;

        fn CFRelease(cf: CfTypeRef);
        fn CFStringCreateWithBytes(
            alloc: CfTypeRef,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: u8,
        ) -> CfTypeRef;
        fn CFNumberCreate(alloc: CfTypeRef, the_type: isize, value_ptr: *const c_void)
        -> CfTypeRef;
        fn CFDictionaryCreate(
            alloc: CfTypeRef,
            keys: *const CfTypeRef,
            values: *const CfTypeRef,
            num_values: isize,
            key_callbacks: *const CfOpaque,
            value_callbacks: *const CfOpaque,
        ) -> CfTypeRef;
        fn SecPolicyCreateWithProperties(
            policy_identifier: CfTypeRef,
            properties: CfTypeRef,
        ) -> CfTypeRef;

        #[cfg(not(test))]
        fn CFDataCreate(alloc: CfTypeRef, bytes: *const u8, length: isize) -> CfTypeRef;
        #[cfg(not(test))]
        fn SecCertificateCreateWithData(alloc: CfTypeRef, data: CfTypeRef) -> CfTypeRef;
        #[cfg(not(test))]
        fn SecTrustSettingsSetTrustSettings(
            cert: CfTypeRef,
            domain: u32,
            trust_settings: CfTypeRef,
        ) -> i32;

        #[cfg(test)]
        pub(super) fn CFDictionaryGetCount(dict: CfTypeRef) -> isize;
        #[cfg(test)]
        pub(super) fn CFDictionaryGetValue(dict: CfTypeRef, key: CfTypeRef) -> CfTypeRef;
        #[cfg(test)]
        pub(super) fn CFEqual(a: CfTypeRef, b: CfTypeRef) -> u8;
        #[cfg(test)]
        pub(super) fn CFNumberGetValue(
            number: CfTypeRef,
            the_type: isize,
            value_ptr: *mut c_void,
        ) -> u8;
        #[cfg(test)]
        pub(super) fn SecPolicyCopyProperties(policy: CfTypeRef) -> CfTypeRef;
    }

    pub(super) struct CfRef(pub(super) CfTypeRef);

    impl CfRef {
        pub(super) fn new(ptr: CfTypeRef) -> Option<Self> {
            (!ptr.is_null()).then_some(Self(ptr))
        }
    }

    impl Drop for CfRef {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an owned CoreFoundation object from a Create/Copy call.
            unsafe { CFRelease(self.0) };
        }
    }

    pub(super) fn cf_string(s: &str) -> Option<CfRef> {
        let len = isize::try_from(s.len()).ok()?;
        // SAFETY: `s` is valid UTF-8 for `len` bytes.
        CfRef::new(unsafe {
            CFStringCreateWithBytes(ptr::null(), s.as_ptr(), len, K_CF_STRING_ENCODING_UTF8, 0)
        })
    }

    fn cf_i32(value: i32) -> Option<CfRef> {
        // SAFETY: `value` lives across the call and matches `kCFNumberSInt32Type`.
        CfRef::new(unsafe {
            CFNumberCreate(
                ptr::null(),
                K_CF_NUMBER_SINT32_TYPE,
                (&raw const value).cast(),
            )
        })
    }

    /// A usage-constraints dictionary limiting trust to `kSecPolicyAppleSSL`
    /// on host `127.0.0.1` (`kSecTrustSettingsResultTrustRoot`).
    pub(super) fn trust_constraints() -> Option<CfRef> {
        let k_policy = cf_string("kSecTrustSettingsPolicy")?;
        let k_host = cf_string("kSecTrustSettingsPolicyString")?;
        let k_result = cf_string("kSecTrustSettingsResult")?;
        // SAFETY: `kSecPolicyAppleSSL` is a constant CFStringRef exported by Security.framework.
        let v_policy =
            CfRef::new(unsafe { SecPolicyCreateWithProperties(kSecPolicyAppleSSL, ptr::null()) })?;
        let v_host = cf_string("127.0.0.1")?;
        let v_result = cf_i32(K_SEC_TRUST_SETTINGS_RESULT_TRUST_ROOT)?;

        let keys = [k_policy.0, k_host.0, k_result.0];
        let values = [v_policy.0, v_host.0, v_result.0];
        // SAFETY: `keys` and `values` hold 3 valid CFTypeRefs; standard callbacks retain them.
        CfRef::new(unsafe {
            CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                3,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
        })
    }

    #[cfg(not(test))]
    pub(super) fn set_loopback_ssl_trust(der: &[u8]) -> Result<(), i32> {
        const ERR_SEC_PARAM: i32 = -50;
        let len = isize::try_from(der.len()).map_err(|_| ERR_SEC_PARAM)?;
        // SAFETY: `der` is valid for `len` bytes.
        let data = CfRef::new(unsafe { CFDataCreate(ptr::null(), der.as_ptr(), len) })
            .ok_or(ERR_SEC_PARAM)?;
        // SAFETY: `data.0` is a valid CFDataRef.
        let cert = CfRef::new(unsafe { SecCertificateCreateWithData(ptr::null(), data.0) })
            .ok_or(ERR_SEC_PARAM)?;
        let constraints = trust_constraints().ok_or(ERR_SEC_PARAM)?;
        // SAFETY: `cert.0` is a SecCertificateRef and `constraints.0` a CFDictionaryRef.
        let status = unsafe {
            SecTrustSettingsSetTrustSettings(
                cert.0,
                K_SEC_TRUST_SETTINGS_DOMAIN_USER,
                constraints.0,
            )
        };
        if status == 0 { Ok(()) } else { Err(status) }
    }
}

/// Asks macOS to trust the leaf for SSL on `127.0.0.1` in the user's domain,
/// unless it already is; the system raises its own password or Touch ID dialog.
/// Never fails the link: refused, the browser warns as it would untrusted.
#[cfg(all(target_os = "macos", not(test)))]
fn trust(cert: &rustls::pki_types::CertificateDer<'_>, id: &str) {
    use security_framework::certificate::SecCertificate;
    use security_framework::trust_settings::{
        Domain, TrustSettings, TrustSettingsForCertificate as Trust,
    };
    let settings = TrustSettings::new(Domain::User);
    let trusted = SecCertificate::from_der(cert).and_then(|sec| {
        match settings.tls_trust_settings_for_certificate(&sec) {
            Ok(Some(Trust::TrustRoot | Trust::TrustAsRoot)) => Ok(()),
            _ => macos_trust::set_loopback_ssl_trust(cert)
                .map_err(security_framework::base::Error::from_code),
        }
    });
    if let Err(err) = trusted {
        log::warn!("link {id}: certificate not trusted: {err}");
    }
}

/// Asks Windows to trust the leaf in the user's Root store, unless it already
/// holds it; Windows raises its own Yes/No dialog, with no admin needed.
/// Never fails the link: refused, the browser warns as it would untrusted.
#[cfg(all(windows, not(test)))]
fn trust(cert: &rustls::pki_types::CertificateDer<'_>, id: &str) {
    if let Err(err) = windows_trust::trust_in_user_root(cert) {
        log::warn!("link {id}: certificate not trusted: {err}");
    }
}

#[cfg(windows)]
mod windows_trust {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_ENHKEY_USAGE_PROP_ID, CERT_FIND_EXISTING, CERT_FRIENDLY_NAME_PROP_ID,
        CERT_STORE_ADD_NEW, CRYPT_INTEGER_BLOB, CertAddCertificateContextToStore,
        CertCreateCertificateContext, CertFindCertificateInStore, CertFreeCertificateContext,
        CertSetCertificateContextProperty, HCERTSTORE, X509_ASN_ENCODING,
    };

    /// DER `SEQUENCE { serverAuth }`: the Root entry vouches for TLS servers
    /// alone, as macOS's constraint limits it to SSL.
    pub(super) const SERVER_AUTH_ONLY: [u8; 12] = [
        0x30, 0x0a, 0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01,
    ];
    pub(super) const FRIENDLY_NAME: &str = "Taji sign-in on 127.0.0.1";

    pub(super) struct Cert(pub(super) *const CERT_CONTEXT);

    impl Drop for Cert {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a context from a crypt32 Create/Find/Enum call, freed once.
            unsafe { CertFreeCertificateContext(self.0) };
        }
    }

    fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }

    /// Adds `der` to `store` with serverAuth-only usage and Taji's name;
    /// `false` when the store already holds it.
    pub(super) fn add_to(store: HCERTSTORE, der: &[u8]) -> io::Result<bool> {
        let encoded = blob(der)?;
        // SAFETY: `der` is valid for `cbData` bytes.
        let cert = unsafe {
            CertCreateCertificateContext(X509_ASN_ENCODING, der.as_ptr(), encoded.cbData)
        };
        if cert.is_null() {
            return Err(io::Error::last_os_error());
        }
        let cert = Cert(cert);
        // SAFETY: `store` is open and `cert.0` a valid context; `CERT_FIND_EXISTING` takes a context.
        let found = unsafe {
            CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING,
                0,
                CERT_FIND_EXISTING,
                cert.0.cast(),
                ptr::null(),
            )
        };
        if !found.is_null() {
            drop(Cert(found));
            return Ok(false);
        }
        let name: Vec<u8> = FRIENDLY_NAME
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        for (prop, value) in [
            (CERT_ENHKEY_USAGE_PROP_ID, blob(&SERVER_AUTH_ONLY)?),
            (CERT_FRIENDLY_NAME_PROP_ID, blob(&name)?),
        ] {
            // SAFETY: `value` points at bytes that outlive the call, which copies them.
            if unsafe {
                CertSetCertificateContextProperty(cert.0, prop, 0, (&raw const value).cast())
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        // SAFETY: `store` is open and `cert.0` a valid context; no stored context is asked back.
        if unsafe {
            CertAddCertificateContextToStore(store, cert.0, CERT_STORE_ADD_NEW, ptr::null_mut())
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(true)
    }

    #[cfg(not(test))]
    pub(super) fn trust_in_user_root(der: &[u8]) -> io::Result<bool> {
        use windows_sys::Win32::Security::Cryptography::{
            CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_CURRENT_USER, CertCloseStore, CertOpenStore,
        };
        let root: Vec<u16> = "ROOT\0".encode_utf16().collect();
        // SAFETY: `root` is a NUL-terminated UTF-16 store name, as `CERT_STORE_PROV_SYSTEM_W` takes.
        let store = unsafe {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                0,
                0,
                CERT_SYSTEM_STORE_CURRENT_USER,
                root.as_ptr().cast(),
            )
        };
        if store.is_null() {
            return Err(io::Error::last_os_error());
        }
        let added = add_to(store, der);
        // SAFETY: `store` was opened above and is closed once.
        unsafe { CertCloseStore(store, 0) };
        added
    }
}

fn bind_addr(addr: std::net::SocketAddr) -> std::io::Result<TcpListener> {
    #[cfg(test)]
    if let Some(held) = tests::held(addr) {
        return Ok(held);
    }
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

fn ipv6_unavailable(err: &std::io::Error) -> bool {
    #[cfg(unix)]
    let refused_by_os = matches!(
        err.raw_os_error(),
        Some(libc::EAFNOSUPPORT | libc::EPROTONOSUPPORT | libc::EADDRNOTAVAIL)
    );
    #[cfg(not(unix))]
    let refused_by_os = false;
    refused_by_os
        || matches!(
            err.kind(),
            std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::Unsupported
        )
}

/// The loopback listener(s), retried for a few polls: a retry's abandoned
/// predecessor releases the port within one [`POLL`] of its task's abort.
/// A `localhost` callback also binds `[::1]` beside `127.0.0.1` so a browser
/// resolving `localhost` to IPv6 reaches Taji rather than another listener.
fn bind(port: u16, localhost: bool) -> Result<Vec<TcpListener>, Code> {
    let v4_addr = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
    for attempt in 0..=5 {
        if let Ok(v4) = bind_addr(v4_addr) {
            let bound_port = v4.local_addr().map_err(|_| PORT)?.port();
            let mut listeners = vec![v4];
            if localhost {
                let v6_addr =
                    std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, bound_port));
                match bind_addr(v6_addr) {
                    Ok(v6) => listeners.push(v6),
                    Err(err) if ipv6_unavailable(&err) => {}
                    Err(_) => {
                        if attempt < 5 {
                            std::thread::sleep(POLL);
                            continue;
                        }
                        return Err(PORT);
                    }
                }
            }
            // Off the listener, so port 0 and a user's registered port are barred too.
            taji_host::proxy::never(bound_port);
            return Ok(listeners);
        }
        if attempt < 5 {
            std::thread::sleep(POLL);
        }
    }
    Err(PORT)
}

/// Wait for the redirect and exchange its code, or take the refresh token
/// given, then the venue's check on the tokens and what the commit seals. The
/// wait is blocking, on a plain thread; the round trips after it are not.
pub async fn finish(ceremony: Ceremony) -> CeremonyOutcome {
    let Ceremony { venue, auth, given } = ceremony;
    let (tokens, given) = match given {
        Given::Declared(declared) => match declared.tokens().await {
            Ok(tokens) => (tokens, false),
            Err(word) => return CeremonyOutcome::Failed(word),
        },
        Given::Tokens(tokens) => (tokens, true),
    };
    let outcome = super::ceremony::link(
        venue,
        super::record_env(venue),
        auth,
        Proving::Tokens(tokens),
    )
    .await;
    // A given refresh token is exchanged inside the venue's check.
    if given && matches!(outcome, CeremonyOutcome::Linked(_)) {
        super::linking::stage("token exchanged");
    }
    outcome
}

fn string_of(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

/// The ceremony's client. It follows no redirect: a 307 or 308 off the token
/// endpoint would re-send the form, the client secret in it.
fn ceremony_http() -> Result<reqwest::Client, Code> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| EXCHANGE)
}

fn now_unix() -> i64 {
    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp()
}

pub(crate) fn random_32() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    bytes
}

/// RFC 7636 §4.2 — `BASE64URL(SHA256(ASCII(verifier)))`, no padding.
pub(crate) fn challenge(verifier: &str) -> String {
    B64URL.encode(Sha256::digest(verifier.as_bytes()))
}

/// `authorize`'s URL for `decl`'s sign-in as `client_id`, the PKCE
/// `challenge` where it asks for one.
fn authorize_url(
    authorize: &str,
    decl: &SignInDecl,
    client_id: &str,
    challenge: Option<&str>,
    state: &str,
) -> String {
    let query = [
        ("response_type", "code"),
        ("client_id", client_id),
        // Auth0's, and only where the provider takes one.
        ("audience", decl.audience.as_deref().unwrap_or_default()),
        ("resource", decl.resource.as_deref().unwrap_or_default()),
        ("redirect_uri", decl.callback.as_deref().unwrap_or_default()),
        ("scope", decl.scopes.as_deref().unwrap_or_default()),
        ("state", state),
        ("code_challenge", challenge.unwrap_or_default()),
        (
            "code_challenge_method",
            if challenge.is_some() { "S256" } else { "" },
        ),
    ];
    query_url(authorize, &query)
}

/// Query-component encoding: everything but the unreserved set is escaped, so
/// a space in `scope` and the `:`/`/` in `audience` cross intact.
const QUERY: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `base` with `query`'s non-empty pairs, each value percent-encoded.
fn query_url(base: &str, query: &[(&str, &str)]) -> String {
    let query = (query.iter())
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key}={}", utf8_percent_encode(value, QUERY)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}?{query}")
}

/// What one request at the loopback listener is. The parse is pure so the
/// refusals are testable without a browser.
#[derive(Debug, PartialEq, Eq)]
enum Redirect {
    /// The authorization code, never logged and never printed.
    Code(String),
    /// `error=` under our `state`: the venue refused the sign-in.
    Denied,
    /// Anything else knocking on the port: a favicon, a probe, a stray path,
    /// or a redirect carrying another `state` or none.
    Stray,
}

/// Block until the venue redirects, or until `deadline` or `stop()`. Strays are
/// answered 404 and the listen continues; the browser that carried the code
/// gets one plain page. Every accepted socket is read without blocking on each
/// [`POLL`]: a browser opens idle preconnects to the port, and waiting on one
/// held the real redirect behind it for its whole read timeout.
pub(crate) fn wait_for_redirect(
    listeners: &[TcpListener],
    expect_state: &str,
    expect_path: &str,
    deadline: Instant,
    stop: impl Fn() -> bool,
) -> Result<String, Code> {
    let mut open: Vec<(std::net::TcpStream, Vec<u8>, Instant)> = Vec::new();
    while Instant::now() < deadline && !stop() {
        for listener in listeners {
            while let Ok((stream, _)) = listener.accept() {
                if stream.set_nonblocking(true).is_ok() {
                    open.push((stream, Vec::new(), Instant::now()));
                }
            }
        }
        let mut answered = None;
        open.retain_mut(|(stream, request, since)| {
            let mut buf = [0u8; 8192];
            match stream.read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => request.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return false,
            }
            if answered.is_some() || !request.contains(&b'\n') {
                return since.elapsed() < HTTP_TIMEOUT && request.len() < buf.len();
            }
            let line = String::from_utf8_lossy(request);
            let target = line
                .lines()
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            let _ = stream.set_nonblocking(false);
            match redirect_of(&target, expect_state, expect_path) {
                Redirect::Code(code) => {
                    reply(stream, "200 OK", "Signed in. You can close this tab.");
                    answered = Some(Ok(code));
                }
                Redirect::Denied => {
                    reply(stream, "400 Bad Request", "Sign-in refused.");
                    answered = Some(Err(DENIED));
                }
                Redirect::Stray => reply(stream, "404 Not Found", "Waiting for the sign-in."),
            }
            false
        });
        if let Some(answered) = answered {
            super::linking::stage("redirect received");
            return answered;
        }
        std::thread::sleep(POLL);
    }
    Err(TIMEOUT)
}

/// [`wait_for_redirect`] over TLS. Each connection is served on its own
/// thread, so a preconnect idling in its handshake holds nothing, and one the
/// browser drops at the certificate warning leaves the listener accepting.
fn wait_for_tls_redirect(
    listeners: &[TcpListener],
    tls: &Arc<rustls::ServerConfig>,
    expect_state: &str,
    expect_path: &str,
    deadline: Instant,
    stop: impl Fn() -> bool,
) -> Result<String, Code> {
    let (tx, rx) = std::sync::mpsc::channel();
    // Cleared however the wait ends, so a late paste answers `idle`.
    struct Clear(String);
    impl Drop for Clear {
        fn drop(&mut self) {
            let mut waiting = WAITING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if waiting.as_ref().is_some_and(|w| w.state == self.0) {
                *waiting = None;
            }
        }
    }
    *WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Waiting {
        state: expect_state.to_string(),
        path: expect_path.to_string(),
        code: tx.clone(),
    });
    let _clear = Clear(expect_state.to_string());
    while Instant::now() < deadline && !stop() {
        for listener in listeners {
            while let Ok((stream, _)) = listener.accept() {
                let (tx, tls) = (tx.clone(), tls.clone());
                let (state, path) = (expect_state.to_string(), expect_path.to_string());
                std::thread::spawn(move || {
                    if let Some(answer) = serve_tls(stream, tls, &state, &path) {
                        let _ = tx.send(answer);
                    }
                });
            }
        }
        if let Ok(answer) = rx.try_recv() {
            super::linking::stage("redirect received");
            return answer;
        }
        std::thread::sleep(POLL);
    }
    Err(TIMEOUT)
}

/// One TLS connection, its request line read and answered: `None` for a
/// handshake that died or a stray.
fn serve_tls(
    stream: std::net::TcpStream,
    tls: Arc<rustls::ServerConfig>,
    expect_state: &str,
    expect_path: &str,
) -> Option<Result<String, Code>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(HTTP_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(HTTP_TIMEOUT)).ok()?;
    let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(tls).ok()?, stream);
    let mut request = Vec::new();
    let mut buf = [0u8; 8192];
    while !request.contains(&b'\n') && request.len() < buf.len() {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        request.extend_from_slice(&buf[..n]);
    }
    let line = String::from_utf8_lossy(&request);
    let target = line
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let (status, page, answer) = match redirect_of(&target, expect_state, expect_path) {
        Redirect::Code(code) => (
            "200 OK",
            "Signed in. You can close this tab.",
            Some(Ok(code)),
        ),
        Redirect::Denied => ("400 Bad Request", "Sign-in refused.", Some(Err(DENIED))),
        Redirect::Stray => ("404 Not Found", "Waiting for the sign-in.", None),
    };
    reply(&mut stream, status, page);
    stream.conn.send_close_notify();
    let _ = stream.flush();
    answer
}

/// The path-matched query parameters of `target`: `code`, `state`, and whether
/// `error=` appeared. `None` when the path does not match `expect_path`.
fn parse_redirect(
    target: &str,
    expect_path: &str,
) -> Option<(Option<String>, Option<String>, bool)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != expect_path {
        return None;
    }
    let decoded = |value: &str| {
        percent_decode_str(value)
            .decode_utf8()
            .ok()
            .map(|value| value.into_owned())
    };
    let (mut code, mut state, mut error) = (None, None, false);
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("code", value)) => code = decoded(value),
            Some(("state", value)) => state = decoded(value),
            Some(("error", _)) => error = true,
            _ => {}
        }
    }
    Some((code, state, error))
}

/// The request target `target` read as a redirect, on either transport:
/// `code` and `state` each percent-decoded alone. A code may arrive
/// percent-encoded and is exchanged decoded, and a literal `+` in it is its
/// own character, never a form-encoded space. Only a request carrying
/// `expect_state` is treated as the venue's; any other is [`Redirect::Stray`].
fn redirect_of(target: &str, expect_state: &str, expect_path: &str) -> Redirect {
    let Some((code, state, error)) = parse_redirect(target, expect_path) else {
        return Redirect::Stray;
    };
    if state.as_deref() != Some(expect_state) {
        return Redirect::Stray;
    }
    if error {
        return Redirect::Denied;
    }
    code.map_or(Redirect::Stray, Redirect::Code)
}

fn reply(stream: &mut impl Write, status: &str, body: &str) {
    let page = format!("<html><body><p>{body}</p></body></html>");
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{page}",
            page.len()
        )
        .as_bytes(),
    );
    let _ = stream.flush();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use taji_types::testing::HANG;

    /// A link whose account listing fails leaves the hub's sign-in on the same
    /// app the one `relink` and the budget rows read, while the link runs and
    /// after it (wiremock, never the vendor).
    #[tokio::test]
    async fn a_failed_schwab_link_leaves_the_seated_sign_in_read() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(taji_schwab::auth::TOKEN_PATH))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"error": "invalid_grant"})),
            )
            .mount(&server)
            .await;
        let heard = Arc::new(tokio::sync::Notify::new());
        let (release, held) = std::sync::mpsc::channel();
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(Held {
                heard: heard.clone(),
                held: std::sync::Mutex::new(held),
            })
            .mount(&server)
            .await;
        let base = server.uri();
        let auth: Arc<dyn Auth> = Arc::new(taji_schwab::link::Auth::at(&base));
        let (key, secret) = ("CID-NEWEST", "CS-TEST");
        let check = |refresh: &str| {
            taji_trading::accounts::oauth_check(
                &taji_brokerage::egress::Egress::new(),
                taji_schwab::venue(),
                key,
                secret,
                refresh,
                None,
                &auth.hosts(taji_trading::Env::Live),
            )
            .0
        };
        let seated = taji_schwab::TokenStore::new(check("RT-SEATED"), &base);
        assert!(matches!(
            seated.token().await,
            Err(taji_schwab::SchwabError::Relink)
        ));
        let grant = Tokens {
            client_id: key.to_string(),
            client_secret: secret.to_string(),
            access_token: "AT-TEST".to_string(),
            refresh_token: "RT-LINKED".to_string(),
            expires_at_unix: taji_types::clock::now().as_second() + 1800,
            issued_at_unix: 0,
            redirect_uri: String::new(),
        };
        let used = |spend: Vec<taji_brokerage::queue::Spend>| {
            spend
                .into_iter()
                .map(|s| (s.name, s.used))
                .collect::<Vec<_>>()
        };
        let read = || {
            let rows = taji_schwab::auth::rate_limits();
            let (_, row) = (rows.into_iter())
                .find(|(label, _)| label == "WEST")
                .expect("the app's row");
            (taji_schwab::auth::relink(), used(row))
        };
        let seated_read = || {
            (
                true,
                used(taji_schwab::auth::limits(seated.login()).spend()),
            )
        };
        let during = async {
            heard.notified().await;
            let during = read();
            release.send(()).expect("the listing waits");
            during
        };
        let link = super::super::ceremony::link(
            taji_schwab::venue(),
            taji_trading::Env::Live,
            auth.clone(),
            Proving::Tokens(grant),
        );
        let (listed, during) = tokio::join!(link, during);
        assert!(
            matches!(listed, CeremonyOutcome::Failed(EXCHANGE)),
            "{listed:?}"
        );
        assert_eq!(during, seated_read(), "while the link runs");
        assert_eq!(read(), seated_read(), "after it failed");
    }

    /// Answers 500 once the test lets it go, so the link is mid-listing until
    /// then; `heard` hears it asked.
    struct Held {
        heard: Arc<tokio::sync::Notify>,
        held: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl wiremock::Respond for Held {
        fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
            self.heard.notify_one();
            let held = self
                .held
                .lock()
                .unwrap()
                .recv_timeout(taji_types::testing::HANG);
            held.expect("the test lets the listing go");
            wiremock::ResponseTemplate::new(500)
        }
    }

    /// The Agentic grant seals into the vault, so a run that does not hold the
    /// password is refused BEFORE the browser trip.
    #[test]
    fn an_agentic_start_refuses_a_vault_this_run_cannot_write() {
        let _guard = super::super::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::vault::lock_session();
        let decl = sign_in(taji_robinhood::venue()).expect("agentic's sign-in");
        assert_eq!(begin_registered(&decl).err(), Some(Code::Vault));
    }

    /// The Agentic grant's exchange bytes, on its own declaration with the
    /// token endpoint at wiremock: the form's key order, the Accept header,
    /// and no `authorization` (a public client presents nothing but its id).
    #[tokio::test(flavor = "multi_thread")]
    async fn the_exchange_form_is_the_grants_order() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"access_token": "fake-access", "refresh_token": "fake-refresh"}),
            ))
            .mount(&server)
            .await;
        let mut decl = sign_in(taji_robinhood::venue()).expect("agentic's sign-in");
        decl.token = Some(format!("{}/token", server.uri()));
        let begun = begin_registered_at(&decl).expect("begun");
        let port: u16 = (begun.redirect_uri().strip_prefix("http://127.0.0.1:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .expect("a loopback redirect on a port");
        let declared = begun.registered("fake-client".into());
        let state = query_of(declared.url(), "state").expect("a state");
        std::thread::spawn(move || {
            http_get(port, &format!("/?code=fake-code&state={state}"));
        });
        let tokens = declared.tokens().await.expect("the exchange");
        assert_eq!(tokens.refresh_token, "fake-refresh");
        let requests = server.received_requests().await.unwrap();
        let [request] = requests.as_slice() else {
            panic!("one exchange, got {}", requests.len());
        };
        let keys: Vec<String> = (String::from_utf8_lossy(&request.body).split('&'))
            .filter_map(|pair| pair.split_once('=').map(|(k, _)| k.to_string()))
            .collect();
        assert_eq!(
            keys,
            [
                "grant_type",
                "code",
                "redirect_uri",
                "client_id",
                "code_verifier",
                "resource"
            ]
        );
        assert_eq!(
            form_of(&request.body)["resource"],
            "https://agent.robinhood.com/mcp/trading"
        );
        assert!(request.headers.get("authorization").is_none());
        assert_eq!(
            request.headers.get("accept").and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    /// RFC 7636 Appendix B's own vector. A wrong challenge fails opaquely at the
    /// token endpoint, hours after the browser trip.
    #[test]
    fn the_pkce_challenge_is_rfc_7636s_own_vector() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        );
    }

    #[test]
    fn a_verifier_is_fresh_and_rfc_shaped() {
        let (first, second) = (B64URL.encode(random_32()), B64URL.encode(random_32()));
        assert_ne!(first, second);
        // 43 characters, the length RFC 7636 §4.1 gives 32 random bytes.
        assert_eq!(first.len(), 43, "{first}");
    }

    #[test]
    fn a_callback_port_is_never_a_plugins_to_reach() {
        let listeners = bind(0, false).expect("a port");
        let port = listeners[0].local_addr().expect("an addr").port();
        let declared = taji_host::proxy::Hosts::parse(&[format!("127.0.0.1:{port}")]);
        assert!(
            declared
                .as_ref()
                .is_err_and(|e| e.ends_with("is a port Taji itself listens on")),
            "{declared:?}"
        );
    }

    /// A browser's idle preconnect to the loopback port must not hold the
    /// listener: the redirect behind it is answered while the preconnect stays
    /// open and silent, so the answer is there by the time the loop's return
    /// closes the preconnect.
    #[test]
    fn an_idle_connection_does_not_delay_the_redirect() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("an addr").port();
        let mut idle = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the preconnect");
        let mut redirect = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the redirect");
        redirect
            .write_all(b"GET /?code=C-1&state=S HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .expect("sent");
        let waiting = std::thread::spawn(move || {
            wait_for_redirect(
                &[listener],
                "S",
                "/",
                Instant::now() + 2 * HTTP_TIMEOUT,
                || false,
            )
        });
        // 60 s is a hang guard on the preconnect's close, past HTTP_TIMEOUT.
        idle.set_read_timeout(Some(Duration::from_secs(60)))
            .expect("a read timeout");
        assert_eq!(idle.read(&mut [0u8; 64]).expect("the preconnect closed"), 0);
        redirect.set_nonblocking(true).expect("nonblocking");
        let answer = redirect.read(&mut [0u8; 256]);
        assert!(
            answer.as_ref().is_ok_and(|n| *n > 0),
            "the preconnect closed before the redirect was answered: {answer:?}"
        );
        assert_eq!(waiting.join().expect("the loop"), Ok("C-1".to_string()));
    }

    #[test]
    fn only_our_own_state_carries_a_code() {
        assert_eq!(
            redirect_of("/?code=C-9f3a&state=S", "S", "/"),
            Redirect::Code("C-9f3a".to_string()),
        );
        // A code under someone else's state, or none at all, is ignored as a stray.
        assert_eq!(
            redirect_of("/?code=C-9f3a&state=OTHER", "S", "/"),
            Redirect::Stray,
        );
        assert_eq!(redirect_of("/?code=C-9f3a", "S", "/"), Redirect::Stray);
    }

    #[test]
    fn an_error_redirect_is_denied_whatever_else_it_carries() {
        assert_eq!(
            redirect_of(
                "/?error=access_denied&error_description=no&state=S",
                "S",
                "/"
            ),
            Redirect::Denied,
        );
        assert_eq!(
            redirect_of("/?error=x&code=C&state=S", "S", "/"),
            Redirect::Denied
        );
    }

    /// A favicon fetch must not end a sign-in that has not happened yet — and
    /// neither must the bare origin a browser opens before the venue answers.
    /// The path is the provider's own: what is the redirect at one is a stray
    /// at another.
    #[test]
    fn a_stray_path_is_no_redirect() {
        for target in ["/favicon.ico", "/", "/callback?code=C&state=S"] {
            assert_eq!(redirect_of(target, "S", "/"), Redirect::Stray, "{target}");
        }
        assert_eq!(
            redirect_of("/callback?code=C&state=S", "S", "/callback"),
            Redirect::Code("C".to_string()),
        );
        assert_eq!(
            redirect_of("/auth/callback?code=C&state=S", "S", "/auth/callback"),
            Redirect::Code("C".to_string()),
        );
    }

    #[test]
    fn the_authorize_url_carries_pkce_and_the_scopes_encoded() {
        let decl = sign_in(taji_tradestation::venue()).expect("tradestation signs in");
        let url = authorize_url(
            decl.authorize.as_deref().expect("its authorize"),
            &decl,
            "CLIENT",
            Some("CHALLENGE"),
            "STATE",
        );
        assert!(
            url.starts_with("https://signin.tradestation.com/authorize?"),
            "{url}"
        );
        for part in [
            "response_type=code",
            "client_id=CLIENT",
            "code_challenge=CHALLENGE",
            "code_challenge_method=S256",
            "state=STATE",
            // The bare origin: the one form the venue's allow-list carries.
            "redirect_uri=http%3A%2F%2Flocalhost%3A31022",
            "scope=openid%20offline_access%20profile%20MarketData%20ReadAccount%20\
Trade%20OptionSpreads%20Matrix",
            "audience=https%3A%2F%2Fapi.tradestation.com",
        ] {
            assert!(url.contains(part), "{part} missing from {url}");
        }
        // The secret is the exchange's alone, and a venue asks for no nonce.
        assert!(!url.contains("client_secret"), "{url}");
        assert!(!url.contains("nonce="), "{url}");
    }

    /// The callback is the user's registration: `https://127.0.0.1:<port>`
    /// with an optional path, kept byte for byte; anything else is refused.
    #[test]
    fn a_schwab_callback_is_https_127_0_0_1_with_a_port() {
        let _vendors = crate::wire::fixture::composed();
        let declared = sign_in(taji_schwab::venue())
            .and_then(|decl| decl.callback)
            .expect("schwab's callback");
        let schwab_callback = |given| callback_of(&declared, given);
        assert_eq!(
            schwab_callback(None),
            Ok(("https://127.0.0.1:8182".to_string(), 8182, "/".to_string()))
        );
        assert_eq!(
            schwab_callback(Some(" https://127.0.0.1:8443/cb/ ")),
            Ok((
                "https://127.0.0.1:8443/cb/".to_string(),
                8443,
                "/cb/".to_string()
            ))
        );
        for refused in [
            "http://127.0.0.1:8182",
            "https://localhost:8182",
            "https://127.0.0.1",
            "https://127.0.0.1/cb",
            "https://127.0.0.1:/cb",
            "https://127.0.0.1:0",
            "https://127.0.0.1:+80",
            "https://127.0.0.1:99999",
            "https://127.0.0.1:8182/cb?x=1",
        ] {
            assert_eq!(schwab_callback(Some(refused)), Err(CALLBACK), "{refused}");
        }
        assert_eq!(
            begin(
                taji_tradestation::venue(),
                auth(taji_tradestation::venue()),
                Some("K".into()),
                Some("S".into()),
                Some("https://127.0.0.1:8182".into()),
                None
            )
            .err(),
            Some(CALLBACK),
            "a venue that fixes its callback takes none"
        );
    }

    #[test]
    fn a_schwab_redirect_decodes_the_code_and_checks_the_state() {
        assert_eq!(
            redirect_of("/cb?code=C0.AB%40&session=x-1&state=S", "S", "/cb"),
            Redirect::Code("C0.AB@".to_string())
        );
        // A literal `+` is the code's own character, not a space.
        assert_eq!(
            redirect_of("/cb?code=C0.A+B%2BC%40&state=S", "S", "/cb"),
            Redirect::Code("C0.A+B+C@".to_string())
        );
        assert_eq!(
            redirect_of("/cb?code=C&state=OTHER", "S", "/cb"),
            Redirect::Stray
        );
        assert_eq!(
            redirect_of("/cb?error=access_denied&state=S", "S", "/cb"),
            Redirect::Denied
        );
        for stray in ["/favicon.ico", "/cb", "/?code=C&state=S"] {
            assert_eq!(redirect_of(stray, "S", "/cb"), Redirect::Stray, "{stray}");
        }
    }

    /// The plain and the TLS loopback read one redirect alike: a `+` stays
    /// one and a trailing escape is decoded.
    #[test]
    fn a_plus_and_a_trailing_escape_read_the_same_on_both_transports() {
        let _wait = tls_wait();
        let target = "/cb?code=C0.A+B%40&state=S";
        let listen = || {
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
            listener.set_nonblocking(true).expect("nonblocking");
            let port = listener.local_addr().expect("an addr").port();
            (listener, port)
        };
        let deadline = || Instant::now() + Duration::from_secs(10);

        let (plain, port) = listen();
        std::thread::spawn(move || http_get(port, target));
        let http = wait_for_redirect(&[plain], "S", "/cb", deadline(), || false);

        let (cert, key) = mint_leaf(LOOPBACK_VALID).expect("a leaf");
        let (tls, cert) = loopback_config(cert, &key).expect("a server config");
        let (secure, port) = listen();
        std::thread::spawn(move || tls_get(port, cert, target));
        let https = wait_for_tls_redirect(&[secure], &tls, "S", "/cb", deadline(), || false);

        let code = Ok("C0.A+B@".to_string());
        assert_eq!((http, https), (code.clone(), code));
    }

    /// What [`held_port`] bound, kept until the process ends.
    static HELD: std::sync::Mutex<Vec<TcpListener>> = std::sync::Mutex::new(Vec::new());

    /// A port held on `127.0.0.1`, and on `::1` where the machine has one, so
    /// no other program takes it before the sign-in called back there binds it.
    pub(crate) fn held_port() -> u16 {
        for _ in 0..32 {
            let v4 = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
            let port = v4.local_addr().expect("an addr").port();
            let v6 = TcpListener::bind(("::1", port)).ok();
            if v6.is_some() || TcpListener::bind(("::1", 0)).is_err() {
                HELD.lock().unwrap().extend([v4].into_iter().chain(v6));
                return port;
            }
        }
        panic!("no port free on loopback");
    }

    /// The listener [`held_port`] holds on `addr`, as [`bind_addr`] hands it over.
    pub(super) fn held(addr: std::net::SocketAddr) -> Option<TcpListener> {
        let held = HELD.lock().unwrap();
        let listener = held.iter().find(|l| l.local_addr().unwrap() == addr)?;
        let listener = listener.try_clone().unwrap();
        // On the clone: Windows keeps the mode per handle.
        listener.set_nonblocking(true).unwrap();
        Some(listener)
    }

    /// The pinned clock the loopback leaf is dated from, as a client's.
    #[derive(Debug)]
    struct Pinned;

    impl rustls::time_provider::TimeProvider for Pinned {
        fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
            let now = taji_types::clock::system_now().duration_since(std::time::UNIX_EPOCH);
            now.ok().map(rustls::pki_types::UnixTime::since_unix_epoch)
        }
    }

    /// A browser that trusts the minted certificate, as the user does once
    /// they pass the warning: one GET over TLS.
    fn tls_get(port: u16, cert: rustls::pki_types::CertificateDer<'static>, target: &str) {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert).expect("the minted certificate");
        let config = rustls::ClientConfig::builder_with_details(
            Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
            Arc::new(Pinned),
        )
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from("127.0.0.1").expect("an IP name");
        let conn = rustls::ClientConnection::new(Arc::new(config), name).expect("a client");
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the loopback");
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        tls.write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
            .expect("sent over TLS");
        let mut page = String::new();
        let _ = tls.read_to_string(&mut page);
    }

    /// The pasted-redirect slot is one per process and Schwab's callback port
    /// one per machine: every test that waits on a Schwab loopback holds this
    /// file lock, which a test in another process (nextest's) waits on too.
    fn tls_wait() -> std::fs::File {
        let lock =
            std::fs::File::create(std::env::temp_dir().join("taji-test-schwab-loopback.lock"))
                .expect("the lock file");
        lock.lock().expect("the loopback lock");
        lock
    }

    /// A pasted URL is checked as the loopback checks it: no sign-in waiting
    /// is `idle`, another `state` or `error=` is `denied`, no code or another
    /// path is `redirect`, and only our own code reaches the sign-in.
    #[test]
    fn a_pasted_redirect_is_checked_as_the_loopback_checks_it() {
        let _wait = tls_wait();
        assert_eq!(paste("https://127.0.0.1:8182/?code=C&state=S"), Err(IDLE));
        let (code, got) = std::sync::mpsc::channel();
        *WAITING.lock().unwrap() = Some(Waiting {
            state: "S".into(),
            path: "/cb".into(),
            code,
        });
        for (url, word) in [
            ("https://127.0.0.1:8182/cb?code=C&state=OTHER", DENIED),
            (
                "https://127.0.0.1:8182/cb?error=access_denied&state=S",
                DENIED,
            ),
            ("https://127.0.0.1:8182/cb?state=S", REDIRECT),
            ("https://127.0.0.1:8182/elsewhere?code=C&state=S", REDIRECT),
            ("not a url", REDIRECT),
        ] {
            assert_eq!(paste(url), Err(word), "{url}");
        }
        assert!(
            got.try_recv().is_err(),
            "a refused paste hands over nothing"
        );
        assert_eq!(
            paste(" https://127.0.0.1:8182/cb?code=C0.A%2BB%40&session=x&state=S "),
            Ok(())
        );
        assert_eq!(got.try_recv(), Ok(Ok("C0.A+B@".to_string())));
        *WAITING.lock().unwrap() = None;
    }

    /// A re-link takes the sealed key, secret and callback; a callback given
    /// wins, and no record is `key`.
    #[test]
    fn a_schwab_relink_reuses_the_sealed_record() {
        assert_eq!(relink(None, None), Err(KEY));
        let record = OAuthRecord {
            env: "live".into(),
            client_id: "k".into(),
            client_secret: "s".into(),
            refresh_token: String::new(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: String::new(),
            redirect_uri: "https://127.0.0.1:9000/cb".into(),
            issued_at_unix: 0,
        };
        assert_eq!(
            relink(Some(&record), None),
            Ok((
                "k".into(),
                "s".into(),
                Some("https://127.0.0.1:9000/cb".into())
            ))
        );
        assert_eq!(
            relink(Some(&record), Some("https://127.0.0.1:1/x".into())),
            Ok(("k".into(), "s".into(), Some("https://127.0.0.1:1/x".into())))
        );
    }

    /// Every sign-in serves the state dir's one leaf; a corrupt or expiring
    /// one is minted anew, and the key is owner-only.
    #[test]
    fn the_loopback_certificate_is_kept_and_a_bad_one_reminted() {
        let dir = tempfile::tempdir().expect("a state dir");
        let (_, first) = loopback_tls(dir.path(), "test").expect("minted");
        let (_, again) = loopback_tls(dir.path(), "test").expect("held");
        assert_eq!(first, again);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join(LOOPBACK_KEY))
                .expect("the key")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        std::fs::write(dir.path().join(LOOPBACK_CERT), "not a pem").expect("corrupted");
        let (_, reminted) = loopback_tls(dir.path(), "test").expect("reminted");
        assert_ne!(reminted, first);
        assert_eq!(loopback_tls(dir.path(), "test").expect("held").1, reminted);

        let (expiring, key) = mint_leaf(Duration::from_secs(86_400)).expect("a short leaf");
        write_leaf(dir.path(), &expiring, &key).expect("written");
        let (_, renewed) = loopback_tls(dir.path(), "test").expect("renewed");
        assert_ne!(renewed, expiring);
        assert_eq!(loopback_tls(dir.path(), "test").expect("held").1, renewed);
    }

    /// A manifest's `[sign_in]` toward `token`, called back at `callback`.
    fn declared(callback: &str, token: &str, client_auth: &str, pkce: bool) -> SignInDecl {
        let manifest = taji_plugin::Manifest::try_parse(&format!(
            r#"
id = "signer"
name = "Signer"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["x"]

[[sources]]
id = "signer"
reads = [{{ class = "index", product = "quotes", span = "live", delay_s = 0 }}]

[sign_in]
kind = "oauth"
hosts = ["{host}"]
authorize = "https://auth.example.com/authorize"
token = "{token}"
callback = "{callback}"
client_auth = "{client_auth}"
pkce = {pkce}
scopes = "read offline"
seal = [{{ url = "{token}", fields = ["/access_token", "/refresh_token"] }}]
"#,
            host = token
                .trim_start_matches("http://")
                .split('/')
                .next()
                .unwrap(),
        ))
        .expect("a manifest");
        manifest.sign_in.expect("its sign-in")
    }

    /// `url`'s query value for `key`, decoded.
    fn query_of(url: &str, key: &str) -> Option<String> {
        let (_, query) = url.split_once('?')?;
        (query.split('&'))
            .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
            .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
    }

    /// A form body, each value decoded.
    fn form_of(body: &[u8]) -> std::collections::BTreeMap<String, String> {
        (String::from_utf8_lossy(body).split('&'))
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| {
                (
                    k.to_string(),
                    percent_decode_str(v).decode_utf8_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// A browser's plain GET at the loopback.
    fn http_get(port: u16, target: &str) {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the loopback");
        tcp.write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .expect("sent");
        let mut page = String::new();
        let _ = tcp.read_to_string(&mut page);
    }

    /// A manifest's sign-in on a plain `http://localhost` callback with PKCE
    /// and the client in the form, and on an `https://127.0.0.1` one on the
    /// loopback leaf with Basic and no PKCE: each exchanges the redirect's
    /// code and answers a record with the vendor's refresh token, no access
    /// token and the callback.
    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::await_holding_lock)]
    async fn a_declared_sign_in_links_on_http_and_on_tls_callbacks() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let _wait = tls_wait();
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "made-up-access-1", "refresh_token": "made-up-refresh-1",
                "expires_in": 1800,
            })))
            .mount(&server)
            .await;
        let token = format!("{}/token", server.uri());
        let dir = tempfile::tempdir().expect("a state dir");

        let port = held_port();
        let callback = format!("http://localhost:{port}/cb");
        let decl = declared(&callback, &token, "form", true);
        let begun = begin_declared_at(
            &decl,
            "test",
            "client-a".into(),
            "secret-a".into(),
            dir.path(),
        )
        .expect("begun");
        let url = begun.url().to_string();
        assert!(url.starts_with("https://auth.example.com/authorize?"));
        assert_eq!(
            query_of(&url, "redirect_uri").as_deref(),
            Some(callback.as_str())
        );
        assert_eq!(query_of(&url, "scope").as_deref(), Some("read offline"));
        let state = query_of(&url, "state").expect("a state");
        let challenge_sent = query_of(&url, "code_challenge").expect("a challenge");
        std::thread::spawn(move || {
            http_get(port, &format!("/cb?code=C-1&state={state}"));
        });
        let record = begun.finish().await.expect("linked on http");
        assert_eq!(
            (record.client_id.as_str(), record.client_secret.as_str()),
            ("client-a", "secret-a")
        );
        assert_eq!(record.refresh_token, "made-up-refresh-1");
        assert_eq!(record.access_token, "");
        assert_eq!(record.redirect_uri, callback);
        let sent = &server.received_requests().await.unwrap()[0];
        let form = form_of(&sent.body);
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code"], "C-1");
        assert_eq!(form["redirect_uri"], callback);
        assert_eq!(challenge(&form["code_verifier"]), challenge_sent);
        assert_eq!(
            (form["client_id"].as_str(), form["client_secret"].as_str()),
            ("client-a", "secret-a")
        );
        assert!(!sent.headers.contains_key("authorization"));

        let port = held_port();
        let callback = format!("https://127.0.0.1:{port}");
        let decl = declared(&callback, &token, "basic", false);
        let begun = begin_declared_at(
            &decl,
            "test",
            "client-b".into(),
            "secret-b".into(),
            dir.path(),
        )
        .expect("begun");
        let url = begun.url().to_string();
        assert_eq!(query_of(&url, "code_challenge"), None);
        let state = query_of(&url, "state").expect("a state");
        let cert = begun.cert.clone().expect("the loopback leaf");
        std::thread::spawn(move || {
            tls_get(port, cert, &format!("/?code=C-2&state={state}"));
        });
        let record = begun.finish().await.expect("linked on tls");
        assert_eq!(record.redirect_uri, callback);
        let sent = &server.received_requests().await.unwrap()[1];
        let form = form_of(&sent.body);
        assert_eq!(form["code"], "C-2");
        assert!(!form.contains_key("code_verifier"));
        assert!(!form.contains_key("client_secret"));
        assert_eq!(
            sent.headers["authorization"],
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode("client-b:secret-b")
            )
        );
    }

    /// A public client (the Agentic grant's shape) signs in with the bytes the
    /// grant sent: the authorize query and the exchange form in the measured
    /// order, the client in the form and no `authorization`, off wiremock.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_public_client_signs_in_as_the_grant_did() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "refresh_token": "made-up-refresh", "access_token": "made-up-access",
                "expires_in": 600,
            })))
            .mount(&server)
            .await;
        let mut decl = declared(
            "http://localhost:1",
            &format!("{}/token", server.uri()),
            "form",
            true,
        );
        decl.callback = None;
        decl.client_auth = None;
        decl.scopes = Some("internal".into());

        let begun = begin_registered_at(&decl).expect("begun");
        let redirect = begun.redirect_uri().to_string();
        let port: u16 = (redirect.strip_prefix("http://127.0.0.1:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .expect("a loopback redirect on a port");
        let declared = begun.registered("client-p".into());
        let url = declared.url().to_string();
        let keys = |query: &str| -> Vec<String> {
            (query.split('&'))
                .filter_map(|pair| pair.split_once('=').map(|(k, _)| k.to_string()))
                .collect()
        };
        assert_eq!(
            keys(url.split_once('?').expect("a query").1),
            [
                "response_type",
                "client_id",
                "redirect_uri",
                "scope",
                "state",
                "code_challenge",
                "code_challenge_method"
            ]
        );
        assert_eq!(
            query_of(&url, "redirect_uri").as_deref(),
            Some(redirect.as_str())
        );
        assert_eq!(query_of(&url, "scope").as_deref(), Some("internal"));
        let state = query_of(&url, "state").expect("a state");
        let challenge_sent = query_of(&url, "code_challenge").expect("a challenge");
        std::thread::spawn(move || {
            http_get(port, &format!("/?code=C-p&state={state}"));
        });
        let tokens = declared.tokens().await.expect("linked");
        assert_eq!(
            (tokens.client_id.as_str(), tokens.client_secret.as_str()),
            ("client-p", "")
        );
        assert_eq!(tokens.refresh_token, "made-up-refresh");
        assert_eq!(tokens.access_token, "made-up-access");
        assert_eq!(tokens.redirect_uri, redirect);
        let sent = &server.received_requests().await.unwrap()[0];
        assert_eq!(
            keys(&String::from_utf8_lossy(&sent.body)),
            [
                "grant_type",
                "code",
                "redirect_uri",
                "client_id",
                "code_verifier"
            ]
        );
        assert_eq!(form_of(&sent.body)["code"], "C-p");
        assert_eq!(
            challenge(&form_of(&sent.body)["code_verifier"]),
            challenge_sent
        );
        assert!(!sent.headers.contains_key("authorization"));
    }

    /// A declared `resource` (RFC 8707, which MCP authorization requires on
    /// the authorize request and every token request) rides both; the
    /// sign-in above, declaring none, sends it on neither.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_declared_resource_rides_the_authorize_trip_and_the_exchange() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "refresh_token": "made-up-refresh", "access_token": "made-up-access",
            })))
            .mount(&server)
            .await;
        let mut decl = declared(
            "http://localhost:1",
            &format!("{}/token", server.uri()),
            "form",
            true,
        );
        decl.callback = None;
        decl.client_auth = None;
        decl.resource = Some("https://mcp.example.com/mcp".into());

        let begun = begin_registered_at(&decl).expect("begun");
        let port: u16 = (begun.redirect_uri().strip_prefix("http://127.0.0.1:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .expect("a loopback redirect on a port");
        let declared = begun.registered("client-r".into());
        let url = declared.url().to_string();
        assert!(
            url.contains("&resource=https%3A%2F%2Fmcp.example.com%2Fmcp&"),
            "{url}"
        );
        let state = query_of(&url, "state").expect("a state");
        std::thread::spawn(move || {
            http_get(port, &format!("/?code=C-r&state={state}"));
        });
        declared.tokens().await.expect("linked");
        let sent = &server.received_requests().await.unwrap()[0];
        assert!(
            String::from_utf8_lossy(&sent.body)
                .ends_with("&resource=https%3A%2F%2Fmcp.example.com%2Fmcp"),
            "{}",
            String::from_utf8_lossy(&sent.body)
        );
    }

    /// The exchange form leaves in the order TradeStation, Schwab and
    /// Robinhood were measured sending: the client in the form, then PKCE.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_exchange_form_keeps_the_measured_order() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "made-up-access-1", "refresh_token": "made-up-refresh-1",
            })))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().expect("a state dir");
        let port = held_port();
        let decl = declared(
            &format!("http://localhost:{port}/cb"),
            &format!("{}/token", server.uri()),
            "form",
            true,
        );
        let begun = begin_declared_at(
            &decl,
            "test",
            "client-a".into(),
            "secret-a".into(),
            dir.path(),
        )
        .expect("begun");
        let state = query_of(begun.url(), "state").expect("a state");
        std::thread::spawn(move || {
            http_get(port, &format!("/cb?code=C-1&state={state}"));
        });
        begun.tokens().await.expect("exchanged");
        let sent = &server.received_requests().await.unwrap()[0];
        let keys: Vec<String> = (String::from_utf8_lossy(&sent.body).split('&'))
            .filter_map(|pair| pair.split_once('=').map(|(k, _)| k.to_string()))
            .collect();
        assert_eq!(
            keys,
            [
                "grant_type",
                "code",
                "redirect_uri",
                "client_id",
                "client_secret",
                "code_verifier"
            ]
        );
    }

    /// Redirects without our `state` (code or `error=`) are ignored as strays,
    /// leaving the listener open; only `error=` carrying our `state` denies the
    /// sign-in, and nothing reaches the token url.
    #[tokio::test]
    async fn a_redirect_without_our_state_is_ignored_and_our_error_is_denied() {
        let server = wiremock::MockServer::start().await;
        let dir = tempfile::tempdir().expect("a state dir");
        let port = held_port();
        let decl = declared(
            &format!("http://localhost:{port}/cb"),
            &format!("{}/token", server.uri()),
            "form",
            true,
        );
        let begun = begin_declared_at(
            &decl,
            "test",
            "client-a".into(),
            "secret-a".into(),
            dir.path(),
        )
        .expect("begun");
        let state = query_of(begun.url(), "state").expect("a state");
        std::thread::spawn(move || {
            http_get(port, "/cb?code=C-1&state=forged");
            http_get(port, "/cb?error=access_denied");
            http_get(port, &format!("/cb?error=access_denied&state={state}"));
        });
        assert_eq!(begun.finish().await.err(), Some(DENIED));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    fn schwab_sign_in(ceremony: &Ceremony) -> (&str, rustls::pki_types::CertificateDer<'static>) {
        let Given::Declared(sign_in) = &ceremony.given else {
            panic!("not a schwab sign-in");
        };
        (
            &sign_in.state,
            sign_in.cert.clone().expect("the loopback leaf"),
        )
    }

    /// `venue`'s registered auth.
    fn auth(venue: Venue) -> Option<Arc<dyn Auth>> {
        crate::wire::fixture::composed()
            .vendors()
            .auth(venue.wire())
    }

    /// `venue`'s declared sign-in.
    fn sign_in(venue: Venue) -> Option<SignInDecl> {
        auth(venue)?.sign_in()
    }

    /// Schwab's sign-in at `base` as `key` and `secret`.
    fn schwab_begin(
        key: &str,
        secret: &str,
        callback: Option<&str>,
        base: &str,
        state_dir: &Path,
    ) -> Result<Ceremony, Code> {
        let _vendors = crate::wire::fixture::composed();
        begin_at(
            taji_schwab::venue(),
            Some(Arc::new(taji_schwab::link::Auth::at(base))),
            (Some(key.to_string()), Some(secret.to_string())),
            callback.map(str::to_string),
            None,
            state_dir,
        )
    }

    /// The link a sign-in's outcome lands and the record it seals.
    fn linked_of(outcome: CeremonyOutcome) -> (super::super::Linked, Arc<OAuthRecord>) {
        let CeremonyOutcome::Linked(linked) = outcome else {
            panic!("not linked: {outcome:?}");
        };
        let Some(super::super::Seal::Oauth(record)) = linked.seal.clone() else {
            panic!("no record sealed");
        };
        (linked, record)
    }

    /// The browser's first try dies at the certificate warning; the listener
    /// keeps accepting, and a rustls client's GET carrying `code` lands.
    #[test]
    fn the_tls_loopback_answers_after_an_aborted_handshake() {
        let _wait = tls_wait();
        let port = held_port();
        let callback = format!("https://127.0.0.1:{port}/cb");
        let dir = tempfile::tempdir().expect("a state dir");
        let ceremony = schwab_begin(
            "test-key",
            "test-secret",
            Some(&callback),
            "https://x",
            dir.path(),
        )
        .expect("begun");
        assert!(
            ceremony
                .url()
                .expect("a url")
                .contains("client_id=test-key"),
            "{:?}",
            ceremony.url()
        );
        let (state, cert) = schwab_sign_in(&ceremony);
        let target = format!("/cb?code=C0.test%40&session=s-1&state={state}");
        std::thread::spawn(move || {
            let mut aborted =
                std::net::TcpStream::connect(("127.0.0.1", port)).expect("the first try");
            aborted
                .write_all(b"\x16\x03\x01 not a hello")
                .expect("junk");
            drop(aborted);
            tls_get(port, cert, &target);
        });
        let Given::Declared(sign_in) = ceremony.given else {
            unreachable!()
        };
        let got = wait_for_tls_redirect(
            &sign_in.listeners,
            sign_in.tls.as_ref().expect("a tls callback"),
            &sign_in.state,
            &sign_in.path,
            Instant::now() + Duration::from_secs(10),
            || false,
        );
        assert_eq!(got, Ok("C0.test@".to_string()));
    }

    /// `link/venue/oauth {venue: schwab, key, secret, callback}` end to end
    /// against wiremock, never Schwab: the code is exchanged with Basic auth,
    /// decoded, on the registered callback, and every `accountNumbers` row is a
    /// live account; the record carries the callback and the exchange's
    /// instant, and no account number.
    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::await_holding_lock)]
    async fn a_schwab_sign_in_lists_live_accounts_off_wiremock() {
        let _wait = tls_wait();
        use wiremock::matchers::{body_string_contains, header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let port = held_port();
        let callback = format!("https://127.0.0.1:{port}");
        Mock::given(method("POST"))
            .and(path("/v1/oauth/token"))
            .and(header(
                "Authorization",
                "Basic dGVzdC1rZXk6dGVzdC1zZWNyZXQ=",
            ))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code=C0.test%40"))
            .and(body_string_contains(format!(
                "redirect_uri=https%3A%2F%2F127.0.0.1%3A{port}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access", "refresh_token": "test-refresh",
                "expires_in": 1800, "token_type": "Bearer", "scope": "api",
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .and(header("Authorization", "Bearer test-access"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
                {"accountNumber": "00005678", "hashValue": "HASH-B"},
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().expect("a state dir");
        let ceremony = schwab_begin(
            " test-key ",
            "test-secret",
            Some(&callback),
            &server.uri(),
            dir.path(),
        )
        .expect("begun");
        let authorize = ceremony.url().expect("a url").to_string();
        let (state, cert) = schwab_sign_in(&ceremony);
        let target = format!("/?code=C0.test%40&session=s-1&state={state}");
        std::thread::spawn(move || {
            tls_get(port, cert, &target);
        });
        let (linked, record) = linked_of(finish(ceremony).await);
        // The bytes the browser and the token endpoint see, in the order the
        // sign-in sends them.
        let query = authorize.split_once('?').expect("a query").1;
        let authorize_keys: Vec<&str> = (query.split('&'))
            .filter_map(|pair| pair.split_once('=').map(|(k, _)| k))
            .collect();
        assert_eq!(
            authorize_keys,
            ["response_type", "client_id", "redirect_uri", "state"]
        );
        let requests = server.received_requests().await.unwrap();
        let exchange = requests
            .iter()
            .find(|r| r.url.path() == "/v1/oauth/token")
            .expect("the exchange");
        let form_keys: Vec<String> = (String::from_utf8_lossy(&exchange.body).split('&'))
            .filter_map(|pair| pair.split_once('=').map(|(k, _)| k.to_string()))
            .collect();
        assert_eq!(form_keys, ["grant_type", "code", "redirect_uri"]);
        assert_eq!(
            exchange.headers.get("authorization").unwrap(),
            "Basic dGVzdC1rZXk6dGVzdC1zZWNyZXQ="
        );
        assert_eq!(exchange.headers.get("accept").unwrap(), "application/json");
        assert_eq!(linked.venue, taji_schwab::venue());
        assert_eq!(
            linked.accounts,
            [
                ("00001234".to_string(), true, String::new()),
                ("00005678".to_string(), true, String::new()),
            ]
        );
        assert_eq!(record.client_id, "test-key");
        assert_eq!(record.redirect_uri, callback);
        assert_eq!(record.account, "");
        assert_eq!(
            linked.refresh_by_utc,
            Some(record.issued_at_unix + 7 * 86_400)
        );
    }

    /// The verb end to end below `kernel.rs`'s commit: the
    /// `link/venue/oauth {venue: schwab, key, secret, callback}` body parsed as
    /// the wire parses it, the sign-in begun on that callback, the code handed
    /// over TLS to a client trusting the minted certificate, the token and
    /// `accountNumbers` off wiremock, then the commit's own steps in its order:
    /// seal, marker, one row per account. Two live rows land, and no account
    /// number is in the sealed record, the marker or any file the state dir
    /// holds.
    #[tokio::test(flavor = "multi_thread")]
    // The session lock serialises the vault's process-global session across
    // tests, so it is held for the whole sign-in, awaits included.
    #[allow(clippy::await_holding_lock)]
    async fn the_schwab_oauth_verb_mints_live_rows_and_keeps_no_account_number() {
        let _vendors = crate::wire::fixture::composed();
        use crate::entitlements::ceremony::{marker_at, persist_link_at, store_venue_oauth};
        use crate::wire::LinkVerb;
        use taji_plugin::vendor::LinkMethod;
        use wiremock::matchers::{body_string_contains, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let _session = super::super::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _wait = tls_wait();
        let dir = tempfile::tempdir().expect("a state dir");
        super::super::vault::seal_at(dir.path(), None, None, None)
            .expect("the vault sealed and open");

        let server = MockServer::start().await;
        let port = held_port();
        Mock::given(method("POST"))
            .and(path("/v1/oauth/token"))
            .and(body_string_contains("code=C0.verb%40"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "verb-access", "refresh_token": "verb-refresh",
                "expires_in": 1800, "token_type": "Bearer", "scope": "api",
            })))
            .expect(1)
            .mount(&server)
            .await;
        // The re-link's code, pasted, exchanged on the sealed key and callback.
        Mock::given(method("POST"))
            .and(path("/v1/oauth/token"))
            .and(body_string_contains("code=C0.paste%40"))
            .and(body_string_contains(format!(
                "redirect_uri=https%3A%2F%2F127.0.0.1%3A{port}%2Fcb"
            )))
            .and(wiremock::matchers::header(
                "Authorization",
                "Basic dmVyYi1rZXk6dmVyYi1zZWNyZXQ=",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "paste-access", "refresh_token": "paste-refresh",
                "expires_in": 1800, "token_type": "Bearer", "scope": "api",
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
                {"accountNumber": "00005678", "hashValue": "HASH-B"},
            ])))
            .expect(2)
            .mount(&server)
            .await;

        let body = serde_json::json!({
            "venue": "schwab", "key": "verb-key", "secret": "verb-secret",
            "callback": format!("https://127.0.0.1:{port}/cb"),
        });
        let Some(Ok(LinkVerb::VenueOauth {
            venue,
            key,
            secret,
            callback,
            ..
        })) = crate::wire::link_verb("venue", "oauth", body.to_string().as_bytes())
        else {
            panic!("the verb body did not parse");
        };
        assert_eq!(venue, taji_schwab::venue());
        // `begin` is this with the real API base; the test hands wiremock's.
        let (key, secret) = (key.expect("a key"), secret.expect("a secret"));
        let ceremony = schwab_begin(
            &key,
            &secret,
            callback.as_deref(),
            &server.uri(),
            dir.path(),
        )
        .expect("begun");
        let (state, cert) = schwab_sign_in(&ceremony);
        let target = format!("/cb?code=C0.verb%40&session=s-1&state={state}");
        std::thread::spawn(move || {
            tls_get(port, cert, &target);
        });
        let (linked, record) = linked_of(finish(ceremony).await);

        // `kernel.rs`'s `Linked` arm, step for step.
        let as_of = crate::entitlements::today();
        store_venue_oauth(linked.venue, &record).expect("sealed");
        persist_link_at(
            dir.path(),
            linked.venue,
            None,
            &as_of,
            linked.refresh_by_utc,
        )
        .expect("the marker written");
        for (number, live, kind) in &linked.accounts {
            taji_trading::accounts::mint(
                dir.path(),
                super::super::vault::session().as_deref(),
                taji_trading::Brokerage::of(linked.venue),
                *live,
                number,
                kind,
                linked.venue.wire(),
            )
            .expect("a row minted");
        }

        let rows = taji_trading::accounts::read_all(dir.path());
        let mut tails: Vec<_> = rows.iter().map(|row| row.tail.as_str()).collect();
        tails.sort_unstable();
        assert_eq!(tails, ["1234", "5678"]);
        for row in &rows {
            assert_eq!(
                row.brokerage,
                taji_trading::Brokerage::of(taji_schwab::venue())
            );
            assert!(row.live, "Schwab has no paper: every row is live");
            assert_eq!(row.record, "schwab");
        }

        let marker = marker_at(dir.path(), taji_schwab::venue()).expect("the marker");
        assert!(matches!(marker.method, LinkMethod::Oauth));
        assert_eq!(marker.as_of.as_deref(), Some(as_of.as_str()));
        assert_eq!(marker.refresh_by_utc, linked.refresh_by_utc);
        let text = std::fs::read_to_string(dir.path().join("sources").join("schwab.json"))
            .expect("the marker reads");
        let keys: serde_json::Value = serde_json::from_str(&text).expect("the marker parses");
        assert!(
            keys.get("account").is_none(),
            "the marker names an account: {text}"
        );

        let vault = super::super::vault::session().expect("the session");
        let id = taji_secrets::ProviderId::new("schwab").expect("an id");
        let sealed = taji_secrets::oauth::read(dir.path(), &id, Some(&vault))
            .expect("the record reads back");
        assert_eq!(sealed.account, "");
        assert_eq!(sealed.client_id, "verb-key");
        assert_eq!(sealed.refresh_token, "verb-refresh");
        let payload = taji_secrets::oauth::to_json(&sealed);

        let mut files = vec![dir.path().to_path_buf()];
        let mut seen = 0;
        while let Some(at) = files.pop() {
            if at.is_dir() {
                files.extend(std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            seen += 1;
            let bytes = String::from_utf8_lossy(&std::fs::read(&at).unwrap()).to_string();
            for number in ["00001234", "00005678"] {
                assert!(!bytes.contains(number), "{} holds {number}", at.display());
            }
        }
        assert!(
            seen >= 4,
            "the vault, the marker and two rows: {seen} files"
        );
        for number in ["00001234", "00005678"] {
            assert!(
                !payload.contains(number),
                "the sealed record holds {number}"
            );
        }

        // The re-link: `{venue: schwab}` alone, the sealed key, secret and
        // callback reused, the code pasted from the address bar because the
        // loopback page never loaded; the same accounts keep their rows.
        let Some(Ok(LinkVerb::VenueOauth {
            key: None,
            secret: None,
            callback: None,
            ..
        })) = crate::wire::link_verb("venue", "oauth", br#"{"venue":"schwab"}"#)
        else {
            panic!("a bare schwab body is the re-link");
        };
        let (key, secret, callback) = relink(Some(&sealed), None).expect("the record");
        let ceremony = schwab_begin(
            &key,
            &secret,
            callback.as_deref(),
            &server.uri(),
            dir.path(),
        )
        .expect("begun again");
        let (state, _) = schwab_sign_in(&ceremony);
        let state = state.to_string();
        let relinked = tokio::spawn(finish(ceremony));
        let pasted =
            format!("https://127.0.0.1:{port}/cb?code=C0.paste%40&session=s&state={state}");
        taji_types::testing::until_async("the sign-in never waited", || {
            paste(&pasted) != Err(IDLE)
        })
        .await;
        let (relinked, relinked_record) = linked_of(relinked.await.expect("joined"));
        assert_eq!(relinked_record.refresh_token, "paste-refresh");
        assert_eq!(relinked_record.redirect_uri, sealed.redirect_uri);
        for (number, live, kind) in &relinked.accounts {
            taji_trading::accounts::mint(
                dir.path(),
                super::super::vault::session().as_deref(),
                taji_trading::Brokerage::of(relinked.venue),
                *live,
                number,
                kind,
                relinked.venue.wire(),
            )
            .expect("a row re-minted");
        }
        let mut again: Vec<_> = taji_trading::accounts::read_all(dir.path())
            .into_iter()
            .map(|row| row.id)
            .collect();
        let mut before: Vec<_> = rows.into_iter().map(|row| row.id).collect();
        again.sort();
        before.sort();
        assert_eq!(again, before, "a re-link keeps every row's id");
        assert_eq!(paste(&pasted), Err(IDLE), "no sign-in waits once it lands");
        super::super::vault::lock_session();
    }

    /// Alpaca takes a key pair; a sign-in on it is the `method` refusal, not a
    /// second ceremony.
    #[test]
    fn a_venue_linked_by_a_key_does_not_sign_in() {
        assert!(
            auth(taji_alpaca::venue())
                .expect("alpaca links")
                .sign_in()
                .is_none()
        );
        assert_eq!(
            begin(
                taji_alpaca::venue(),
                auth(taji_alpaca::venue()),
                Some("K".into()),
                Some("S".into()),
                None,
                None
            )
            .err(),
            Some(METHOD)
        );
    }

    /// A refresh token given links with no page to open and no listener held.
    #[test]
    fn a_refresh_token_skips_the_sign_in() {
        let ceremony = begin(
            taji_tradestation::venue(),
            auth(taji_tradestation::venue()),
            Some("K".into()),
            Some("S".into()),
            None,
            Some("R".into()),
        )
        .expect("begun");
        assert_eq!(ceremony.url(), None);
        let callback = sign_in(taji_tradestation::venue())
            .and_then(|decl| decl.callback)
            .expect("tradestation");
        let port = callback_of(&callback, None).expect("its callback").1;
        assert!(
            TcpListener::bind(("127.0.0.1", port)).is_ok(),
            "the callback port stays free"
        );
        assert_eq!(
            begin(
                taji_schwab::venue(),
                auth(taji_schwab::venue()),
                Some("K".into()),
                Some("S".into()),
                None,
                Some("R".into()),
            )
            .err(),
            Some(METHOD)
        );
    }

    /// Schwab's declared sign-in at `up`, called back on its registered
    /// callback with `CODE-TEST` as the golden's synthetic app: what its
    /// exchange sends, and what it answers.
    #[allow(clippy::await_holding_lock)]
    async fn schwab_exchange(
        up: &taji_brokerage::egress::harness::Upstream,
    ) -> Result<Tokens, Code> {
        let _wait = tls_wait();
        let dir = tempfile::tempdir().expect("a state dir");
        let decl = (Arc::new(taji_schwab::link::Auth::at(&up.http())) as Arc<dyn Auth>)
            .sign_in()
            .expect("a sign-in");
        let port = callback_of(decl.callback.as_deref().expect("a callback"), None)
            .expect("its callback")
            .1;
        let begun = begin_declared_at(
            &decl,
            "test",
            "CID-TEST".into(),
            "CS-TEST".into(),
            dir.path(),
        )
        .expect("begun");
        let state = query_of(begun.url(), "state").expect("a state");
        let cert = begun.cert.clone().expect("the loopback leaf");
        std::thread::spawn(move || {
            tls_get(port, cert, &format!("/?code=CODE-TEST&state={state}"));
        });
        begun.tokens().await
    }

    /// The grant Schwab answers a code with.
    const SCHWAB_GRANT: &str =
        r#"{"access_token": "AT-TEST-ONE", "refresh_token": "RT-TEST", "expires_in": 1800}"#;

    /// Schwab's code exchange leaves byte for byte as the recorded golden, read
    /// in place off the vendor crate: its headers and its form.
    #[tokio::test(flavor = "multi_thread")]
    async fn exchange() {
        use taji_brokerage::egress::harness::{Upstream, golden};
        let up = Upstream::start().await;
        up.answer(200, SCHWAB_GRANT).await;
        schwab_exchange(&up).await.expect("exchanged");
        golden(
            concat!(
                env!("TAJI_CHECKOUT"),
                "/plugins/schwab/tests/egress/exchange.txt"
            ),
            &up.sent().await,
        );
    }

    /// A code exchange answered with a redirect is that answer: the app's key,
    /// secret and code are not sent on.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exchange_redirect_is_not_followed() {
        let _vendors = crate::wire::fixture::composed();
        use taji_brokerage::egress::harness::Upstream;
        let up = Upstream::start().await;
        up.redirect(307, &format!("{}/elsewhere", up.http())).await;
        up.answer(200, SCHWAB_GRANT).await;
        assert_eq!(schwab_exchange(&up).await.err(), Some(EXCHANGE));
        assert_eq!(
            up.sent().await.len(),
            1,
            "one request, never the redirect's"
        );
    }

    /// A refused exchange is the `exchange` word alone: its status and body,
    /// which echoes the code, go nowhere.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_exchange_names_its_status_and_never_the_body() {
        use taji_brokerage::egress::harness::Upstream;
        let up = Upstream::start().await;
        up.answer(400, r#"{"error":"invalid_client","code":"CODE-TEST"}"#)
            .await;
        assert_eq!(schwab_exchange(&up).await.err(), Some(EXCHANGE));
    }

    /// An answer with a refresh token and no access token is refused as the
    /// exchange word, not sealed with an empty access token.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exchange_with_no_access_token_is_refused() {
        use taji_brokerage::egress::harness::Upstream;
        let up = Upstream::start().await;
        up.answer(200, r#"{"refresh_token": "RT-TEST", "expires_in": 1800}"#)
            .await;
        assert_eq!(schwab_exchange(&up).await.err(), Some(EXCHANGE));
    }

    /// A 307 off the token endpoint would re-send the form; the ceremony's
    /// client answers it instead.
    #[tokio::test]
    async fn the_ceremony_client_follows_no_redirect() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("Location", format!("{}/elsewhere", server.uri())),
            )
            .mount(&server)
            .await;
        Mock::given(path("/elsewhere"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let answer = ceremony_http()
            .expect("a client")
            .post(format!("{}/oauth/token", server.uri()))
            .form(&[("grant_type", "refresh_token")])
            .send()
            .await
            .expect("answered");
        assert_eq!(answer.status(), 307);
    }

    #[test]
    fn a_held_leaf_with_wrong_shape_is_reminted() {
        use chrono::Datelike as _;

        let mint_custom = |configure: &dyn Fn(&mut rcgen::CertificateParams)| {
            let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("key");
            let mut params = rcgen::CertificateParams::default();
            params.subject_alt_names = vec![rcgen::SanType::IpAddress(
                std::net::Ipv4Addr::LOCALHOST.into(),
            )];
            params.is_ca = rcgen::IsCa::ExplicitNoCa;
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
            params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
            let today =
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).date_naive();
            #[allow(clippy::cast_possible_truncation)]
            let start = rcgen::date_time_ymd(today.year(), today.month() as u8, today.day() as u8);
            params.not_before = start;
            params.not_after = start + LOOPBACK_VALID;
            configure(&mut params);
            let cert = params.self_signed(&key).expect("signed");
            (cert.der().clone(), key.serialize_der())
        };

        type Mutate = fn(&mut rcgen::CertificateParams);
        let cases: [(&str, Mutate); 6] = [
            ("CA:TRUE", |p| {
                p.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
            }),
            ("missing BasicConstraints", |p| p.is_ca = rcgen::IsCa::NoCa),
            ("wrong SAN", |p| {
                p.subject_alt_names =
                    vec![rcgen::SanType::DnsName("example.com".try_into().unwrap())];
            }),
            ("extra SAN", |p| {
                p.subject_alt_names
                    .push(rcgen::SanType::DnsName("example.com".try_into().unwrap()));
            }),
            ("missing EKU", |p| p.extended_key_usages.clear()),
            ("extra EKU", |p| {
                p.extended_key_usages
                    .push(rcgen::ExtendedKeyUsagePurpose::CodeSigning);
            }),
        ];

        for (label, configure) in cases {
            let dir = tempfile::tempdir().expect("a state dir");
            let (bad_cert, key) = mint_custom(&configure);
            write_leaf(dir.path(), &bad_cert, &key).expect("written");
            assert!(
                held_leaf(
                    &dir.path().join(LOOPBACK_CERT),
                    &dir.path().join(LOOPBACK_KEY)
                )
                .is_none(),
                "held_leaf accepted {label}"
            );
            let (_, reminted) = loopback_tls(dir.path(), "test").expect("reminted");
            assert_ne!(reminted, bad_cert, "loopback_tls kept {label}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_localhost_callback_accepts_on_ipv6_loopback_and_refuses_a_held_v6_port() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        if TcpListener::bind(("::1", 0)).is_err() {
            return;
        }
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "made-up-access", "refresh_token": "made-up-refresh",
                "expires_in": 1800,
            })))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().expect("a state dir");
        let port = held_port();
        let callback = format!("http://localhost:{port}/cb");
        let decl = declared(&callback, &format!("{}/token", server.uri()), "form", true);
        let begun = begin_declared_at(
            &decl,
            "test",
            "client-v6".into(),
            "secret-v6".into(),
            dir.path(),
        )
        .expect("begun");
        let state = query_of(begun.url(), "state").expect("a state");
        let sender = std::thread::spawn(move || {
            let mut tcp =
                std::net::TcpStream::connect(("::1", port)).expect("the ipv6 loopback listener");
            tcp.write_all(
                format!("GET /cb?code=C-v6&state={state} HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .as_bytes(),
            )
            .expect("sent");
            let mut page = String::new();
            let _ = tcp.read_to_string(&mut page);
        });
        let tokens = tokio::time::timeout(HANG, begun.tokens())
            .await
            .expect("did not time out waiting on ::1")
            .expect("exchanged over ::1");
        sender.join().expect("the ipv6 client succeeded");
        assert_eq!(tokens.refresh_token, "made-up-refresh");

        let held_v6 = TcpListener::bind(("::1", 0)).expect("a held ipv6 port");
        let busy_port = held_v6.local_addr().expect("addr").port();
        let busy_decl = declared(
            &format!("http://localhost:{busy_port}/cb"),
            &format!("{}/token", server.uri()),
            "form",
            true,
        );
        assert_eq!(
            begin_declared_at(
                &busy_decl,
                "test",
                "client-v6".into(),
                "secret-v6".into(),
                dir.path(),
            )
            .err(),
            Some(PORT),
            "must refuse when [::1]:port is held by another listener"
        );
        drop(held_v6);
    }

    #[test]
    fn a_forged_error_or_state_is_a_stray_and_keeps_listening() {
        for stray in [
            "/cb?error=access_denied",
            "/cb?error=access_denied&state=OTHER",
            "/cb?code=C&state=OTHER",
            "/cb?code=C",
        ] {
            assert_eq!(redirect_of(stray, "S", "/cb"), Redirect::Stray, "{stray}");
        }
        assert_eq!(
            redirect_of("/cb?error=access_denied&state=S", "S", "/cb"),
            Redirect::Denied
        );

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let sender = std::thread::spawn(move || {
            let mut answers = Vec::new();
            for target in [
                "/cb?error=access_denied",
                "/cb?error=x&state=OTHER",
                "/cb?code=forged&state=OTHER",
                "/cb?code=real&state=S",
            ] {
                let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
                tcp.write_all(
                    format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes(),
                )
                .expect("write");
                let mut resp = String::new();
                let _ = tcp.read_to_string(&mut resp);
                answers.push(resp);
            }
            answers
        });
        let got = wait_for_redirect(
            &[listener],
            "S",
            "/cb",
            Instant::now() + Duration::from_secs(10),
            || false,
        );
        assert_eq!(got, Ok("real".to_string()));
        let answers = sender.join().expect("sender");
        for resp in &answers[..3] {
            assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "{resp}");
        }
        assert!(answers[3].starts_with("HTTP/1.1 200 OK"), "{}", answers[3]);
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_store_takes_the_leaf_once() {
        use windows_sys::Win32::Security::Cryptography::{
            CERT_ENHKEY_USAGE_PROP_ID, CERT_FRIENDLY_NAME_PROP_ID, CERT_STORE_PROV_MEMORY,
            CertCloseStore, CertEnumCertificatesInStore, CertGetCertificateContextProperty,
            CertOpenStore,
        };
        let (cert, _) = mint_leaf(LOOPBACK_VALID).expect("a leaf");
        // SAFETY: a memory store takes no parameter; it raises no dialog.
        let store = unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, std::ptr::null()) };
        assert!(!store.is_null());
        assert!(windows_trust::add_to(store, &cert).expect("added"));
        assert!(!windows_trust::add_to(store, &cert).expect("held"));
        // SAFETY: `store` is open; the context is freed by `Cert`.
        let held =
            windows_trust::Cert(unsafe { CertEnumCertificatesInStore(store, std::ptr::null()) });
        assert!(!held.0.is_null());
        let prop = |id: u32| {
            let mut len = 0u32;
            // SAFETY: a null buffer asks the length; the second call fills `len` bytes.
            unsafe {
                assert_ne!(
                    CertGetCertificateContextProperty(
                        held.0,
                        id,
                        std::ptr::null_mut(),
                        &raw mut len
                    ),
                    0
                );
                let mut out = vec![0u8; len as usize];
                assert_ne!(
                    CertGetCertificateContextProperty(
                        held.0,
                        id,
                        out.as_mut_ptr().cast(),
                        &raw mut len
                    ),
                    0
                );
                out.truncate(len as usize);
                out
            }
        };
        assert_eq!(
            prop(CERT_ENHKEY_USAGE_PROP_ID),
            windows_trust::SERVER_AUTH_ONLY
        );
        let name: Vec<u8> = windows_trust::FRIENDLY_NAME
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(prop(CERT_FRIENDLY_NAME_PROP_ID), name);
        drop(held);
        // SAFETY: `store` was opened above and is closed once.
        unsafe { CertCloseStore(store, 0) };
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_trust_settings_constrain_to_ssl_loopback() {
        let dict = macos_trust::trust_constraints().expect("constraints dict");
        // SAFETY: `dict.0` is a valid CFDictionaryRef returned by `trust_constraints`, and
        // every queried key/value is checked non-null before use.
        unsafe {
            assert_eq!(macos_trust::CFDictionaryGetCount(dict.0), 3);

            let k_host = macos_trust::cf_string("kSecTrustSettingsPolicyString").unwrap();
            let expect_host = macos_trust::cf_string("127.0.0.1").unwrap();
            let v_host = macos_trust::CFDictionaryGetValue(dict.0, k_host.0);
            assert!(!v_host.is_null());
            assert_ne!(macos_trust::CFEqual(v_host, expect_host.0), 0);

            let k_result = macos_trust::cf_string("kSecTrustSettingsResult").unwrap();
            let v_result = macos_trust::CFDictionaryGetValue(dict.0, k_result.0);
            assert!(!v_result.is_null());
            let mut result_val: i32 = 0;
            assert_ne!(
                macos_trust::CFNumberGetValue(v_result, 3, (&raw mut result_val).cast()),
                0
            );
            assert_eq!(
                result_val,
                macos_trust::K_SEC_TRUST_SETTINGS_RESULT_TRUST_ROOT
            );

            let k_policy = macos_trust::cf_string("kSecTrustSettingsPolicy").unwrap();
            let v_policy = macos_trust::CFDictionaryGetValue(dict.0, k_policy.0);
            assert!(!v_policy.is_null());
            let props = macos_trust::CfRef::new(macos_trust::SecPolicyCopyProperties(v_policy))
                .expect("policy properties");
            let oid = macos_trust::CFDictionaryGetValue(props.0, macos_trust::kSecPolicyOid);
            assert!(!oid.is_null());
            assert_ne!(
                macos_trust::CFEqual(oid, macos_trust::kSecPolicyAppleSSL),
                0
            );
        }
    }
}
