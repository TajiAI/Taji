//! The web UI's own routes: the bundle, the symbol logos, and the nonces that
//! hand the page and the sheet their tokens. The page is a wire client like
//! any other — it holds no state the kernel does not hold — so the only thing it
//! needs that `/read` and `/verb` do not give it is a way to learn the token
//! without one.
//!
//! A symbol's logo is relayed from Taji's logo service, which caches it; the
//! kernel keeps nothing.
//!
//! The bundle's text files come with `.br` and `.gz` copies ([`packed`]).
//!
//! The bundle is embedded in this binary at compile time, so an install needs
//! no environment. `TAJI_UI_DIR` overrides it from disk for the dev loop: set,
//! it is the only source consulted, and what it does not hold is 404. A tree
//! that never built `ui/` embeds nothing, which is 404 on `GET /app/…` and 501
//! `no bundle` on `ui/open`.
//!
//! Held by [`serve`](super::serve) and answered on the connection thread: the
//! nonce is the wire's own state and the app holds none of it.

use crate::wire::Code;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rust_embed::Embed;
use serde_json::json;
use tokio::runtime::Handle;

use super::answers::{self, Secret};
use super::{Reply, Tokens};
use taji_plugin::Scope;
use taji_trading::unescape;

/// The built page, compiled in. `debug-embed` so a debug binary serves the same
/// bytes a release one does — the gate runs on `target/debug/taji`;
/// `allow_missing` so a checkout that never built `ui/` still compiles, with an
/// empty bundle. Cargo does not watch a proc macro's folder, so
/// [`build.rs`](../../build.rs) re-runs this crate when `ui/dist` changes.
#[derive(Embed)]
#[folder = "../../../ui/dist/"]
#[allow_missing = true]
struct Bundle;

/// Where under `/app/` a symbol's logo is answered.
pub(super) const LOGO: &str = "logo/";

/// Taji's logo service, answering `<category>/<SYMBOL>.png`; `TAJI_LOGO_URL`
/// overrides it, and empty asks nothing.
const LOGO_URL: &str = "https://logos.taji.is";

/// A fetched logo larger than this is refused.
const LOGO_BYTES: usize = 256 * 1024;

const LOGO_TIMEOUT: Duration = Duration::from_secs(5);

/// Long enough for Chrome to start and load the page, short enough that a URL
/// left in a shell's history is worthless. Single use on top of that.
const LIFE: Duration = Duration::from_secs(60);

/// The nonce this run last minted per scope, `Page` and `Sheet`, and per
/// whether it buys the by-hand token, and the port the page is reached on. One
/// at a time per slot: minting again kills that slot's last, so a plain
/// `ui/open` never kills the keyed window's, and a used one is gone.
pub struct Ui {
    port: u16,
    live: Mutex<HashMap<(Scope, bool), (String, Instant)>>,
    clients: AtomicUsize,
}

/// The web UI's address, asked for by the window's main process or a script.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PageOpening {
    /// `true` forces the page's WebGL2 backend.
    #[serde(default)]
    pub gl: Option<bool>,
    /// This run's window key: the nonce then buys the by-hand token.
    #[serde(default)]
    pub key: Option<Secret>,
}

/// The link sheet's address, asked for by the window's main process or a script.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetOpening {
    /// This run's window key: the nonce then buys the by-hand sheet token.
    #[serde(default)]
    pub key: Option<Secret>,
}

/// The page a nonce opens.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct PageOpened {
    /// `http://127.0.0.1:<port>/app/[sheet/]?n=<nonce>[&gl=1]`; the nonce lives 60 s and is single use.
    pub url: String,
}

impl Ui {
    #[must_use]
    pub fn new(port: u16) -> Self {
        Self {
            port,
            live: Mutex::new(HashMap::new()),
            clients: AtomicUsize::new(0),
        }
    }

    /// `POST /verb/ui/open` — the page's URL, the prior page nonce of its kind
    /// replaced; a body whose `key` is this run's window key mints a by-hand
    /// nonce.
    pub fn mint(&self, body: &[u8], tokens: &Tokens) -> Reply {
        let PageOpening { gl, key } = match answers::ask(body) {
            Ok(opening) => opening,
            Err(refusal) => return refusal,
        };
        let by_hand = tokens.keyed(key.as_ref().map(Secret::as_str));
        self.url(
            Scope::Page,
            by_hand,
            "",
            if gl == Some(true) { "&gl=1" } else { "" },
        )
    }

    /// `POST /verb/ui/sheet` — the sheet's URL, the prior sheet nonce of its
    /// kind replaced; a body whose `key` is this run's window key mints a
    /// by-hand sheet nonce.
    pub fn sheet(&self, body: &[u8], tokens: &Tokens) -> Reply {
        let SheetOpening { key } = match answers::ask(body) {
            Ok(opening) => opening,
            Err(refusal) => return refusal,
        };
        let by_hand = tokens.keyed(key.as_ref().map(Secret::as_str));
        self.url(Scope::Sheet, by_hand, "sheet/", "")
    }

    fn url(&self, scope: Scope, by_hand: bool, path: &str, query: &str) -> Reply {
        if !have_page() {
            return Reply::refusal(Code::NoBundle, "this build holds no page");
        }
        let nonce = self.mint_at(scope, by_hand, Instant::now());
        Reply::of(
            200,
            &PageOpened {
                url: format!("http://127.0.0.1:{}/app/{path}?n={nonce}{query}", self.port),
            },
        )
    }

    pub(super) fn mint_at(&self, scope: Scope, by_hand: bool, now: Instant) -> String {
        let nonce = super::random_hex();
        (self.live.lock().expect("the nonce")).insert((scope, by_hand), (nonce.clone(), now));
        nonce
    }

    /// `POST /app/token` — the token of the scope whose live nonce this is,
    /// the by-hand one for a by-hand nonce, which is then spent. A dead or
    /// reused one is 401. A page's counts in [`Ui::clients`], and `first` runs
    /// when it is the run's first page.
    pub fn exchange(&self, nonce: Option<&str>, tokens: &Tokens, first: impl FnOnce()) -> Reply {
        self.exchange_at(nonce, tokens, Instant::now(), first)
    }

    pub(super) fn exchange_at(
        &self,
        nonce: Option<&str>,
        tokens: &Tokens,
        now: Instant,
        first: impl FnOnce(),
    ) -> Reply {
        let mut live = self.live.lock().expect("the nonce");
        let held = (live.iter())
            .find(|(_, (held, minted))| {
                now.duration_since(*minted) < LIFE
                    && nonce.is_some_and(|given| super::ws::token_ok(given, held))
            })
            .map(|(slot, _)| *slot);
        let Some((scope, by_hand)) = held else {
            return Reply::refusal(Code::Unauthorized, "the nonce is dead or spent");
        };
        live.remove(&(scope, by_hand));
        drop(live);
        if scope == Scope::Page && self.clients.fetch_add(1, Ordering::Relaxed) == 0 {
            first();
        }
        let token = if by_hand {
            tokens.hand(scope)
        } else {
            tokens.of(scope)
        };
        Reply::json(200, &json!({ "token": token }))
    }

    /// `GET /read/ui/clients` — how many pages bought this run's token.
    pub fn clients(&self) -> Reply {
        Reply::of(
            200,
            &Clients {
                clients: self.clients.load(Ordering::Relaxed),
            },
        )
    }
}

/// The windows that hold a page token.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Clients {
    /// How many pages bought the `page` token through `/app/token`, a sheet counting none: how a script knows a window loaded.
    pub clients: usize,
}

/// The dev override's directory as `TAJI_UI_DIR` spells it, set or not —
/// unresolvable is still set, so a dev who named a dead directory gets its 404
/// rather than the embedded bundle.
pub(super) fn named() -> Option<PathBuf> {
    std::env::var_os("TAJI_UI_DIR")
        .filter(|named| !named.is_empty())
        .map(PathBuf::from)
}

/// Whether there is a page at all to open.
fn have_page() -> bool {
    named().map_or_else(
        || Bundle::get("index.html").is_some(),
        |named| dunce::canonicalize(named).is_ok(),
    )
}

/// `GET /app/<path>`, tokenless — the bundle holds no secret. `/app/` is
/// `index.html`, `/app/sheet/` `sheet/index.html`, and the query string is the
/// page's, not this route's.
pub fn page(path: &str) -> Reply {
    let Some(key) = asked(path) else {
        return super::no_route();
    };
    bytes(&key).map_or_else(super::no_route, |body| Reply {
        status: 200,
        content_type: mime(Path::new(&key)),
        body,
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    })
}

/// `GET /app/<path>` from a precompressed copy of its file, `<file>.br` or
/// `<file>.gz` (written beside each at build, `ui/vite.config.ts`), in the
/// coding `accept` (the request's `Accept-Encoding`) allows, `br` first; the
/// type stays the file's. `None` where there is no such copy, and [`page`]
/// answers the file itself. Only the static bundle is packed: compressing a
/// body that carries a secret beside attacker-chosen text is BREACH.
pub fn packed(path: &str, accept: Option<&str>) -> Option<(Reply, &'static str)> {
    let (key, accept) = (asked(path)?, accept?);
    [("br", "br"), ("gzip", "gz")]
        .into_iter()
        .filter(|(coding, _)| accepts(accept, coding))
        .find_map(|(coding, ext)| {
            let body = bytes(&format!("{key}.{ext}"))?;
            let reply = Reply {
                status: 200,
                content_type: mime(Path::new(&key)),
                body,
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            };
            Some((reply, coding))
        })
}

/// Whether `Accept-Encoding: <header>` names `coding` with a q-value above zero.
fn accepts(header: &str, coding: &str) -> bool {
    header.split(',').any(|item| {
        let mut parts = item.split(';');
        parts
            .next()
            .is_some_and(|name| name.trim().eq_ignore_ascii_case(coding))
            && parts.all(|param| {
                (param.trim().strip_prefix("q="))
                    .is_none_or(|q| q.trim().parse::<f32>().is_ok_and(|q| q > 0.0))
            })
    })
}

/// `key`'s bytes: the override's directory when `TAJI_UI_DIR` is set, else the embedded bundle.
fn bytes(key: &str) -> Option<Vec<u8>> {
    match named() {
        Some(named) => on_disk(&named, key),
        None => Bundle::get(key).map(|file| file.data.into_owned()),
    }
}

/// `Cache-Control` for `GET /app/<path>` answered `status`: the embedded
/// bundle's `assets/` are named by content hash, so they never change under
/// their name; the page is `no-store`, so it names a new build's assets on the
/// next load and never replays a spent nonce. `TAJI_UI_DIR` is the dev loop,
/// all `no-store`. A logo's is the logo service's ([`logo`]).
pub fn cache(path: &str, status: u16) -> &'static str {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    if status == 200 && named().is_none() && path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    }
}

/// The head fields `GET /app/<path>` adds: a document (the page, the sheet)
/// shares no browsing context with a window it opens and may ask for no device
/// but, on the page (`index.html`) alone, the microphone (voice); the sheet,
/// where a secret is typed, may ask for none and is never framed, whatever
/// `frame-ancestors` a browser honours; the frame sheet and the frame
/// runtime are CORS, so a framed plugin's opaque origin reads their rules
/// and imports its modules; every other bundle file except
/// `logo/` carries `Cross-Origin-Resource-Policy: same-origin` so another
/// site cannot probe the bundle. Judged on the file [`page`] answers, so no
/// spelling of the path escapes it.
pub fn framing(path: &str) -> String {
    let Some(key) = asked(path) else {
        return String::new();
    };
    let mut fields = String::new();
    if key.ends_with(".html") {
        let microphone = if key == "index.html" { "(self)" } else { "()" };
        fields += &format!(
            "Cross-Origin-Opener-Policy: same-origin\r\nPermissions-Policy: camera=(), microphone={microphone}, geolocation=(), usb=(), serial=(), hid=(), bluetooth=(), midi=(), payment=(), display-capture=()\r\n"
        );
    }
    if key.starts_with("sheet/") {
        fields += "X-Frame-Options: DENY\r\n";
    }
    if key == "frame/kit.css" || key.starts_with("frame/runtime/") {
        fields += "Access-Control-Allow-Origin: *\r\n";
    } else if !key.starts_with(LOGO) {
        fields += "Cross-Origin-Resource-Policy: same-origin\r\n";
    }
    fields
}

/// The bundle file `GET /app/<path>` answers: the query and fragment dropped,
/// a path ending `/` its `index.html`.
fn asked(path: &str) -> Option<String> {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    match path.strip_suffix('/') {
        Some(dir) => key(&format!("{dir}/index.html")),
        None => key(path),
    }
}

/// `TAJI_LOGO_URL`, else [`LOGO_URL`].
pub fn logo_url() -> String {
    std::env::var("TAJI_LOGO_URL").unwrap_or_else(|_| LOGO_URL.into())
}

/// `GET /app/logo/<category>/<symbol>`: the service's PNG at `base` and its
/// `Cache-Control`, else 404 (with the service's `Cache-Control` where it said
/// 404 itself); `None` where `path` is not a logo's. Blocks the
/// connection thread on `runtime` for the fetch; an empty `base` asks nothing.
pub fn logo(path: &str, base: &str, runtime: &Handle) -> Option<(Reply, Option<String>)> {
    let key = asked(path)?.strip_prefix(LOGO)?.to_string();
    if !logo_key(&key) {
        return Some((super::no_route(), None));
    }
    if base.is_empty() {
        return Some((super::no_route(), None));
    }
    let url = format!("{base}/{key}.png");
    Some(match runtime.block_on(fetch_logo(&url)) {
        Ok((Some(body), cache)) => (image(body), cache),
        Ok((None, cache)) => (super::no_route(), cache),
        Err(e) => {
            log::info!("logo: {url} did not answer ({e})");
            (super::no_route(), None)
        }
    })
}

/// Whether `path` (under `/app/`) is a symbol's logo the service could hold.
pub(super) fn is_logo(path: &str) -> bool {
    asked(path)
        .and_then(|key| key.strip_prefix(LOGO).map(logo_key))
        .unwrap_or(false)
}

/// The keys the service can hold: `<category>/<SYMBOL>`, the category lower
/// case, the symbol `[A-Z0-9.$^-]{1,24}`, so the URL and the file name need no
/// escaping.
fn logo_key(key: &str) -> bool {
    key.split_once('/').is_some_and(|(category, symbol)| {
        !category.is_empty()
            && category.bytes().all(|b| b.is_ascii_lowercase())
            && (1..=24).contains(&symbol.len())
            && symbol
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"$.^-".contains(&b))
    })
}

fn image(body: Vec<u8>) -> Reply {
    Reply {
        status: 200,
        content_type: "image/png",
        body,
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    }
}

/// The body and `Cache-Control` of a 200 PNG of at most [`LOGO_BYTES`]; the
/// service's own 404 is no body and its `Cache-Control`, so a miss is not asked
/// again within its life; any other status and any transport failure are `Err`.
async fn fetch_logo(url: &str) -> Result<(Option<Vec<u8>>, Option<String>), String> {
    let words = |e: reqwest::Error| e.to_string();
    let mut answer = reqwest::Client::builder()
        .timeout(LOGO_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(words)?
        .get(url)
        .send()
        .await
        .map_err(words)?;
    let cache = answer
        .headers()
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    match answer.status().as_u16() {
        200 => {}
        404 => return Ok((None, cache)),
        status => return Err(format!("status {status}")),
    }
    let png = answer
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .is_some_and(|kind| kind.as_bytes().starts_with(b"image/png"));
    if !png {
        return Err("not image/png".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(words)? {
        body.extend_from_slice(&chunk);
        if body.len() > LOGO_BYTES {
            return Err("over 256 KiB".into());
        }
    }
    Ok((Some(body), cache))
}

/// The bundle-relative path `path` asks for, or `None` for one that leaves the
/// bundle: a segment that is `..`, `.`, empty, or carries a separator of its
/// own. Decoded per segment, so `%2e%2e` is `..` here too.
fn key(path: &str) -> Option<String> {
    if path.is_empty() {
        return Some("index.html".into());
    }
    let mut key = String::new();
    for segment in path.split('/') {
        let segment = unescape(segment);
        if segment.is_empty()
            || segment == ".."
            || segment == "."
            || segment.contains('\\')
            || segment.contains('/')
        {
            return None;
        }
        if !key.is_empty() {
            key.push('/');
        }
        key.push_str(&segment);
    }
    Some(key)
}

/// `key`'s bytes under the override's `root`, canonicalized so a symlink inside
/// the bundle cannot reach out of it either.
fn on_disk(root: &Path, key: &str) -> Option<Vec<u8>> {
    let root = dunce::canonicalize(root).ok()?;
    let file = dunce::canonicalize(root.join(key)).ok()?;
    file.starts_with(&root).then(|| std::fs::read(&file).ok())?
}

/// By extension, because [`Reply::content_type`](super::Reply) is `&'static str`
/// and every answer here is one of these.
pub(super) fn mime(file: &Path) -> &'static str {
    match file.extension().and_then(std::ffi::OsStr::to_str) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("json" | "map") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        // The sound cues' files (`packages/kit/trade/sounds/`): an octet stream is no media the page plays.
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
static UI_DIR: Mutex<()> = Mutex::new(());

/// A test's hold on the process environment: every test that sets a variable or serves a page (which reads
/// `TAJI_UI_DIR` and `TAJI_LOGO_URL`) holds one, so they run one at a time. Dropped, a panic's unwind included,
/// it puts back what each variable it set held before.
#[cfg(test)]
pub(crate) struct Env {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    _serial: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Env {
    pub(crate) fn hold() -> Env {
        Env {
            saved: Vec::new(),
            _serial: UI_DIR.lock().unwrap_or_else(|e| e.into_inner()),
        }
    }

    pub(crate) fn set(&mut self, key: &'static str, value: impl AsRef<std::ffi::OsStr>) {
        self.save(key);
        put(key, Some(value.as_ref()));
    }

    pub(super) fn unset(&mut self, key: &'static str) {
        self.save(key);
        put(key, None);
    }

    fn save(&mut self, key: &'static str) {
        if !self.saved.iter().any(|(k, _)| *k == key) {
            self.saved.push((key, std::env::var_os(key)));
        }
    }
}

#[cfg(test)]
impl Drop for Env {
    fn drop(&mut self) {
        for (key, value) in std::mem::take(&mut self.saved) {
            put(key, value.as_deref());
        }
    }
}

#[cfg(test)]
fn put(key: &str, value: Option<&std::ffi::OsStr>) {
    // SAFETY: `UI_DIR` is held, as it is by every test that reads these variables.
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use super::*;

    /// A bundle of one page and one script.
    fn bundle() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temp dir");
        std::fs::write(dir.path().join("index.html"), "<!doctype html>").expect("the page");
        std::fs::write(dir.path().join("main.js"), "export {}").expect("the script");
        dir
    }

    #[test]
    fn a_held_env_puts_each_variable_back_after_a_failed_assert() {
        let was = {
            let _env = Env::hold();
            std::env::var_os("TAJI_UI_DIR")
        };
        let dir = bundle();
        let failed = std::panic::catch_unwind(|| {
            let mut env = Env::hold();
            env.set("TAJI_UI_DIR", dir.path());
            panic!("an assert failed");
        });
        assert!(failed.is_err());
        let _env = Env::hold();
        assert_eq!(std::env::var_os("TAJI_UI_DIR"), was);
    }

    #[test]
    fn only_the_page_may_ask_for_the_microphone() {
        let rest = "geolocation=(), usb=(), serial=(), hid=(), bluetooth=(), midi=(), payment=(), display-capture=()\r\n";
        for (path, microphone) in [
            ("", "(self)"),
            ("index.html", "(self)"),
            ("sheet/", "()"),
            ("sheet/index.html", "()"),
            ("other/index.html", "()"),
        ] {
            let line = format!("Permissions-Policy: camera=(), microphone={microphone}, {rest}");
            assert!(framing(path).contains(&line), "{path:?}: {}", framing(path));
        }
    }

    #[test]
    fn the_bundle_answers_its_own_files_and_nothing_above_them() {
        let dir = bundle();
        let above = dir.path().parent().expect("a parent").join("secret.txt");
        std::fs::write(&above, "not yours").expect("the file above");
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());

        let index = page("");
        assert_eq!(index.status, 200);
        assert_eq!(index.content_type, "text/html; charset=utf-8");
        // The override's bytes, not whatever this binary embedded.
        assert_eq!(index.body, b"<!doctype html>");
        // The query is the page's own; the route ignores it.
        assert_eq!(page("?n=abc&gl=1").status, 200);
        assert_eq!(page("main.js").content_type, "text/javascript");
        assert_eq!(mime(Path::new("assets/fault-B2xQ.wav")), "audio/wav");
        // A phone installs Taji as an app only off a manifest served as JSON.
        assert_eq!(
            mime(Path::new("manifest.webmanifest")),
            "application/manifest+json"
        );

        for escape in [
            "../secret.txt",
            "%2e%2e/secret.txt",
            "..%2fsecret.txt",
            "../../etc/passwd",
            "..\\secret.txt",
            "//main.js",
            "sub//main.js",
            ".",
            "nothing.js",
        ] {
            assert_eq!(page(escape).status, 404, "{escape}");
        }
    }

    /// With no override the embedded bundle is the page — or, in a checkout
    /// that never built `ui/`, there is no page at all.
    #[test]
    fn no_ui_dir_serves_the_embedded_bundle_or_refuses_where_there_is_none() {
        let mut env = Env::hold();
        env.unset("TAJI_UI_DIR");
        let answered = Ui::new(7790).mint(b"{}", &tokens());
        if Bundle::get("index.html").is_some() {
            let index = page("");
            assert_eq!(index.status, 200);
            assert_eq!(index.content_type, "text/html; charset=utf-8");
            assert!(!index.body.is_empty());
            assert_eq!(page("../Cargo.toml").status, 404);
            assert_eq!(page("nothing.js").status, 404);
            assert_eq!(answered.status, 200);
        } else {
            assert_eq!(page("").status, 404);
            assert_eq!(answered.status, 501);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json"),
                json!({ "error": "no_bundle", "reason": "this build holds no page" }),
            );
        }
    }

    #[test]
    fn a_precompressed_copy_answers_the_coding_the_request_allows() {
        let dir = bundle();
        std::fs::write(dir.path().join("main.js.br"), "brotli").expect("the br copy");
        std::fs::write(dir.path().join("main.js.gz"), "gzip").expect("the gz copy");
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let answer = |accept| {
            packed("main.js", accept)
                .map(|(reply, coding)| (reply.status, reply.content_type, reply.body, coding))
        };
        let js = "text/javascript";
        assert_eq!(
            answer(Some("gzip, deflate, br, zstd")),
            Some((200, js, b"brotli".to_vec(), "br")),
            "br wins where both are allowed"
        );
        assert_eq!(
            answer(Some("gzip;q=0.8, BR;q=0")),
            Some((200, js, b"gzip".to_vec(), "gzip"))
        );
        assert_eq!(
            answer(Some("gzip")),
            Some((200, js, b"gzip".to_vec(), "gzip"))
        );
        for none in [None, Some(""), Some("deflate"), Some("br;q=0, gzip;q=0.0")] {
            assert_eq!(answer(none), None, "{none:?}");
        }
        // No copy: the plain file, which `page` answers.
        assert_eq!(packed("index.html", Some("br, gzip")).map(|(_, c)| c), None);
        assert_eq!(packed("../main.js", Some("br")).map(|(_, c)| c), None);
    }

    /// The head's `Accept-Encoding` reaches [`packed`] through the wire, and the
    /// answer says what it is and what it varies on.
    #[test]
    fn the_wire_answers_a_precompressed_asset_with_its_coding_and_vary() {
        use crate::wire::tests::{head, wire};
        let dir = bundle();
        std::fs::create_dir(dir.path().join("assets")).expect("assets");
        for (file, body) in [
            ("app.js", "export {}"),
            ("app.js.br", "br"),
            ("app.js.gz", "gz"),
        ] {
            std::fs::write(dir.path().join("assets").join(file), body).expect("an asset");
        }
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let addr = wire(
            |_| Reply::json(200, &json!({})),
            crate::wire::ws::Stamper::booted(),
        );
        let lines = |encoding: &str| {
            head(
                addr,
                &format!("GET /app/assets/app.js HTTP/1.1\r\nHost: localhost\r\n{encoding}\r\n"),
            )
        };
        for (asked, coding, length) in [
            ("Accept-Encoding: gzip, br\r\n", Some("br"), 2),
            ("Accept-Encoding: gzip\r\n", Some("gzip"), 2),
            ("", None, 9),
        ] {
            let lines = lines(asked);
            assert_eq!(lines[0], "HTTP/1.1 200 OK", "{asked:?}");
            let has = |line: String| lines.contains(&line);
            assert_eq!(
                lines.iter().any(|l| l.starts_with("Content-Encoding: ")),
                coding.is_some(),
                "{lines:?}"
            );
            if let Some(coding) = coding {
                assert!(has(format!("Content-Encoding: {coding}")), "{lines:?}");
            }
            assert!(has("Vary: Accept-Encoding".into()), "{lines:?}");
            assert!(has("Content-Type: text/javascript".into()), "{lines:?}");
            assert!(has(format!("Content-Length: {length}")), "{lines:?}");
        }
    }

    /// A PNG's signature, all a test logo needs to be one.
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    /// A logo service on 127.0.0.1 answering each connection with the next of
    /// `answers` (status line, content type, body), then gone; each request
    /// line's path lands in the list.
    fn service(
        answers: Vec<(&'static str, &'static str, &'static [u8])>,
    ) -> (String, Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its port").port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = asked.clone();
        let served = std::thread::spawn(move || {
            for (status, kind, body) in answers {
                let (stream, _) = listener.accept().expect("a connection");
                let mut reader = std::io::BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).expect("the request line");
                heard
                    .lock()
                    .unwrap()
                    .push(line.split(' ').nth(1).unwrap_or_default().to_string());
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nCache-Control: public, max-age=604800\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                (&stream).write_all(head.as_bytes()).expect("the head");
                (&stream).write_all(body).expect("the body");
            }
        });
        (format!("http://127.0.0.1:{port}"), asked, served)
    }

    #[test]
    fn a_logo_is_relayed_with_the_services_cache_control() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (base, asked, served) = service(vec![("200 OK", "image/png", PNG)]);
        let (hit, cache) =
            logo("logo/stocks/BRK.B", &base, runtime.handle()).expect("a logo's path");
        assert_eq!(
            (hit.status, hit.content_type, hit.body.as_slice()),
            (200, "image/png", PNG)
        );
        assert_eq!(cache.as_deref(), Some("public, max-age=604800"));
        served.join().expect("the service");
        assert_eq!(*asked.lock().unwrap(), ["/stocks/BRK.B.png"]);
    }

    #[test]
    fn a_logo_the_service_does_not_give_is_404() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (base, asked, _served) = service(vec![
            ("404 Not Found", "text/plain", b""),
            ("503 Service Unavailable", "text/plain", b""),
            ("200 OK", "text/html", b"<html>"),
        ]);
        // The service's own 404 keeps its `Cache-Control`; a failure of the service does not.
        for (key, kept) in [
            ("stocks/NOPE", Some("public, max-age=604800".to_string())),
            ("stocks/DOWN", None),
            ("stocks/HTML", None),
        ] {
            let (reply, cache) =
                logo(&format!("logo/{key}"), &base, runtime.handle()).expect("a logo's path");
            assert_eq!((reply.status, cache), (404, kept), "{key}");
        }
        assert_eq!(asked.lock().unwrap().len(), 3);
        assert_eq!(cache("logo/stocks/NOPE", 404), "no-store");
    }

    #[test]
    fn an_empty_logo_url_asks_nothing_and_no_path_leaves_logo() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let mut env = Env::hold();
        env.set("TAJI_LOGO_URL", "");
        assert_eq!(logo_url(), "");
        let (off, _) =
            logo("logo/stocks/AAPL", &logo_url(), runtime.handle()).expect("a logo's path");
        assert_eq!(off.status, 404);
        env.unset("TAJI_LOGO_URL");
        assert_eq!(logo_url(), LOGO_URL);
        // One answer to give, so an ask that went out would be heard.
        let (base, asked, _served) = service(vec![("200 OK", "image/png", PNG)]);
        for escape in [
            "logo/../index.html",
            "logo/stocks/..%2f..%2findex.html",
            "logo/%2e%2e/main.js",
            "logo/stocks",
            "logo/stocks/aapl",
            "logo/stocks/A%23B",
        ] {
            let status = logo(escape, &base, runtime.handle())
                .map_or_else(|| page(escape).status, |(reply, _)| reply.status);
            assert_eq!(status, 404, "{escape}");
        }
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn hashed_assets_are_immutable_and_the_page_and_the_dev_loop_are_not_stored() {
        let mut env = Env::hold();
        env.unset("TAJI_UI_DIR");
        let immutable = "public, max-age=31536000, immutable";
        assert_eq!(cache("assets/index-BoedtPlR.js", 200), immutable);
        assert_eq!(
            cache("assets/geist-latin-wght-normal-BgDaEnEv.woff2", 200),
            immutable
        );
        assert_eq!(cache("", 200), "no-store");
        assert_eq!(cache("?n=abc", 200), "no-store");
        assert_eq!(cache("index.html", 200), "no-store");
        assert_eq!(cache("assets/nothing.js", 404), "no-store");
        let dir = bundle();
        env.set("TAJI_UI_DIR", dir.path());
        assert_eq!(cache("assets/index-BoedtPlR.js", 200), "no-store");
    }

    /// A `TAJI_UI_DIR` naming nothing is the dev's own mistake, not a fall
    /// through to the embedded bundle.
    #[test]
    fn a_ui_dir_that_names_nothing_is_404_and_501_whatever_is_embedded() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let dead = dir.path().join("never-built");
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", &dead);
        assert_eq!(page("").status, 404);
        let answered = Ui::new(7790).mint(b"{}", &tokens());
        assert_eq!(answered.status, 501);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json"),
            json!({ "error": "no_bundle", "reason": "this build holds no page" }),
        );

        // An empty directory opens — and answers 404 for the page it lacks.
        env.set("TAJI_UI_DIR", dir.path());
        assert_eq!(page("").status, 404);
        assert_eq!(Ui::new(7790).mint(b"{}", &tokens()).status, 200);
    }

    #[test]
    fn open_answers_a_url_and_gl_rides_the_query() {
        let dir = bundle();
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let ui = Ui::new(7790);
        let url = |body: &[u8]| {
            let answered = ui.mint(body, &tokens());
            crate::wire::answers::held(
                "POST",
                "/verb/ui/open",
                &String::from_utf8_lossy(body),
                &answered,
            );
            assert_eq!(answered.status, 200);
            serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json")["url"]
                .as_str()
                .expect("a url")
                .to_string()
        };
        let plain = url(b"{}");
        assert!(
            plain.starts_with("http://127.0.0.1:7790/app/?n="),
            "{plain}"
        );
        assert!(!plain.contains("gl=1"), "{plain}");
        crate::wire::answers::held("POST", "/verb/ui/sheet", "{}", &ui.sheet(b"{}", &tokens()));
        assert!(url(br#"{"gl":true}"#).ends_with("&gl=1"));
    }

    fn tokens() -> Tokens {
        Tokens::fixed("local", "agent", "page", "sheet")
    }

    #[test]
    fn a_nonce_buys_the_token_once_and_dies_at_sixty_seconds() {
        let (ui, tokens) = (Ui::new(7790), tokens());
        let minted = Instant::now();
        let nonce = ui.mint_at(Scope::Page, false, minted);

        let firsts = Cell::new(0);
        let first = || firsts.set(firsts.get() + 1);
        assert_eq!(ui.exchange_at(None, &tokens, minted, first).status, 401);
        assert_eq!(
            ui.exchange_at(Some("wrong"), &tokens, minted, first).status,
            401
        );
        assert_eq!(firsts.get(), 0, "a refused nonce is no page");

        assert_eq!(ui.clients().body, br#"{"clients":0}"#);
        let answered = ui.exchange_at(Some(&nonce), &tokens, minted, first);
        assert_eq!(answered.status, 200);
        assert_eq!(firsts.get(), 1);
        assert_eq!(ui.clients().body, br#"{"clients":1}"#);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json"),
            json!({ "token": "page" }),
        );
        // Single use.
        assert_eq!(
            ui.exchange_at(Some(&nonce), &tokens, minted, first).status,
            401
        );

        // And a second mint kills the first, which the clock would have too.
        let first_nonce = ui.mint_at(Scope::Page, false, minted);
        let second = ui.mint_at(Scope::Page, false, minted);
        assert_eq!(
            ui.exchange_at(Some(&first_nonce), &tokens, minted, first)
                .status,
            401
        );
        assert_eq!(
            ui.exchange_at(Some(&second), &tokens, minted + LIFE, first)
                .status,
            401,
        );
        assert_eq!(firsts.get(), 1);
    }

    #[test]
    fn only_the_runs_first_page_runs_the_first_hook() {
        let (ui, tokens) = (Ui::new(7790), tokens());
        let now = Instant::now();
        let firsts = Cell::new(0);
        for _ in 0..3 {
            let nonce = ui.mint_at(Scope::Page, false, now);
            let answered =
                ui.exchange_at(Some(&nonce), &tokens, now, || firsts.set(firsts.get() + 1));
            assert_eq!(answered.status, 200);
        }
        assert_eq!(firsts.get(), 1);
    }

    fn bought(ui: &Ui, url: &Reply, tokens: &Tokens) -> serde_json::Value {
        assert_eq!(url.status, 200);
        let url = serde_json::from_slice::<serde_json::Value>(&url.body).expect("json");
        let nonce = (url["url"].as_str().expect("a url"))
            .split_once("?n=")
            .expect("a nonce")
            .1
            .split('&')
            .next()
            .expect("a nonce")
            .to_string();
        let answered = ui.exchange(Some(&nonce), tokens, || {});
        let again = ui.exchange(Some(&nonce), tokens, || {});
        assert_eq!(again.status, 401, "single use");
        serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json")
    }

    #[test]
    fn a_keyed_open_buys_the_by_hand_token_once() {
        let dir = bundle();
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let (ui, tokens) = (Ui::new(7790), tokens());
        let url = ui.mint(br#"{"gl":true,"key":"test-window"}"#, &tokens);
        assert_eq!(bought(&ui, &url, &tokens), json!({ "token": "test-hand" }));
        assert_eq!(tokens.scope("test-hand"), Some((Scope::Page, true)));
        assert_eq!(ui.clients().body, br#"{"clients":1}"#);
    }

    /// A `wire-token` loop of plain opens cannot kill the keyed window's nonce.
    #[test]
    fn a_plain_mint_leaves_the_by_hand_nonce_live() {
        let (ui, tokens) = (Ui::new(7790), tokens());
        let now = Instant::now();
        let hand = ui.mint_at(Scope::Page, true, now);
        let plain = ui.mint_at(Scope::Page, false, now);
        let token = |nonce: &str| {
            let answered = ui.exchange_at(Some(nonce), &tokens, now, || {});
            assert_eq!(answered.status, 200);
            serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json")["token"]
                .clone()
        };
        assert_eq!(token(&hand), "test-hand");
        assert_eq!(ui.exchange_at(Some(&hand), &tokens, now, || {}).status, 401);
        assert_eq!(token(&plain), "page");
    }

    #[test]
    fn a_wrong_key_buys_the_plain_token() {
        let dir = bundle();
        let mut env = Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let (ui, tokens) = (Ui::new(7790), tokens());
        for body in [
            &br#"{"key":"test-windox"}"#[..],
            br#"{"key":"test-hand"}"#,
            b"{}",
        ] {
            let url = ui.mint(body, &tokens);
            assert_eq!(bought(&ui, &url, &tokens), json!({ "token": "page" }));
        }
        assert_eq!(
            ui.mint(br#"{"key":7}"#, &tokens).status,
            400,
            "a key is a string"
        );
        assert_eq!(tokens.scope("page"), Some((Scope::Page, false)));
        assert_eq!(tokens.scope("test-window"), None, "the key is no token");
    }

    /// A sheet's nonce is its own slot: minting or spending it leaves a page's
    /// pending, buys the sheet's token, and counts no page.
    #[test]
    fn a_sheet_nonce_leaves_the_page_nonce_pending() {
        let (ui, tokens) = (Ui::new(7790), tokens());
        let now = Instant::now();
        let page = ui.mint_at(Scope::Page, false, now);
        let sheet = ui.mint_at(Scope::Sheet, false, now);
        let firsts = Cell::new(0);
        let first = || firsts.set(firsts.get() + 1);
        let token = |answered: Reply| {
            assert_eq!(answered.status, 200);
            serde_json::from_slice::<serde_json::Value>(&answered.body).expect("json")["token"]
                .clone()
        };
        assert_eq!(
            token(ui.exchange_at(Some(&sheet), &tokens, now, first)),
            "sheet"
        );
        assert_eq!(
            (firsts.get(), ui.clients().body),
            (0, br#"{"clients":0}"#.to_vec())
        );
        assert_eq!(
            ui.exchange_at(Some(&sheet), &tokens, now, first).status,
            401
        );
        assert_eq!(
            token(ui.exchange_at(Some(&page), &tokens, now, first)),
            "page"
        );
        assert_eq!(
            (firsts.get(), ui.clients().body),
            (1, br#"{"clients":1}"#.to_vec())
        );
    }

    /// A test build never resolves the person's state dir: unset, it is a temp dir.
    #[test]
    fn a_test_build_resolves_the_state_dir_under_temp() {
        let mut env = Env::hold();
        env.unset("TAJI_STATE_DIR");
        let dir = taji_persist::state_dir();
        assert!(dir.starts_with(std::env::temp_dir()), "{dir:?}");
    }

    /// A test build never resolves the person's `~/.taji`: unset, it is a temp dir.
    #[test]
    fn a_test_build_resolves_the_taji_home_under_temp() {
        let mut env = Env::hold();
        env.unset("TAJI_HOME");
        let dir = crate::home::taji_home().expect("a home");
        assert!(dir.starts_with(std::env::temp_dir()), "{dir:?}");
    }
}
