//! The one injection engine. A plugin holds its `Login` and `Secret` markers,
//! never the table, and no value but a field its grant declared a reveal
//! ([`Login::reveal`]); every request, websocket handshake and auth
//! frame it sends goes through its `Login`, whose table holds the values and
//! substitutes each of that login's markers only toward a host it was
//! granted, over `https` or `wss` unless the host is a loopback literal.
//! `swap` is the only code that reads a value toward the wire; a marker
//! anywhere it does not substitute, or another login's, is refused before
//! any byte leaves. What comes back passes `redact` (`redact_part`
//! for a body arriving in parts), each value as its marker. A login's values
//! live while a record names it or any clone of it is held, so `forget`
//! stops new lookups and never cuts a
//! send by a client that already holds its login, and a login whose seal
//! the vault has not taken outlives both until `Keep` takes it under a record
//! `forget` took from it, which answers true for one the vault no longer
//! holds. `seal` moves fields a vendor
//! answers with into the table, so the plugin gets markers for them too, and
//! persists the admitted ones through the host's `Keep` when one changed, in
//! seal order, retried at `flush` and `admit` until a record names the login
//! and the vault takes it, and at the last holder's drop. A value a seal replaced in an admitted field still
//! names its login and never overwrites what replaced it, since a grant
//! carrying it was read before the vault took the rotation; any other grant
//! value wins.
//! `Egress`, the table itself, is the host's alone.

mod deflate;
#[cfg(feature = "egress-harness")]
pub mod harness;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::SinkExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use zeroize::Zeroizing;

pub use deflate::Deflated;

const MARK: &str = "taji-ref-";
const MARKER_LEN: usize = MARK.len() + 32;

/// `"<plugin id>.<16 hex>"`, random at first admit and kept for the process,
/// so equal identity shares slots and budgets and the id derives from no secret.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct LoginId(String);

impl fmt::Display for LoginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A linked credential as its plugin sees it: an id, a label and markers.
#[derive(Clone)]
pub struct Login {
    id: LoginId,
    label: String,
    held: Arc<Held>,
}

/// The token every clone of one login shares; its entry keeps the weak
/// side, and the last clone's drop writes a seal only a forgotten record
/// can still take, then prunes the table.
struct Held {
    egress: Egress,
    id: LoginId,
}

impl Drop for Held {
    fn drop(&mut self) {
        // Only a login with a seal owed and somewhere to write it takes the
        // write turn, so a clean drop never waits on another login's write.
        let owed = {
            let mut table = self.egress.lock();
            let named = table.records.values().any(|r| *r == self.id);
            let owed = (table.logins.get(&self.id))
                .is_some_and(|e| e.changed != e.kept && (named || !e.forgotten.is_empty()));
            if !owed {
                table.prune();
            }
            owed
        };
        if owed {
            self.egress.write(&self.id);
            self.egress.lock().prune();
        }
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish()
    }
}

impl Login {
    pub fn id(&self) -> &LoginId {
        &self.id
    }

    /// The last four of the first identity field, as `/read/link/rate_limits` shows it.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The marker for `field`, minted on first ask and kept.
    pub fn secret(&self, field: &str) -> Secret {
        let mut table = self.egress().lock();
        Secret(
            table
                .logins
                .get_mut(&self.id)
                .expect("a held login is in its table")
                .markers
                .entry(field.to_owned())
                .or_insert_with(mint)
                .clone(),
        )
    }

    /// Executes `rb` once on the plugin's own client with its markers
    /// substituted: header values (inside the base64 of `Basic`), the query
    /// (form-encoded in place) and a buffered text body (JSON-escaped or
    /// form-encoded by its content type, else raw). A marker in the path or a
    /// non-text body is refused; a streaming body is not scanned.
    pub async fn send(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response, SendError> {
        let (client, request) = rb.build_split();
        let mut request = request.map_err(|e| SendError::Wire(e.without_url()))?;
        let url = request.url();
        let to = Dest::new(url.scheme(), url.host_str().unwrap_or_default());
        self.unswapped(url.path().as_bytes(), "path")?;
        if let Some(query) = url.query()
            && find(query.as_bytes()).is_some()
        {
            let query = self.swap(query, &to, Escape::Form)?;
            request.url_mut().set_query(Some(&query));
        }
        if let Some(bytes) = request.body().and_then(reqwest::Body::as_bytes)
            && let Some(marker) = find(bytes)
        {
            let Ok(text) = std::str::from_utf8(bytes) else {
                return Err(SendError::Refused(format!(
                    "{}: a secret in a body that is not text",
                    self.owner(marker)
                )));
            };
            let body = self.swap(text, &to, body_escape(request.headers()))?;
            if let Some(length) = request.headers_mut().get_mut(CONTENT_LENGTH) {
                *length = HeaderValue::from(body.len());
            }
            *request.body_mut() = Some(body.into());
        }
        self.swap_headers(request.headers_mut(), &to)?;
        client
            .execute(request)
            .await
            .map_err(|e| SendError::Wire(e.without_url()))
    }

    /// The websocket handshake, header markers substituted (the subprotocol
    /// among them) and the query's form-encoded; `tls` is the plugin's
    /// connector, `None` what `connect_async` uses. A marker in the path is refused.
    pub async fn dial(
        &self,
        req: impl IntoClientRequest + Unpin,
        tls: Option<Connector>,
    ) -> Result<Socket, SendError> {
        self.dial_with(req, tls, None).await
    }

    /// [`Login::dial`], the socket read under `config`: its frame and message
    /// caps refuse a frame from its header, before its payload is read.
    pub async fn dial_with(
        &self,
        req: impl IntoClientRequest + Unpin,
        tls: Option<Connector>,
        config: Option<WebSocketConfig>,
    ) -> Result<Socket, SendError> {
        let (req, to) = self.handshake(req)?;
        let (ws, _) = tokio_tungstenite::connect_async_tls_with_config(req, config, false, tls)
            .await
            .map_err(SendError::Socket)?;
        Ok(Socket {
            ws,
            to,
            login: self.clone(),
        })
    }

    /// [`Login::dial_with`] on `stream`, a connection the caller made to the
    /// request's host: nothing is resolved here.
    pub async fn dial_on(
        &self,
        req: impl IntoClientRequest + Unpin,
        stream: TcpStream,
        tls: Option<Connector>,
        config: Option<WebSocketConfig>,
    ) -> Result<Socket, SendError> {
        let (req, to) = self.handshake(req)?;
        let (ws, _) = tokio_tungstenite::client_async_tls_with_config(req, stream, config, tls)
            .await
            .map_err(SendError::Socket)?;
        Ok(Socket {
            ws,
            to,
            login: self.clone(),
        })
    }

    /// The request every dial sends, and where: a marker in the path
    /// refused, the query's and the header values' swapped.
    fn handshake(
        &self,
        req: impl IntoClientRequest + Unpin,
    ) -> Result<(tungstenite::handshake::client::Request, Dest), SendError> {
        let mut req = req.into_client_request().map_err(SendError::Socket)?;
        let uri = req.uri();
        let to = Dest::new(
            uri.scheme_str().unwrap_or_default(),
            uri.host().unwrap_or_default(),
        );
        self.unswapped(uri.path().as_bytes(), "path")?;
        if let Some(query) = uri.query()
            && find(query.as_bytes()).is_some()
        {
            let query = self.swap(query, &to, Escape::Form)?;
            let mut parts = uri.clone().into_parts();
            let swapped = format!("{}?{query}", uri.path());
            // Form encoding writes only bytes a query takes.
            parts.path_and_query = Some(swapped.parse().expect("a form-encoded query"));
            *req.uri_mut() = tungstenite::http::Uri::from_parts(parts).expect("the parts of a uri");
        }
        self.swap_headers(req.headers_mut(), &to)?;
        Ok((req, to))
    }

    /// Reads `resp`'s JSON and moves the fields at `pointers` into this login
    /// (named by each pointer's last token), remembering each admitted value
    /// replaced; when one the login was admitted with changed, writes those
    /// through `Keep`. Answers the JSON without them and which moved in. A body that
    /// is not JSON is returned as `Null` with serde's error, which names a line
    /// and column, never the text, since what it holds cannot be told.
    pub async fn seal(
        &self,
        resp: reqwest::Response,
        pointers: &[&str],
    ) -> Result<Sealed, SendError> {
        // A pointer that names no field would leave the field in the answer.
        if let Some(pointer) = pointers.iter().find(|p| !p.starts_with('/')) {
            return Err(SendError::Refused(format!(
                "{}: {pointer:?} is not a JSON pointer to a field",
                self.id()
            )));
        }
        let status = resp.status();
        let body = resp
            .bytes()
            .await
            .map_err(|e| SendError::Wire(e.without_url()))?;
        let mut json = match serde_json::from_slice::<Value>(&body) {
            Ok(json) => json,
            Err(unreadable) => {
                return Ok(Sealed {
                    status,
                    body: Value::Null,
                    fields: Vec::new(),
                    unreadable: Some(unreadable),
                });
            }
        };
        let sealed: Vec<(String, Zeroizing<String>)> = pointers
            .iter()
            .filter_map(|pointer| take(&mut json, pointer))
            .collect();
        let (fields, kept, was_clean, plugin) = {
            let mut table = self.egress().lock();
            let entry = table
                .logins
                .get_mut(self.id())
                .expect("a held login is in its table");
            let fields: Vec<(String, bool)> = sealed
                .into_iter()
                .map(|(name, value)| {
                    let old = entry.fields.insert(name.clone(), value);
                    let changed = old.as_ref() != entry.fields.get(&name);
                    // Only a grant reads a replaced value back, and a grant
                    // carries admitted fields alone.
                    if let Some(old) = old.filter(|_| changed && entry.admitted.contains(&name)) {
                        entry.replaced.entry(name.clone()).or_default().push(old);
                    }
                    (name, changed)
                })
                .collect();
            let kept = fields
                .iter()
                .any(|(name, changed)| *changed && entry.admitted.contains(name));
            let was_clean = entry.kept == entry.changed;
            if kept {
                entry.changed += 1;
            }
            (fields, kept, was_clean, entry.plugin.clone())
        };
        if kept && !self.egress().write(self.id()) && was_clean {
            log::warn!(
                "{plugin}: a sealed credential for login {} waits for an unlocked vault and a record",
                self.label
            );
        }
        Ok(Sealed {
            status,
            body: json,
            fields,
            unreadable: None,
        })
    }

    /// `bytes` with every value this login holds replaced by its field's marker.
    /// A value a seal replaced counts as its field's, and a value counts in
    /// the forms `swap` writes it: raw, JSON-escaped and form-encoded.
    pub fn redact(&self, bytes: &[u8]) -> Vec<u8> {
        replace(&self.forms(), bytes, false).0
    }

    /// [`Login::redact`] for a body arriving in parts: `part` joins `carry`;
    /// answered redacted is all of it but the tail that may yet be the start
    /// of a held value, which stays in `carry`. At the body's end send `redact(carry)`.
    pub fn redact_part(&self, carry: &mut Vec<u8>, part: &[u8]) -> Vec<u8> {
        carry.extend_from_slice(part);
        let (out, held) = replace(&self.forms(), carry, true);
        carry.drain(..held);
        out
    }

    /// Each form of each value `redact` replaces, with its marker, longest
    /// first so a value inside a longer one never splits it.
    fn forms(&self) -> Vec<(Zeroizing<Vec<u8>>, String)> {
        let mut table = self.egress().lock();
        let entry = table
            .logins
            .get_mut(&self.id)
            .expect("a held login is in its table");
        let mut values: Vec<(Zeroizing<Vec<u8>>, String)> = Vec::new();
        let held = (entry.fields.iter()).chain(
            (entry.replaced.iter()).flat_map(|(field, olds)| olds.iter().map(move |v| (field, v))),
        );
        let held: Vec<(String, Zeroizing<String>)> = held
            .filter(|(_, value)| !value.is_empty())
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect();
        for (field, value) in held {
            let marker = (entry.markers.entry(field)).or_insert_with(mint).clone();
            let json =
                Zeroizing::new(serde_json::to_string(value.as_str()).expect("a str is JSON"));
            let form: Zeroizing<String> =
                Zeroizing::new(form_urlencoded::byte_serialize(value.as_bytes()).collect());
            for form in [value.as_str(), &json[1..json.len() - 1], form.as_str()] {
                if !values.iter().any(|(v, _)| v.as_slice() == form.as_bytes()) {
                    values.push((Zeroizing::new(form.as_bytes().to_vec()), marker.clone()));
                }
            }
        }
        drop(table);
        values.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
        values
    }

    /// `field`'s value, for a flow no marker can express; refused unless the
    /// login's grant declared it a reveal.
    pub fn reveal(&self, field: &str) -> Result<Zeroizing<String>, SendError> {
        let table = self.egress().lock();
        let entry = table
            .logins
            .get(&self.id)
            .expect("a held login is in its table");
        if !entry.reveal.iter().any(|f| f == field) {
            return Err(SendError::Refused(format!(
                "{}: {field} is not a declared reveal",
                entry.plugin
            )));
        }
        entry.fields.get(field).cloned().ok_or_else(|| {
            SendError::Refused(format!("{}: a secret with no value yet", entry.plugin))
        })
    }

    /// The only code that reads a value toward the wire: each marker in
    /// `text` replaced by its value if this login holds it, `to` is a host
    /// it was granted, and the value would not cross the network in cleartext.
    fn swap(&self, text: &str, to: &Dest, how: Escape) -> Result<String, SendError> {
        let host = to.host.as_str();
        let table = self.egress().lock();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(MARK) {
            let Some(marker) = rest
                .get(at..at + MARKER_LEN)
                .filter(|m| is_marker(m.as_bytes()))
            else {
                out.push_str(&rest[..at + MARK.len()]);
                rest = &rest[at + MARK.len()..];
                continue;
            };
            let Some((_, entry, field)) = table.holder(marker).filter(|(id, ..)| **id == self.id)
            else {
                return Err(SendError::Refused(format!(
                    "a secret this login does not hold, for {host}"
                )));
            };
            let bare_host = bare(host);
            if !entry
                .hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(bare_host))
            {
                return Err(SendError::Refused(format!(
                    "{}: a secret for {host}, a host it is not granted",
                    entry.plugin
                )));
            }
            if to.cleartext {
                return Err(SendError::Refused(format!(
                    "{}: a secret for {host} in cleartext, not https or wss",
                    entry.plugin
                )));
            }
            let Some(value) = entry.fields.get(field) else {
                return Err(SendError::Refused(format!(
                    "{}: a secret with no value yet, for {host}",
                    entry.plugin
                )));
            };
            out.push_str(&rest[..at]);
            match how {
                Escape::Raw => out.push_str(value),
                Escape::Json => {
                    let quoted = Zeroizing::new(
                        serde_json::to_string(value.as_str()).expect("a str is JSON"),
                    );
                    out.push_str(&quoted[1..quoted.len() - 1]);
                }
                Escape::Form => out.extend(form_urlencoded::byte_serialize(value.as_bytes())),
            }
            rest = &rest[at + MARKER_LEN..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn swap_headers(&self, headers: &mut HeaderMap, to: &Dest) -> Result<(), SendError> {
        for name in headers.keys() {
            self.unswapped(name.as_str().as_bytes(), "header name")?;
        }
        for value in headers.values_mut() {
            if let Some(basic) = self.swap_basic(value, to)? {
                *value = basic;
                continue;
            }
            let Some(marker) = find(value.as_bytes()) else {
                continue;
            };
            let plugin = self.owner(marker);
            let text = std::str::from_utf8(value.as_bytes()).map_err(|_| {
                SendError::Refused(format!("{plugin}: a secret in a header that is not text"))
            })?;
            let swapped = self.swap(text, to, Escape::Raw)?;
            let mut header = HeaderValue::from_bytes(swapped.as_bytes()).map_err(|_| {
                SendError::Refused(format!(
                    "{plugin}: a secret that is not a header value, for {}",
                    to.host
                ))
            })?;
            header.set_sensitive(true);
            *value = header;
        }
        Ok(())
    }

    /// An `Authorization: Basic` value whose decoded credentials hold a
    /// marker, swapped and re-encoded; `None` for any other value.
    fn swap_basic(&self, value: &HeaderValue, to: &Dest) -> Result<Option<HeaderValue>, SendError> {
        let bytes = value.as_bytes();
        let Some(encoded) = bytes
            .get(..6)
            .filter(|scheme| scheme.eq_ignore_ascii_case(b"basic "))
            .map(|_| bytes[6..].trim_ascii())
        else {
            return Ok(None);
        };
        let Ok(decoded) = STANDARD.decode(encoded) else {
            return Ok(None);
        };
        let Some(marker) = find(&decoded) else {
            return Ok(None);
        };
        let Ok(text) = std::str::from_utf8(&decoded) else {
            return Err(SendError::Refused(format!(
                "{}: a secret in a Basic credential that is not text",
                self.owner(marker)
            )));
        };
        let swapped = Zeroizing::new(self.swap(text, to, Escape::Raw)?);
        let mut basic =
            HeaderValue::from_str(&format!("Basic {}", STANDARD.encode(swapped.as_bytes())))
                .expect("base64 is a header value");
        basic.set_sensitive(true);
        Ok(Some(basic))
    }

    fn swap_msgpack(&self, value: &mut rmpv::Value, to: &Dest) -> Result<(), SendError> {
        use rmpv::Value;
        match value {
            Value::String(s) => match s.as_str() {
                Some(text) => {
                    let swapped = self.swap(text, to, Escape::Raw)?;
                    *s = swapped.into();
                }
                None => self.unswapped(s.as_bytes(), "frame")?,
            },
            Value::Binary(bytes) | Value::Ext(_, bytes) => self.unswapped(bytes, "frame")?,
            Value::Array(items) => {
                for item in items {
                    self.swap_msgpack(item, to)?;
                }
            }
            Value::Map(pairs) => {
                for (k, v) in pairs {
                    self.swap_msgpack(k, to)?;
                    self.swap_msgpack(v, to)?;
                }
            }
            Value::Nil | Value::Boolean(_) | Value::Integer(_) | Value::F32(_) | Value::F64(_) => {}
        }
        Ok(())
    }

    /// Refuses a marker where nothing substitutes it.
    fn unswapped(&self, bytes: &[u8], place: &str) -> Result<(), SendError> {
        match find(bytes) {
            Some(marker) => Err(SendError::Refused(format!(
                "{}: a secret in the {place}",
                self.owner(marker)
            ))),
            None => Ok(()),
        }
    }

    fn owner(&self, marker: &str) -> String {
        self.egress().lock().holder(marker).map_or_else(
            || "an unknown login".to_owned(),
            |(_, entry, _)| entry.plugin.clone(),
        )
    }

    fn egress(&self) -> &Egress {
        &self.held.egress
    }
}

/// A marker, `taji-ref-<32 hex>`. Display, Debug and Serialize all write the
/// marker; no method returns a value.
#[derive(Clone)]
pub struct Secret(String);

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl serde::Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

/// What the host admits: `record`'s fields, the names whose values identify
/// the login, the hosts its markers may reach, and the fields the plugin may
/// read as values ([`Login::reveal`]).
pub struct Grant<'a> {
    pub plugin: &'a str,
    pub record: &'a str,
    pub identity: &'a [&'a str],
    pub fields: Vec<(&'a str, Zeroizing<String>)>,
    pub hosts: &'a [&'a str],
    pub reveal: &'a [&'a str],
}

/// What `Login::seal` answers: the status, the JSON without the sealed
/// fields, and each field moved in with whether its value differs from the
/// one the login held. A body that is not JSON answers `Null`, no fields, and
/// why it did not parse.
pub struct Sealed {
    pub status: reqwest::StatusCode,
    pub body: Value,
    pub fields: Vec<(String, bool)>,
    pub unreadable: Option<serde_json::Error>,
}

/// The host's persistence for sealed fields: it is handed only the fields a
/// login was admitted with, and only when a seal changed one, beside `was`,
/// every value a seal replaced in those fields, oldest first, which tells the
/// login's own record from one a relink stored. `keep` runs under the table's
/// write turn and must not call `flush`, `admit` or a `seal` of the same table,
/// nor drop the last clone of one of its `Login`s.
pub trait Keep: Send + Sync {
    /// Write the fields of the login `record` names into the vault record
    /// that holds them; none held is nothing to keep (true); false only while
    /// the vault is locked.
    fn keep(
        &self,
        plugin: &str,
        record: &str,
        fields: &[(String, Zeroizing<String>)],
        was: &[(String, Zeroizing<String>)],
    ) -> bool;
}

/// The process's one table of logins. Clones share it.
#[derive(Clone, Default)]
pub struct Egress(Arc<Mutex<Table>>);

impl fmt::Debug for Egress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Egress")
    }
}

#[derive(Default)]
struct Table {
    logins: BTreeMap<LoginId, Entry>,
    records: BTreeMap<(String, String), LoginId>,
    keep: Option<Arc<dyn Keep>>,
    /// Held across a write and its snapshot, so `Keep` takes one login's
    /// changes in the order they were sealed.
    writing: Arc<Mutex<()>>,
}

struct Entry {
    plugin: String,
    /// The identity field names.
    names: Vec<String>,
    /// admitted field -> the values a seal replaced, which a grant read
    /// before the vault took the rotation still carries.
    replaced: BTreeMap<String, Vec<Zeroizing<String>>>,
    label: String,
    /// Seals that changed an admitted field, and how many of them `Keep` has
    /// taken; unequal, the login waits for the vault and a record.
    changed: u64,
    kept: u64,
    fields: BTreeMap<String, Zeroizing<String>>,
    /// The fields the last grant named, the only ones handed to `Keep`; a
    /// field first seen at `seal` lives in the table alone.
    admitted: Vec<String>,
    hosts: Vec<String>,
    /// The fields [`Login::reveal`] hands out as values.
    reveal: Vec<String>,
    /// field -> marker
    markers: BTreeMap<String, String>,
    /// The token of this login's clones, while any is held.
    held: Weak<Held>,
    /// The records `forget` took from this login and no admit has named
    /// since: where an unwritten seal goes once no record names the login
    /// and no clone holds it.
    forgotten: Vec<String>,
}

impl Entry {
    /// Whether a seal replaced `value` in `field`.
    fn was_replaced(&self, field: &str, value: &str) -> bool {
        self.replaced
            .get(field)
            .is_some_and(|values| values.iter().any(|v| v.as_str() == value))
    }
}

impl Table {
    /// Drops every login no record points at and no one holds, with its
    /// values and markers, unless a seal the vault has not taken still has a
    /// forgotten record to go to.
    fn prune(&mut self) {
        let Table {
            logins, records, ..
        } = self;
        logins.retain(|id, entry| {
            entry.held.strong_count() > 0
                || records.values().any(|r| r == id)
                || entry.changed != entry.kept && !entry.forgotten.is_empty()
        });
    }

    fn holder(&self, marker: &str) -> Option<(&LoginId, &Entry, &str)> {
        self.logins.iter().find_map(|(id, entry)| {
            entry
                .markers
                .iter()
                .find(|(_, m)| *m == marker)
                .map(|(field, _)| (id, entry, field.as_str()))
        })
    }
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A websocket `Login::dial` opened, remembering the login that dialled it
/// and where it reached, so `authenticate` swaps only that login's markers
/// toward that host, and only over `wss` or to a loopback literal.
pub struct Socket {
    ws: Ws,
    to: Dest,
    login: Login,
}

impl Socket {
    /// The stream, for what the vendor reads before it authenticates.
    pub fn ws(&mut self) -> &mut Ws {
        &mut self.ws
    }

    /// The stream, to split once authenticated.
    pub fn into_ws(self) -> Ws {
        self.ws
    }

    /// Sends one auth frame, its markers swapped as the dialling login's toward the host dialled.
    pub async fn authenticate(&mut self, frame: Frame) -> Result<(), SendError> {
        let (login, to) = (&self.login, &self.to);
        let message = match frame {
            Frame::Text(text) => Message::text(login.swap(&text, to, Escape::Raw)?),
            Frame::Json(text) => Message::text(login.swap(&text, to, Escape::Json)?),
            Frame::Msgpack(bytes) => {
                let mut rest = bytes.as_slice();
                let refused = || {
                    SendError::Refused(format!(
                        "a frame for {} that is not one msgpack value",
                        to.host
                    ))
                };
                let mut value = rmpv::decode::read_value(&mut rest).map_err(|_| refused())?;
                if !rest.is_empty() {
                    return Err(refused());
                }
                login.swap_msgpack(&mut value, to)?;
                let mut out = Vec::with_capacity(bytes.len());
                rmpv::encode::write_value(&mut out, &value).expect("a Vec takes any write");
                Message::binary(out)
            }
        };
        self.ws.send(message).await.map_err(SendError::Socket)
    }
}

/// An auth frame. `Json` values are escaped as JSON string contents;
/// `Msgpack` is decoded order-preserving, its strings swapped, re-encoded.
pub enum Frame {
    Text(String),
    Json(String),
    Msgpack(Vec<u8>),
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SendError {
    /// Nothing was sent, or nothing was handed out: a send or frame refused
    /// before any byte left, a seal refused its pointers, or a reveal refused
    /// an undeclared or unvalued field. Names the plugin, and the host where
    /// there is one, never a value.
    #[error("refused: {0}")]
    Refused(String),
    /// The plugin's client failed; its URL is stripped.
    #[error(transparent)]
    Wire(reqwest::Error),
    #[error(transparent)]
    Socket(tungstenite::Error),
    /// The server answered the upgrade with this HTTP status.
    #[error("the upgrade was refused with status {0}")]
    Handshake(u16),
    /// The deflate socket failed, in words.
    #[error("socket: {0}")]
    Stream(String),
}

/// Where a request goes: its host, and whether a value sent there would
/// cross the network in cleartext (neither `https` nor `wss`, and not a
/// loopback literal, which never leaves the machine).
struct Dest {
    host: String,
    cleartext: bool,
}

impl Dest {
    fn new(scheme: &str, host: &str) -> Self {
        let loopback = (host.trim_start_matches('[').trim_end_matches(']'))
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
        Self {
            host: host.to_owned(),
            cleartext: !(scheme.eq_ignore_ascii_case("https")
                || scheme.eq_ignore_ascii_case("wss")
                || loopback),
        }
    }
}

#[derive(Clone, Copy)]
enum Escape {
    Raw,
    Json,
    Form,
}

impl Egress {
    pub fn new() -> Self {
        Self::default()
    }

    /// An `Egress` whose sealed fields are written through `keep`.
    pub fn keeping(keep: Arc<dyn Keep>) -> Self {
        Self(Arc::new(Mutex::new(Table {
            keep: Some(keep),
            ..Table::default()
        })))
    }

    /// The login whose identity fields each hold the grant's value, else
    /// one whose identity fields each hold it or replaced it at a seal, else a
    /// new one; `(plugin, record)` then points at it. A known login holds what
    /// the grant names plus the fields sealed and never admitted: its own value
    /// where the grant's is one a seal replaced, which leaves the record behind
    /// and the login unwritten, else the grant's. Its hosts are unioned, and an
    /// unwritten login is written now that a record names it.
    pub fn admit(&self, grant: Grant<'_>) -> Login {
        let Grant {
            plugin,
            record,
            identity,
            fields,
            hosts,
            reveal,
        } = grant;
        let fields: BTreeMap<String, Zeroizing<String>> = fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        let names: Vec<String> = identity.iter().map(|n| (*n).to_owned()).collect();
        let admitted: Vec<String> = fields.keys().cloned().collect();
        let hosts = hosts.iter().map(|h| bare(h).to_ascii_lowercase());
        let reveal = reveal.iter().map(|field| (*field).to_owned());
        let mut table = self.lock();
        let names_it = |entry: &Entry, or_replaced: bool| {
            entry.plugin == plugin
                && entry.names.len() == names.len()
                && entry.names.iter().zip(&names).all(|(own, theirs)| {
                    let value = fields.get(theirs).map_or("", |v| v.as_str());
                    entry.fields.get(own).map_or("", |v| v.as_str()) == value
                        || or_replaced && entry.was_replaced(own, value)
                })
        };
        let known = (table.logins.iter())
            .find(|(_, entry)| names_it(entry, false))
            .or_else(|| (table.logins.iter()).find(|(_, entry)| names_it(entry, true)))
            .map(|(id, _)| id.clone());
        let id = match known {
            Some(id) => {
                let entry = table.logins.get_mut(&id).expect("found above");
                let mut held = std::mem::take(&mut entry.fields);
                let mut behind = false;
                for (name, value) in fields {
                    let value = match held.remove(&name) {
                        Some(own) if own != value && entry.was_replaced(&name, &value) => {
                            behind = true;
                            own
                        }
                        _ => value,
                    };
                    entry.fields.insert(name, value);
                }
                if behind && entry.changed == entry.kept {
                    entry.changed += 1;
                }
                entry.fields.extend(
                    held.into_iter()
                        .filter(|(name, _)| !entry.admitted.contains(name)),
                );
                entry.names = names;
                entry.admitted = admitted;
                for host in hosts {
                    if !entry.hosts.contains(&host) {
                        entry.hosts.push(host);
                    }
                }
                for field in reveal {
                    if !entry.reveal.contains(&field) {
                        entry.reveal.push(field);
                    }
                }
                id
            }
            None => {
                // a vault handle's 64 random bits: a minted id's high half is its time
                #[allow(clippy::disallowed_methods)]
                let id = LoginId(format!(
                    "{plugin}.{:016x}",
                    uuid::Uuid::new_v4().as_u64_pair().0
                ));
                let label = identity
                    .first()
                    .and_then(|name| fields.get(*name))
                    .map(|v| last_four(v))
                    .unwrap_or_default();
                let entry = Entry {
                    plugin: plugin.to_owned(),
                    names,
                    replaced: BTreeMap::new(),
                    label,
                    changed: 0,
                    kept: 0,
                    fields,
                    admitted,
                    hosts: hosts.collect(),
                    reveal: reveal.collect(),
                    markers: BTreeMap::new(),
                    held: Weak::new(),
                    forgotten: Vec::new(),
                };
                table.logins.insert(id.clone(), entry);
                id
            }
        };
        table
            .records
            .insert((plugin.to_owned(), record.to_owned()), id.clone());
        for entry in table.logins.values_mut().filter(|e| e.plugin == plugin) {
            entry.forgotten.retain(|r| r != record);
        }
        table.prune();
        let unwritten = table.logins[&id].changed != table.logins[&id].kept;
        let login = self.held(&mut table, id);
        drop(table);
        if unwritten {
            self.write(login.id());
        }
        login
    }

    pub fn login(&self, plugin: &str, record: &str) -> Option<Login> {
        let mut table = self.lock();
        let id = table
            .records
            .get(&(plugin.to_owned(), record.to_owned()))?
            .clone();
        Some(self.held(&mut table, id))
    }

    /// A handle on `id`'s entry, sharing its clones' token, or a new token
    /// once none is held.
    fn held(&self, table: &mut Table, id: LoginId) -> Login {
        let entry = table
            .logins
            .get_mut(&id)
            .expect("a recorded login is in its table");
        let held = entry.held.upgrade().unwrap_or_else(|| {
            let held = Arc::new(Held {
                egress: self.clone(),
                id: id.clone(),
            });
            entry.held = Arc::downgrade(&held);
            held
        });
        Login {
            id,
            label: entry.label.clone(),
            held,
        }
    }

    pub fn forget(&self, plugin: &str, record: &str) {
        let mut table = self.lock();
        let forgotten = table
            .records
            .remove(&(plugin.to_owned(), record.to_owned()));
        if let Some(entry) = forgotten.and_then(|id| table.logins.get_mut(&id))
            && !entry.forgotten.iter().any(|r| r == record)
        {
            entry.forgotten.push(record.to_owned());
        }
        table.prune();
    }

    /// Writes every login whose seal `Keep` has not taken: sealed while the
    /// vault was locked, or while no record named it.
    pub fn flush(&self) {
        let unwritten: Vec<LoginId> = (self.lock().logins.iter())
            .filter(|(_, entry)| entry.changed != entry.kept)
            .map(|(id, _)| id.clone())
            .collect();
        for id in unwritten {
            self.write(&id);
        }
    }

    /// Hands every record pointing at `id` its admitted fields and the values
    /// a seal replaced in them through `Keep`, else, once no clone holds it,
    /// every record `forget` took from it, outside the table's lock and in
    /// seal order; true once all are written or nothing is unwritten, false
    /// while the vault is locked or no record is there to take it.
    fn write(&self, id: &LoginId) -> bool {
        let writing = self.lock().writing.clone();
        let _turn = writing.lock().unwrap_or_else(PoisonError::into_inner);
        let (keep, plugin, records, fields, was, version) = {
            let mut table = self.lock();
            let keep = table.keep.clone();
            let Some(entry) = table.logins.get_mut(id) else {
                return true;
            };
            let Some(keep) = keep else {
                entry.kept = entry.changed;
                return true;
            };
            if entry.kept == entry.changed {
                return true;
            }
            let (plugin, version) = (entry.plugin.clone(), entry.changed);
            let fields: Vec<(String, Zeroizing<String>)> = (entry.fields.iter())
                .filter(|(name, _)| entry.admitted.contains(name))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let was: Vec<(String, Zeroizing<String>)> = (entry.replaced.iter())
                .filter(|(name, _)| entry.admitted.contains(name))
                .flat_map(|(name, values)| values.iter().map(|v| (name.clone(), v.clone())))
                .collect();
            let mut records: Vec<String> = (table.records.iter())
                .filter(|(_, points)| *points == id)
                .map(|((_, record), _)| record.clone())
                .collect();
            let entry = &table.logins[id];
            if records.is_empty() && entry.held.strong_count() == 0 {
                records.clone_from(&entry.forgotten);
            }
            (keep, plugin, records, fields, was, version)
        };
        if records.is_empty()
            || !(records.iter()).all(|record| keep.keep(&plugin, record, &fields, &was))
        {
            return false;
        }
        let mut table = self.lock();
        if let Some(entry) = table.logins.get_mut(id) {
            entry.kept = version;
        }
        table.prune();
        true
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The field at `pointer`, removed from `json` (an array element becomes
/// `null`), named by the pointer's last token. `null` and `""` are not values.
fn take(json: &mut Value, pointer: &str) -> Option<(String, Zeroizing<String>)> {
    let (parent, last) = pointer.rsplit_once('/')?;
    let name = last.replace("~1", "/").replace("~0", "~");
    let taken = match json.pointer_mut(parent)? {
        Value::Object(map) => map.remove(&name)?,
        Value::Array(items) => items.get_mut(name.parse::<usize>().ok()?)?.take(),
        _ => return None,
    };
    let value = match taken {
        Value::Null => return None,
        Value::String(text) if text.is_empty() => return None,
        Value::String(text) => text,
        other => other.to_string(),
    };
    Some((name, Zeroizing::new(value)))
}

/// `bytes` with each of `forms` (longest first) replaced by its marker where
/// it starts, and how many bytes were read: with `hold`, the scan stops where
/// all that is left is a proper prefix of a form.
fn replace(forms: &[(Zeroizing<Vec<u8>>, String)], bytes: &[u8], hold: bool) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if hold && (forms.iter()).any(|(v, _)| v.len() > rest.len() && v.starts_with(rest)) {
            break;
        }
        match forms.iter().find(|(v, _)| rest.starts_with(v)) {
            Some((value, marker)) => {
                out.extend_from_slice(marker.as_bytes());
                at += value.len();
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    (out, at)
}

/// How a body's content type escapes a value.
fn body_escape(headers: &HeaderMap) -> Escape {
    let essence = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if essence == "application/json" || essence.ends_with("+json") {
        Escape::Json
    } else if essence == "application/x-www-form-urlencoded" {
        Escape::Form
    } else {
        Escape::Raw
    }
}

#[allow(clippy::disallowed_methods)] // an unguessable stand-in for a secret
fn mint() -> String {
    format!("{MARK}{:032x}", uuid::Uuid::new_v4().as_u128())
}

fn is_marker(bytes: &[u8]) -> bool {
    bytes.len() == MARKER_LEN
        && bytes.starts_with(MARK.as_bytes())
        && bytes[MARK.len()..]
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The first marker in `bytes`.
fn find(bytes: &[u8]) -> Option<&str> {
    bytes
        .windows(MARKER_LEN)
        .find(|w| is_marker(w))
        .map(|w| std::str::from_utf8(w).expect("a marker is ASCII"))
}

/// `host` without a `:port`.
fn bare(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

fn last_four(value: &str) -> String {
    let skip = value.chars().count().saturating_sub(4);
    value.chars().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A sign-in whose `refresh_token` is admitted and whose `access_token`
    /// is first seen at a seal.
    fn signed_in(egress: &Egress) -> Login {
        egress.admit(Grant {
            plugin: "tradestation",
            record: "tradestation_live",
            identity: &["client_id", "refresh_token"],
            fields: vec![
                ("client_id", Zeroizing::new("c-test".to_owned())),
                ("refresh_token", Zeroizing::new("r-test-one".to_owned())),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        })
    }

    async fn sealed(login: &Login, answer: Value) {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&server)
            .await;
        let response = reqwest::get(server.uri()).await.expect("answered");
        login
            .seal(response, &["/access_token", "/refresh_token"])
            .await
            .expect("sealed");
    }

    fn replaced(egress: &Egress, login: &Login, field: &str) -> Vec<String> {
        egress.lock().logins[login.id()]
            .replaced
            .get(field)
            .map(|values| values.iter().map(|v| v.to_string()).collect())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn redact_replaces_each_held_value_with_its_marker() {
        let egress = Egress::new();
        let login = signed_in(&egress);
        sealed(
            &login,
            json!({"access_token": "a\"test one", "refresh_token": "r-test-two"}),
        )
        .await;
        let (access, refresh, client) = (
            login.secret("access_token").to_string(),
            login.secret("refresh_token").to_string(),
            login.secret("client_id").to_string(),
        );
        let echoed = "id c-test; old r-test-one; new r-test-two; raw a\"test one; \
                      json a\\\"test one; form a%22test+one; c-tes";
        let redacted = String::from_utf8(login.redact(echoed.as_bytes())).unwrap();
        assert_eq!(
            redacted,
            format!(
                "id {client}; old {refresh}; new {refresh}; raw {access}; \
                 json {access}; form {access}; c-tes"
            )
        );
        let other = Egress::new();
        let stranger = other.admit(Grant {
            plugin: "p",
            record: "p",
            identity: &["key"],
            fields: vec![("key", Zeroizing::new("c-test".to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        assert_eq!(
            String::from_utf8(stranger.redact(b"c-test and r-test-two")).unwrap(),
            format!("{} and r-test-two", stranger.secret("key")),
            "a login redacts its own values alone"
        );
    }

    #[cfg(feature = "egress-harness")]
    #[tokio::test]
    async fn a_capped_dial_refuses_a_frame_over_the_cap_from_its_header() {
        use futures_util::StreamExt;
        use tungstenite::error::{CapacityError, Error};

        let up = harness::Upstream::start().await;
        let (big, cap) = (2 << 20, 1 << 20);
        up.say(vec![Message::binary(vec![0u8; big])]).await;
        let (_, login) = harness::fixed("p", &["key"], &[("key", "k-test")]);
        let config = WebSocketConfig::default()
            .max_message_size(Some(cap))
            .max_frame_size(Some(cap));
        let mut socket = login.dial_with(up.ws(), None, Some(config)).await.unwrap();
        match socket.ws().next().await {
            // `size` is the header's length: the payload was never read.
            Some(Err(Error::Capacity(CapacityError::MessageTooLong { size, max_size }))) => {
                assert_eq!((size, max_size), (big, cap));
            }
            other => panic!(
                "not refused at its header: {:?}",
                other.map(|m| m.map(|m| m.len()))
            ),
        }
    }

    /// No grant carries a field the login was never admitted with, so its
    /// replaced values would only pile up for the life of the process.
    #[tokio::test]
    async fn only_an_admitted_fields_replaced_value_is_remembered() {
        let egress = Egress::new();
        let login = signed_in(&egress);
        sealed(&login, json!({"access_token": "a-test-one"})).await;
        sealed(
            &login,
            json!({"access_token": "a-test-two", "refresh_token": "r-test-two"}),
        )
        .await;
        assert!(replaced(&egress, &login, "access_token").is_empty());
        assert_eq!(replaced(&egress, &login, "refresh_token"), ["r-test-one"]);
        let stale = signed_in(&egress);
        assert_eq!(stale.id(), login.id(), "a grant read before the rotation");
    }
}
