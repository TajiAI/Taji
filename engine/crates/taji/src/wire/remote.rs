//! Remote Control: the arm that serves the phone's door ([`Control`], `GET
//! /read/remote` and `POST /verb/remote/{link,stop,unlink,forget,sign_out}`), and the pairing and
//! sign-in state that door hears: the one live pairing code, the passkey ceremonies
//! in flight, each paired device's passkey, the device tokens its
//! assertions mint and the sessions they carry. The user handle and the devices are kept in
//! `<state dir>/remote.json`, the rest in memory alone; all on kernel time
//! (`now`, epoch seconds, passed in); every passkey check is `webauthn-rs`'s.
//! [`route`] is the phone's door's tokenless posts over it.

use crate::wire::Code;
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_plugin::remote::{Reached, Remote as Arm};
use taji_plugin::report::{Failed, Report, Said};
use taji_trading::ModelEvent;
use taji_trading::awake::Awake;
use tokio::task::JoinHandle;
use webauthn_rs::prelude::{
    Credential, DiscoverableAuthentication, Passkey, PasskeyAuthentication, PasskeyRegistration,
    PublicKeyCredential, RegisterPublicKeyCredential, Url, Uuid, Webauthn, WebauthnBuilder,
    WebauthnError,
};

use super::channels::{CODE_LEN, letters};
use super::ws::{Stamper, token_ok};
use super::{Reply, Request, Wire, answers, no_node, now, random_hex, routes};

/// What the assertion against sleep says holds it while serving ([`Awake`]).
const AWAKE: &str = "Taji serves your phone";
const CODE_SECS: i64 = 600;
/// The library's default `timeout`, which the options carry.
const CEREMONY_SECS: i64 = 300;
const CEREMONIES: usize = 10_000;
const BY_HAND_SECS: i64 = 300;
const TOKEN_SECS: i64 = 86_400;
const AGENT_BYTES: usize = 256;

/// Why a pairing or sign-in is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A code that is not the live one.
    Code,
    /// The last code, lapsed or closed.
    Lapsed,
    /// No code is live.
    NoCode,
    /// No paired device holds the credential.
    Unknown,
    /// A failed ceremony: a bad credential, a spent, lapsed or other-origin
    /// ceremony, or a counter that did not rise.
    Passkey,
    /// An `x-taji-token` that is no paired device's, or a step-up for
    /// another device than the token's.
    Token,
    /// `remote.json` could not be written.
    Unsaved,
}

impl Refused {
    /// The refusal's `error`.
    pub fn wire(self) -> Code {
        match self {
            Refused::Code => Code::Code,
            Refused::Lapsed => Code::Lapsed,
            Refused::NoCode => Code::NoCode,
            Refused::Unknown => Code::Unknown,
            Refused::Passkey => Code::Passkey,
            Refused::Token => Code::Token,
            Refused::Unsaved => Code::Io,
        }
    }

    /// The refusal as the phone hears it: [`Refused::wire`] and its reason.
    pub fn reply(self) -> Reply {
        let code = self.wire();
        let reason = match self {
            Refused::Code => "the code is not the live one",
            Refused::Lapsed => "the code lapsed",
            Refused::NoCode => "no pairing code is live",
            Refused::Unknown => "no paired device holds this passkey",
            Refused::Passkey => "the passkey's check failed",
            Refused::Token => "x-taji-token is no paired device's",
            Refused::Unsaved => "Taji could not write remote.json; its log says why",
        };
        Reply::refusal(code, reason)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairOptions {
    code: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pairing {
    code: String,
    id: String,
    credential: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Challenging {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asserting {
    id: String,
    credential: Value,
    /// The page runs as a Home Screen app.
    #[serde(default)]
    app: bool,
}

/// The phone's door's tokenless posts (`remote/pair/options`, `remote/pair`,
/// `remote/challenge` and `/app/token`'s assertion), plus the machine-only
/// verbs no phone may ask (`remote/link`, `ui/quit`, `ui/pane_fault`,
/// `link/vault/{unlock_device,enroll_device}`, `plugins/budget` and
/// `plugins/live` but `on: false` on any token or none, whatever its window,
/// and on a device token
/// `plugins/enable` of a plugin `waits` says waits for your consent);
/// `None` for any other request. `device` is the device the request's token
/// is: its `remote/challenge` is a step-up on that device's passkey alone,
/// replacing that token, tokenless a discoverable sign-in. `caller` is where
/// the request came from, kept on the session a pairing or sign-in opens.
/// `opened` hears each session a pairing or a sign-in opens, never a step-up.
pub(super) fn route(
    request: &Request,
    remote: &Mutex<Remote>,
    device: Option<&str>,
    caller: &Caller,
    now: i64,
    waits: impl Fn(&str) -> bool,
    opened: impl FnOnce(Opened),
) -> Option<Reply> {
    if request.method != "POST" {
        return None;
    }
    let body = &request.body;
    let held = || remote.lock().expect("never poisoned");
    let begun = |(id, options): (String, Value)| json!({ "id": id, "publicKey": options });
    Some(match request.path.as_str() {
        "/verb/remote/pair/options" => answer(body, |asked: PairOptions| {
            (held().pair_options(&asked.code, &asked.name, now)).map(begun)
        }),
        "/verb/remote/pair" => answer(body, |asked: Pairing| {
            let (minted, new) = {
                let mut held = held();
                let minted = held.pair(&asked.code, &asked.id, &asked.credential, caller, now)?;
                let new = held.opened(&minted.token, true, caller);
                (minted, new)
            };
            if let Some(new) = new {
                opened(new);
            }
            Ok(minted)
        }),
        "/verb/remote/challenge" => answer(body, |_: Challenging| {
            (held().challenge(device.zip(request.token.as_deref()), now)).map(begun)
        }),
        routes::APP_TOKEN => answer(body, |asked: Asserting| {
            let (minted, new) = {
                let mut held = held();
                let signs_in = !held.steps_up(&asked.id);
                let minted = held.token(&asked.id, &asked.credential, asked.app, caller, now)?;
                let new = (signs_in)
                    .then(|| held.opened(&minted.token, false, caller))
                    .flatten();
                (minted, new)
            };
            if let Some(new) = new {
                opened(new);
            }
            Ok(minted)
        }),
        "/verb/remote/link" => Reply::refusal(
            Code::Hand,
            "a new phone pairs in Taji's window on your device",
        ),
        // Nothing on the phone starts Taji again.
        "/verb/ui/quit" => Reply::refusal(Code::Hand, "Taji quits on your device"),
        // The phone frames no written pane, so it has no pane's fault to report.
        "/verb/ui/pane_fault" => Reply::refusal(
            Code::Hand,
            "a written pane's fault is reported by Taji's window on your device",
        ),
        // Touch ID and Windows Hello prompt on this machine, not the phone.
        "/verb/link/vault/unlock_device" | "/verb/link/vault/enroll_device" => {
            Reply::refusal(Code::Hand, "the device unlock is at your computer")
        }
        // Consent to a plugin that runs from boot is given in Taji's own window alone.
        "/verb/plugins/enable"
            if device.is_some()
                && (serde_json::from_slice::<serde_json::Value>(body).ok())
                    .is_some_and(|asked| asked["id"].as_str().is_some_and(&waits)) =>
        {
            Reply::refusal(
                Code::Hand,
                "you consent to a plugin that runs from boot in Taji's window on your device",
            )
        }
        // W6: a plugin is opted in to trade live in Taji's own window alone; the phone may turn it off.
        "/verb/plugins/live"
            if (serde_json::from_slice::<serde_json::Value>(body).ok())
                .is_none_or(|asked| asked["on"] != serde_json::Value::Bool(false)) =>
        {
            Reply::refusal(
                Code::Hand,
                "a plugin is opted in to trade live in Taji's window on your device",
            )
        }
        "/verb/plugins/budget" => Reply::refusal(
            Code::Hand,
            "a plugin's data budget is set in Taji's window on your device",
        ),
        _ => return None,
    })
}

/// `body` read as `A` and answered by `act`: 200 its answer, else its refusal.
fn answer<A: serde::de::DeserializeOwned, T: Serialize>(
    body: &[u8],
    act: impl FnOnce(A) -> Result<T, Refused>,
) -> Reply {
    match answers::ask(body) {
        Ok(asked) => act(asked).map_or_else(Refused::reply, |answered| Reply::of(200, &answered)),
        Err(refusal) => refusal,
    }
}

/// `GET /read/remote` and `POST /verb/remote/{link,stop,unlink,forget,sign_out}`;
/// `None` for any other request. With no arm seated, each is 404 `no_node`.
/// `device` is the device the request's token is, on the phone's door.
/// Returns the answer and any extra head fields (`Clear-Site-Data` when a
/// phone signs out its own session).
pub(super) fn arm_route(
    control: Option<&Arc<Control>>,
    request: &Request,
    wire: &Arc<Wire>,
    device: Option<&str>,
) -> Option<(Reply, &'static str)> {
    let verb = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/read/remote") => "read",
        ("POST", path) => path
            .strip_prefix("/verb/remote/")
            .filter(|verb| matches!(*verb, "link" | "stop" | "unlink" | "forget" | "sign_out"))?,
        _ => return None,
    };
    let Some(control) = control else {
        return Some((no_node("remote"), ""));
    };
    // The phone's own token: its session is the `current` one.
    let asker = device.and(request.token.as_deref());
    Some(match verb {
        "read" => (control.read(asker), ""),
        "forget" => (
            match answers::ask::<RemoteForget>(&request.body) {
                Ok(asked) if device.is_some_and(|own| own != asked.device) => Reply::refusal(
                    Code::Hand,
                    "a phone forgets itself alone; another is forgotten in Taji's window",
                ),
                Ok(asked) => control.forget(&asked.device, asker),
                Err(refused) => refused,
            },
            "",
        ),
        "sign_out" => match answers::ask::<RemoteSignOut>(&request.body) {
            Ok(asked) => control.sign_out(&asked.session, device, asker),
            Err(refused) => (refused, ""),
        },
        verb => (
            match answers::ask::<answers::Nothing>(&request.body) {
                Ok(_) if verb == "link" => control.link(wire),
                Ok(_) if verb == "stop" => control
                    .halt()
                    .map_or_else(|refused| refused, |()| control.read(asker)),
                Ok(_) => control.unlink(asker),
                Err(refused) => refused,
            },
            "",
        ),
    })
}

/// `POST /verb/remote/forget`'s body.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoteForget {
    /// The phone's id, as `GET /read/remote` lists it.
    pub device: String,
}

/// `POST /verb/remote/sign_out`'s body.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoteSignOut {
    /// The session's id, as `GET /read/remote` lists it.
    pub session: String,
}

/// `GET /read/remote`: the arm and the phones paired through it; never a code.
#[derive(Serialize, JsonSchema)]
pub struct RemoteNode {
    pub state: RemoteState,
    /// The arm's name (`Tailscale`).
    pub via: &'static str,
    /// Why the arm last failed, its sentence or else its refusal word, or why
    /// `remote.json` does not read, which keeps it `off`; `null` once it links.
    pub error: Option<String>,
    /// The public host the phone opens, once linked.
    pub host: Option<String>,
    /// The account the arm signed in as, once linked.
    pub owner: Option<String>,
    /// UTC seconds the arm's sign-in lapses at, where it does.
    pub expires_utc: Option<i64>,
    /// A page the user opens to go on linking (a sign-in, a consent), while `linking`.
    pub open: Option<String>,
    pub devices: Vec<RemoteDevice>,
}

/// Where the arm stands: `unset` before any link, `linking`, `on` serving the
/// phone's door, `reconnecting` while the arm starts its serving again (the
/// door kept open, `error` why), `off` once its serving ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum RemoteState {
    #[default]
    Unset,
    Linking,
    Off,
    On,
    Reconnecting,
}

/// A session a pairing or a phone's passkey sign-in opened, as the events log names it.
pub struct Opened {
    /// The device's name, as its pairing named it.
    pub device: String,
    pub session: String,
    pub paired: bool,
    pub ip: Option<String>,
}

/// A phone a passkey paired.
#[derive(Serialize, JsonSchema)]
pub struct RemoteDevice {
    /// The kernel's id for it, 16 hex characters.
    pub id: String,
    /// The name the phone gave.
    pub name: String,
    /// UTC seconds it paired at.
    pub paired_utc: i64,
    /// UTC seconds of its passkey's last sign-in.
    pub seen_utc: i64,
    /// The passkey's BS flag: it also opens Taji from that account's other devices.
    pub synced: bool,
    /// Its open sessions, newest sign-in first.
    pub sessions: Vec<RemoteSession>,
}

/// One sign-in's chain of device tokens, each step-up's inheriting it; listed while one is live.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RemoteSession {
    /// The kernel's id for it, 16 hex characters; never a token.
    pub id: String,
    /// UTC seconds of the pairing or sign-in that opened it.
    pub signed_in_utc: i64,
    /// UTC seconds of its last request.
    pub seen_utc: i64,
    /// Its last request's source address, as the arm told it; `null` where it told none.
    pub ip: Option<String>,
    /// How its last request came; `null` where the arm told none.
    pub via: Option<RemoteVia>,
    /// It signed in from a Home Screen app, not a browser tab.
    pub app: bool,
    /// Its sign-in's `User-Agent`, at most 256 bytes; `null` where none was sent.
    pub agent: Option<String>,
    /// It is the session of the token this read came with, on the phone's door; on the window's, never.
    pub current: bool,
}

/// How a request reached the phone's door: over the internet (Funnel) or inside the tailnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum RemoteVia {
    Internet,
    Tailnet,
}

/// Where a request on the phone's door came from: the arm's `x-taji-source`
/// and `x-taji-via`, and its `User-Agent`.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    pub ip: Option<String>,
    pub via: Option<RemoteVia>,
    pub agent: Option<String>,
}

impl Caller {
    /// The header `name: value` into what it tells; any other header is nothing.
    pub(super) fn heard(&mut self, name: &str, value: &str) {
        if name.eq_ignore_ascii_case("x-taji-source") {
            self.ip = value
                .parse::<std::net::IpAddr>()
                .ok()
                .map(|ip| ip.to_string());
        } else if name.eq_ignore_ascii_case("x-taji-via") {
            self.via = match value {
                "internet" => Some(RemoteVia::Internet),
                "tailnet" => Some(RemoteVia::Tailnet),
                _ => None,
            };
        } else if name.eq_ignore_ascii_case("user-agent") {
            let mut end = value.len().min(AGENT_BYTES);
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            self.agent = Some(value[..end].to_string());
        }
    }
}

/// What `POST /verb/remote/link` answers, as `channels/link` does: the live
/// code, and the QR's URL carrying it in its fragment so no log holds it.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct RemotePairCode {
    /// The code a person types on the pairing page.
    pub pair: String,
    /// `https://<host>/app/#pair=<code>`, what the QR carries.
    pub hint: String,
}

/// The build's remote-access arm and what it serves: `link` joins its
/// network, then opens the phone's door on what it reached.
pub struct Control {
    arm: Arc<dyn Arm>,
    /// `<state dir>/remote.json`.
    file: PathBuf,
    /// The install's one user handle, kept in `file`, or why that did not
    /// read: then nothing links, and nothing is written over it.
    user: Result<Uuid, String>,
    runtime: tokio::runtime::Handle,
    changes: Stamper,
    held: Mutex<Standing>,
}

#[derive(Default)]
struct Standing {
    /// The host `file` names and its devices, until a door opens: on that host, with them.
    kept: Option<(String, Vec<Device>)>,
    /// `file` said serving at boot: [`Control::resume`] links again.
    serving: bool,
    state: RemoteState,
    error: Option<String>,
    open: Option<String>,
    /// The step the arm last said.
    at: Option<String>,
    reached: Option<Reached>,
    linking: Option<JoinHandle<()>>,
    run: Option<JoinHandle<()>>,
    /// The phone's door open on `reached.host`, while serving.
    door: Option<super::Stop>,
    /// The pairing a door on `reached.host` hears, kept between doors.
    remote: Option<Arc<Mutex<Remote>>>,
    /// The assertion against sleep, held while serving (macOS: `-s`, on AC).
    awake: Awake,
}

/// The row with nothing linked: `off` with why `remote.json` did not read,
/// where it did not.
fn at_rest(user: &Result<Uuid, String>) -> (RemoteState, Option<String>) {
    match user {
        Ok(_) => (RemoteState::Unset, None),
        Err(why) => (RemoteState::Off, Some(why.clone())),
    }
}

impl Control {
    /// What `<state>/remote.json` kept; an unreadable one leaves the row `off`,
    /// its `error` naming the file, until a boot reads it.
    pub fn new(
        arm: Arc<dyn Arm>,
        state: &Path,
        runtime: tokio::runtime::Handle,
        changes: Stamper,
    ) -> Arc<Self> {
        let file = state.join("remote.json");
        let (user, kept, serving) = match load(&file) {
            Ok(kept) => {
                let host = kept.host.map(|host| (host, kept.devices.into_owned()));
                (Ok(kept.user), host, kept.serving)
            }
            Err(e) => {
                let why =
                    format!("{e}: correct it, or move it away to pair again, then restart Taji");
                log::warn!("remote control is off: {why}");
                (Err(why), None, false)
            }
        };
        let (state, error) = at_rest(&user);
        let held = Standing {
            kept,
            serving,
            state,
            error,
            awake: if cfg!(test) {
                Awake::none(AWAKE, "-s")
            } else {
                Awake::new(AWAKE, "-s")
            },
            ..Standing::default()
        };
        Arc::new(Self {
            arm,
            file,
            user,
            runtime,
            changes,
            held: Mutex::new(held),
        })
    }

    /// At boot, once `wire` exists: if `file` said serving, the arm links in
    /// the background, mints no code, and the door opens on what it reaches,
    /// as [`Control::link`]'s does. A `remote/link` meanwhile supersedes it.
    /// An arm that asks to sign in ends it `signed_out`: nobody may be there to.
    pub(super) fn resume(self: &Arc<Self>, wire: &Arc<Wire>) {
        let mut held = self.held();
        if !std::mem::take(&mut held.serving) || held.kept.is_none() {
            return;
        }
        match loopback() {
            Ok((to, listener)) => {
                let asks = Arc::new(tokio::sync::Notify::new());
                let report = self.report(Some(asks.clone()));
                let (me, wire) = (self.clone(), wire.clone());
                // Spawned under `held`, so the task finds itself in `linking`.
                let task = self.runtime.spawn(async move {
                    let linked = tokio::select! {
                        linked = me.arm.link(to, &report) => linked,
                        () = asks.notified() => {
                            me.arm.stop().await;
                            Err(Failed::Word("signed_out".into()))
                        }
                    };
                    let mut held = me.held();
                    if !(held.linking.as_ref()).is_some_and(|task| task.id() == tokio::task::id()) {
                        return;
                    }
                    held.linking = None;
                    held.open = None;
                    // A failure is the row's `error`; no caller waits on it.
                    let _ = me.open(&mut held, &wire, listener, to, linked);
                    drop(held);
                    me.changed();
                });
                held.linking = Some(task);
                held.state = RemoteState::Linking;
            }
            Err(e) => {
                held.state = RemoteState::Off;
                held.error = Some(format!("a loopback port: {e}"));
            }
        }
        drop(held);
        self.changed();
    }

    #[cfg(all(test, unix))]
    pub(super) fn keep_awake_with(&self, program: &Path) {
        self.held().awake.set_program(program);
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Standing> {
        self.held.lock().expect("never poisoned")
    }

    fn changed(&self) {
        self.changes.send(ModelEvent::Changed {
            path: "remote".into(),
        });
    }

    fn read(&self, asker: Option<&str>) -> Reply {
        Reply::of(200, &self.node(asker))
    }

    /// What the remote form's flow reads: the node, and the two facts it never serves.
    pub fn standing(&self) -> crate::entitlements::flows::RemoteStanding {
        let paired = (self.held().remote.as_ref())
            .is_some_and(|remote| remote.lock().expect("never poisoned").paired());
        crate::entitlements::flows::RemoteStanding {
            node: super::to_wire(self.node(None)),
            said: self.held().at.clone(),
            paired,
        }
    }

    /// `asker` is the phone's own token, whose session is `current`.
    fn node(&self, asker: Option<&str>) -> RemoteNode {
        let held = self.held();
        let now = now();
        let listed = |devices: &[Device], remote: Option<&Remote>| {
            (devices.iter())
                .map(|d| RemoteDevice {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    paired_utc: d.paired_utc,
                    seen_utc: d.seen_utc,
                    synced: d.synced(),
                    sessions: remote.map_or_else(Vec::new, |r| r.sessions(&d.id, asker, now)),
                })
                .collect()
        };
        let devices = match (&held.remote, &held.kept) {
            (Some(remote), _) => {
                let remote = remote.lock().expect("never poisoned");
                listed(remote.devices(), Some(&remote))
            }
            // What `file` kept, until a door opens on its host.
            (None, Some((_, kept))) => listed(kept, None),
            _ => Vec::new(),
        };
        let reached = held.reached.as_ref();
        RemoteNode {
            state: held.state,
            via: self.arm.name(),
            error: held.error.clone(),
            host: reached.map(|r| r.host.clone()),
            owner: reached.map(|r| r.owner.clone()),
            expires_utc: reached.and_then(|r| r.expires_utc),
            open: held.open.clone(),
            devices,
        }
    }

    /// Serving: a new code at once. Else the arm links, any link in flight
    /// superseded (409 to its caller), on a fresh loopback port; once it
    /// reaches its host the phone's door opens there, the arm keeps serving,
    /// and a code is minted. Blocks the connection until then.
    pub(super) fn link(self: &Arc<Self>, wire: &Arc<Wire>) -> Reply {
        if let Err(why) = &self.user {
            return Reply::refusal(Code::Io, why);
        }
        let (rx, mine, listener, to) = loop {
            let stale = {
                let mut held = self.held();
                if matches!(held.state, RemoteState::On | RemoteState::Reconnecting)
                    && let Some(code) = code(&held)
                {
                    return code;
                }
                // Stopped, not failed: the arm's sign-in holds, so it serves again at once.
                if held.state == RemoteState::Off
                    && held.error.is_none()
                    && let Some(reached) = held.reached.clone()
                {
                    let reply = match loopback() {
                        Ok((to, listener)) => {
                            match self.open(&mut held, wire, listener, to, Ok(reached)) {
                                Ok(()) => code(&held).expect("the door just opened"),
                                Err((code, why)) => Reply::refusal(code, why),
                            }
                        }
                        Err(e) => Reply::refusal(Code::Io, format_args!("a loopback port: {e}")),
                    };
                    drop(held);
                    self.changed();
                    return reply;
                }
                match held.linking.take() {
                    Some(stale) => stale,
                    None => {
                        let (to, listener) = match loopback() {
                            Ok(bound) => bound,
                            Err(e) => {
                                return Reply::refusal(
                                    Code::Io,
                                    format_args!("a loopback port: {e}"),
                                );
                            }
                        };
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        let (arm, report) = (self.arm.clone(), self.report(None));
                        let task = self.runtime.spawn(async move {
                            let _ = tx.send(arm.link(to, &report).await);
                        });
                        let mine = task.id();
                        held.linking = Some(task);
                        held.state = RemoteState::Linking;
                        held.open = None;
                        break (rx, mine, listener, to);
                    }
                }
            };
            // Ended, dropped and stopped before the next spawns: one sidecar at a time.
            stale.abort();
            let _ = self.runtime.block_on(stale);
            self.runtime.block_on(self.arm.stop());
        };
        self.changed();
        let superseded = || {
            Reply::refusal(
                Code::Superseded,
                format_args!("Another link of {} took over.", self.arm.name()),
            )
        };
        let Ok(linked) = self.runtime.block_on(rx) else {
            return superseded();
        };
        let mut held = self.held();
        if !held.linking.as_ref().is_some_and(|task| task.id() == mine) {
            return superseded();
        }
        held.linking = None;
        held.open = None;
        let reply = match self.open(&mut held, wire, listener, to, linked) {
            Ok(()) => code(&held).expect("the door just opened"),
            Err((code, why)) => Reply::refusal(code, why),
        };
        drop(held);
        self.changed();
        reply
    }

    /// What the arm's link returned, into the row: on the host it reached
    /// the phone's door opens on `listener` and the arm keeps serving `to`;
    /// a failure leaves the row `off` with its sentence (`unset` if no host
    /// was ever reached), returned with its word.
    fn open(
        self: &Arc<Self>,
        held: &mut Standing,
        wire: &Arc<Wire>,
        listener: TcpListener,
        to: SocketAddr,
        linked: Result<Reached, Failed>,
    ) -> Result<(), (Code, String)> {
        let opened = (linked.map_err(told))
            .and_then(|reached| Ok((self.remote_on(held, &reached.host)?, reached)));
        let (remote, reached) = match opened {
            Ok(opened) => opened,
            Err((word, why)) => {
                held.state = if held.reached.is_some() || held.kept.is_some() {
                    RemoteState::Off
                } else {
                    RemoteState::Unset
                };
                held.error = Some(why.clone());
                return Err((word, why));
            }
        };
        // The old door first: the arm forwards to `to` alone now.
        drop(held.door.take());
        held.door = Some(wire.start_remote(listener, &reached.host, remote.clone()));
        held.remote = Some(remote);
        held.reached = Some(reached);
        held.run = Some(self.run(to));
        held.awake.set(true);
        held.state = RemoteState::On;
        held.error = None;
        Ok(())
    }

    /// The pairing a door on `host` hears, kept as serving: the open door's
    /// on the same host, else a new one holding what `file` kept for `host`
    /// (a passkey cannot move hosts: another host's devices go).
    fn remote_on(
        &self,
        held: &mut Standing,
        host: &str,
    ) -> Result<Arc<Mutex<Remote>>, (Code, String)> {
        let same = (held.reached.as_ref()).is_some_and(|was| was.host == host);
        let remote = match &held.remote {
            Some(remote) if same => remote.clone(),
            _ => {
                let user = self.user.clone().map_err(|why| (Code::Io, why))?;
                let remote = Remote::new(host, &this_computer(), user).map_err(|_| {
                    let why = format!(
                        "{} reached {host}, which no passkey can name",
                        self.arm.name()
                    );
                    (Code::Remote, why)
                })?;
                let devices = (held.kept.take())
                    .filter(|(kept, _)| kept == host)
                    .map(|(_, devices)| devices);
                Arc::new(Mutex::new(
                    remote.kept(self.file.clone(), devices.unwrap_or_default()),
                ))
            }
        };
        let saved = remote.lock().expect("never poisoned").serve(true);
        saved.map_err(|e| (Code::Io, format!("{}: {e}", self.file.display())))?;
        Ok(remote)
    }

    /// The arm serving `to` until it fails, which ends serving and leaves
    /// the row `off` with its sentence; `remote.json` still says serving, so
    /// a relaunch links again.
    fn run(self: &Arc<Self>, to: SocketAddr) -> JoinHandle<()> {
        let (me, report) = (self.clone(), self.report(None));
        self.runtime.spawn(async move {
            let (_, why) = told(me.arm.run(to, &report).await);
            {
                let mut held = me.held();
                if !(held.run.as_ref()).is_some_and(|run| run.id() == tokio::task::id()) {
                    return;
                }
                held.run = None;
                ended(&mut held);
                held.state = RemoteState::Off;
                held.error = Some(why);
            }
            me.changed();
        })
    }

    /// `remote/stop`: the arm's run and any link in flight end, the arm stops
    /// what they started and is waited on, serving ends, and a relaunch does
    /// not serve; the sign-in, host and phones are kept. On `unset` or `off`
    /// nothing changes.
    fn halt(self: &Arc<Self>) -> Result<(), Reply> {
        let tasks = {
            let mut held = self.held();
            if matches!(held.state, RemoteState::Unset | RemoteState::Off) {
                return Ok(());
            }
            [held.run.take(), held.linking.take()]
        };
        // Ended and dropped outside `held`, which a task ending would take.
        for task in tasks.into_iter().flatten() {
            task.abort();
            let _ = self.runtime.block_on(task);
        }
        self.runtime.block_on(self.arm.stop());
        let mut held = self.held();
        ended(&mut held);
        held.state = if held.reached.is_some() || held.kept.is_some() {
            RemoteState::Off
        } else {
            RemoteState::Unset
        };
        held.error = None;
        let saved = (held.remote.as_ref())
            .map(|remote| remote.lock().expect("never poisoned").serve(false));
        drop(held);
        self.changed();
        match saved {
            Some(Err(e)) => Err(Reply::refusal(
                Code::Io,
                format_args!("{}: {e}", self.file.display()),
            )),
            _ => Ok(()),
        }
    }

    /// `remote/unlink`: [`Control::halt`], then the arm signs out; the row
    /// is `unset`, its phones kept in `remote.json` for the same host.
    fn unlink(self: &Arc<Self>, asker: Option<&str>) -> Reply {
        if let Err(refused) = self.halt() {
            return refused;
        }
        let unlinked = self.runtime.block_on(self.arm.unlink());
        let mut held = self.held();
        let refused = match unlinked {
            Ok(()) => {
                held.reached = None;
                held.kept = (held.remote.take()).map(|remote| {
                    let remote = remote.lock().expect("never poisoned");
                    (remote.rp_id.clone(), remote.devices.clone())
                });
                (held.state, held.error) = at_rest(&self.user);
                None
            }
            Err(failed) => {
                let (word, why) = told(failed);
                held.error = Some(why.clone());
                Some(Reply::refusal(word, why))
            }
        };
        drop(held);
        self.changed();
        refused.unwrap_or_else(|| self.read(asker))
    }

    /// `remote/forget`: the phone and its tokens gone, and every connection
    /// its tokens opened closed; with no door's pairing, gone from what `file` kept.
    fn forget(self: &Arc<Self>, device: &str, asker: Option<&str>) -> Reply {
        let mut guard = self.held();
        let held = &mut *guard;
        let forgot = match (&held.remote, &mut held.kept) {
            (Some(remote), _) => {
                let mut remote = remote.lock().expect("never poisoned");
                if !remote.devices.iter().any(|d| d.id == device) {
                    return unknown_device();
                }
                remote.forget(device)
            }
            (None, Some((_, devices))) if devices.iter().any(|d| d.id == device) => {
                devices.retain(|d| d.id != device);
                load(&self.file).and_then(|kept| {
                    let devices = Cow::Borrowed(devices.as_slice());
                    keep(&self.file, &Kept { devices, ..kept })
                })
            }
            (None, _) => return unknown_device(),
        };
        if let Err(e) = forgot {
            return Reply::refusal(Code::Io, format_args!("{}: {e}", self.file.display()));
        }
        if let Some(door) = &held.door {
            door.close(Some(device));
        }
        drop(guard);
        self.changed();
        self.read(asker)
    }

    /// `remote/sign_out`: every token of the session refused; the door's
    /// sweep closes their connections. On the phone's door (`device`) a phone
    /// signs out its own sessions alone, and signing out its own session
    /// answers `Clear-Site-Data`.
    fn sign_out(
        &self,
        session: &str,
        device: Option<&str>,
        asker: Option<&str>,
    ) -> (Reply, &'static str) {
        let own = {
            let held = self.held();
            let Some(remote) = &held.remote else {
                return (unknown_session(), "");
            };
            let mut remote = remote.lock().expect("never poisoned");
            let now = now();
            let Some(of) = remote.live_session(session, now) else {
                return (unknown_session(), "");
            };
            if device.is_some_and(|own| own != of) {
                return (
                    Reply::refusal(
                        Code::Hand,
                        "a phone signs out its own sessions alone; another's is signed out in Taji's window",
                    ),
                    "",
                );
            }
            let own = asker
                .and_then(|token| remote.tokens.get(token))
                .is_some_and(|held| held.session == session);
            remote.sign_out(session, now);
            own
        };
        self.changed();
        let clear = if own {
            "Clear-Site-Data: \"cache\", \"cookies\", \"storage\"\r\n"
        } else {
            ""
        };
        (self.read(asker), clear)
    }

    /// What the arm says goes to the row: a page to open, dropped at its next
    /// step; with `asks`, the account step's page notifies it instead.
    fn report(self: &Arc<Self>, asks: Option<Arc<tokio::sync::Notify>>) -> Report {
        let me = self.clone();
        Report::new(move |said| {
            let moved = {
                let mut held = me.held();
                match said {
                    Said::Open(_)
                        if let Some(asks) = &asks
                            && held.at.as_deref() == Some("account") =>
                    {
                        asks.notify_one();
                        false
                    }
                    Said::Open(url) => {
                        held.open = Some(url);
                        true
                    }
                    // A new step's page comes with its own `Open`.
                    Said::At(step) => {
                        let moved = held.at.as_deref() != Some(step.as_str());
                        held.at = Some(step);
                        held.open.take().is_some() || moved
                    }
                    Said::Reconnecting(why)
                        if matches!(held.state, RemoteState::On | RemoteState::Reconnecting) =>
                    {
                        held.state = RemoteState::Reconnecting;
                        held.error = Some(why);
                        true
                    }
                    Said::Serving if held.state == RemoteState::Reconnecting => {
                        held.state = RemoteState::On;
                        held.error = None;
                        true
                    }
                    Said::Scan(_) | Said::Code(_) | Said::Reconnecting(_) | Said::Serving => false,
                }
            };
            if moved {
                me.changed();
            }
        })
    }
}

/// A new live code on the open door, as `remote/link` answers it.
fn code(held: &Standing) -> Option<Reply> {
    held.door.as_ref()?;
    let (remote, reached) = (held.remote.as_ref()?, held.reached.as_ref()?);
    let code = (remote.lock().expect("never poisoned")).mint(now());
    Some(Reply::of(
        200,
        &RemotePairCode {
            hint: format!("https://{}/app/#pair={code}", reached.host),
            pair: code,
        },
    ))
}

/// Serving ends: the phone's door and every connection on it close, the
/// computer may sleep, and the live code goes.
fn ended(held: &mut Standing) {
    drop(held.door.take());
    held.awake.set(false);
    if let Some(remote) = &held.remote {
        remote.lock().expect("never poisoned").code = None;
    }
}

fn unknown_device() -> Reply {
    Reply::refusal(Code::Device, "no paired phone has this id")
}

fn unknown_session() -> Reply {
    Reply::refusal(Code::Unknown, "no open session has this id")
}

/// A failure's refusal and its sentence; a word's sentence is its form's,
/// which the row does not hold yet, so the arm's word, as a channel's.
fn told(failed: Failed) -> (Code, String) {
    match failed {
        Failed::Word(why) | Failed::Refused(why) | Failed::Unreached(why) => (Code::Remote, why),
    }
}

/// A fresh loopback port, the arm's `to`.
fn loopback() -> io::Result<(SocketAddr, TcpListener)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok((listener.local_addr()?, listener))
}

/// `<state dir>/remote.json`: what a relaunch keeps.
#[derive(Serialize, Deserialize)]
struct Kept<'a> {
    /// The install's one user handle, made before the file is first written.
    user: Uuid,
    /// The RP id the devices paired on.
    host: Option<String>,
    /// A relaunch serves again.
    serving: bool,
    devices: Cow<'a, [Device]>,
}

/// The file at `path`, none being a new install's; one unreadable or
/// unparsable is an error naming it, never none, or every phone's Unlock
/// would delete its synced passkey.
fn load(path: &Path) -> io::Result<Kept<'static>> {
    let named =
        |kind, e: &dyn std::fmt::Display| io::Error::new(kind, format!("{}: {e}", path.display()));
    match std::fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| named(io::ErrorKind::InvalidData, &e))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // a per-install identity, like the device id
            #[allow(clippy::disallowed_methods)]
            let user = Uuid::new_v4();
            Ok(Kept {
                user,
                host: None,
                serving: false,
                devices: Cow::Owned(Vec::new()),
            })
        }
        Err(e) => Err(named(e.kind(), &e)),
    }
}

/// `kept` written whole to `file`, owner-only.
fn keep(file: &Path, kept: &Kept) -> io::Result<()> {
    taji_persist::write_owner_only(file, serde_json::to_string(kept)?.as_bytes())
}

/// This computer's name as its owner set it: macOS's Computer Name, else the host name.
fn this_computer() -> String {
    let mut asked = if cfg!(target_os = "macos") {
        let mut scutil = std::process::Command::new("scutil");
        scutil.args(["--get", "ComputerName"]);
        scutil
    } else {
        std::process::Command::new("hostname")
    };
    (asked.output().ok())
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "this computer".into())
}

/// What a pairing or an assertion buys the phone. No `Debug`: it holds the
/// token.
#[derive(Serialize, Deserialize)]
pub struct Minted {
    pub token: String,
    pub rp_id: String,
    /// The user handle, base64url.
    pub user_id: String,
    /// Every paired credential id, base64url, for `signalAllAcceptedCredentials`.
    pub accepted: Vec<String>,
    /// The session's frame key: the `key` its `/plugin/` loads carry.
    pub frames: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub paired_utc: i64,
    pub seen_utc: i64,
    pub passkey: Passkey,
}

impl Device {
    /// The passkey's BS flag: synced to the account's other devices.
    pub fn synced(&self) -> bool {
        Credential::from(self.passkey.clone()).backup_state
    }
}

struct PairCode {
    code: String,
    lapses: i64,
    closed: bool,
    /// A phone paired on it.
    paired: bool,
    /// Its one pairing ceremony, kept off the sign-ins' queue so no tokenless
    /// flood evicts it.
    pairing: Option<Enrolling>,
}

struct Enrolling {
    id: String,
    lapses: i64,
    /// The name the phone gave.
    name: String,
    state: PasskeyRegistration,
}

enum Kind {
    SignIn(DiscoverableAuthentication),
    /// That device's passkey alone, and the token it replaces.
    StepUp {
        device: String,
        replaces: String,
        state: PasskeyAuthentication,
    },
}

struct Ceremony {
    id: String,
    lapses: i64,
    kind: Kind,
}

struct Held {
    device: String,
    /// The session it carries: its sign-in's, or the token's it replaces.
    session: String,
    minted: i64,
    /// The token its step-up replaces, revoked at this one's first use.
    replaces: Option<String>,
}

/// A pairing's or sign-in's metadata, kept once for every token that carries it.
struct Session {
    device: String,
    signed_in_utc: i64,
    seen_utc: i64,
    ip: Option<String>,
    via: Option<RemoteVia>,
    app: bool,
    agent: Option<String>,
    frames: String,
}

/// One RP's pairing and sign-in: `host` its id, `https://<host>` its origin.
pub struct Remote {
    webauthn: Webauthn,
    rp_id: String,
    user: Uuid,
    user_name: String,
    code: Option<PairCode>,
    /// Oldest first.
    ceremonies: VecDeque<Ceremony>,
    /// Each device's one step-up, kept off the sign-ins' queue so no
    /// tokenless flood evicts it; a new one replaces it.
    step_ups: HashMap<String, Ceremony>,
    devices: Vec<Device>,
    tokens: HashMap<String, Held>,
    /// By id; each while a token carries it.
    sessions: HashMap<String, Session>,
    /// Where each change to what a relaunch keeps is written; none, nowhere.
    file: Option<PathBuf>,
    serving: bool,
}

impl Remote {
    /// `user` is the install's one user handle, `device` this Mac's name.
    pub fn new(host: &str, device: &str, user: Uuid) -> Result<Remote, WebauthnError> {
        let origin =
            Url::parse(&format!("https://{host}")).map_err(|_| WebauthnError::Configuration)?;
        let webauthn = WebauthnBuilder::new(host, &origin)?
            .rp_name("Taji")
            .timeout(Duration::from_secs(CEREMONY_SECS as u64))
            .build()?;
        Ok(Remote {
            webauthn,
            rp_id: host.into(),
            user,
            user_name: format!("Taji on {device}"),
            code: None,
            ceremonies: VecDeque::new(),
            step_ups: HashMap::new(),
            devices: Vec::new(),
            tokens: HashMap::new(),
            sessions: HashMap::new(),
            file: None,
            serving: false,
        })
    }

    /// Holding `devices`, kept in `file` from its next change on.
    pub(crate) fn kept(mut self, file: PathBuf, devices: Vec<Device>) -> Remote {
        self.devices = devices;
        self.file = Some(file);
        self
    }

    /// Whether a relaunch serves again; kept at once.
    pub(crate) fn serve(&mut self, serving: bool) -> io::Result<()> {
        self.serving = serving;
        self.save()
    }

    /// The file rewritten whole, as [`keep`] writes it.
    fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let kept = Kept {
            user: self.user,
            host: Some(self.rp_id.clone()),
            serving: self.serving,
            devices: Cow::Borrowed(&self.devices),
        };
        keep(file, &kept)
    }

    /// [`Remote::save`] as a pairing or a sign-in answers it.
    fn saved(&self) -> Result<(), Refused> {
        self.save().map_err(|e| {
            log::error!("remote.json: {e}");
            Refused::Unsaved
        })
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// A phone paired on the live code; with none minted, any phone paired.
    pub fn paired(&self) -> bool {
        (self.code.as_ref()).map_or(!self.devices.is_empty(), |code| code.paired)
    }

    /// The one live code, replacing any other.
    pub fn mint(&mut self, now: i64) -> String {
        let code = letters(CODE_LEN);
        self.code = Some(PairCode {
            code: code.clone(),
            lapses: now + CODE_SECS,
            closed: false,
            paired: false,
            pairing: None,
        });
        code
    }

    pub fn close(&mut self) {
        if let Some(code) = &mut self.code {
            code.closed = true;
        }
    }

    // No try count: one would let anyone spend a live code by guessing wrong (8 of 25 letters; the sidecar caps
    // each source's posts).
    fn check(&self, code: &str, now: i64) -> Result<(), Refused> {
        let Some(held) = &self.code else {
            return Err(Refused::NoCode);
        };
        let live = !held.closed && now < held.lapses;
        match (live, token_ok(code, &held.code)) {
            (true, true) => Ok(()),
            (true, false) => Err(Refused::Code),
            (false, true) => Err(Refused::Lapsed),
            (false, false) => Err(Refused::NoCode),
        }
    }

    /// The creation options' `publicKey`, asking for a platform passkey the
    /// phone keeps (the library asks for neither) that no paired one repeats.
    pub fn pair_options(
        &mut self,
        code: &str,
        name: &str,
        now: i64,
    ) -> Result<(String, Value), Refused> {
        self.check(code, now)?;
        let exclude = self
            .devices
            .iter()
            .map(|d| d.passkey.cred_id().clone())
            .collect();
        let (options, state) = self
            .webauthn
            .start_passkey_registration(self.user, &self.user_name, &self.user_name, Some(exclude))
            .map_err(|_| Refused::Passkey)?;
        let mut options = serde_json::to_value(options.public_key).map_err(|_| Refused::Passkey)?;
        let selection = &mut options["authenticatorSelection"];
        selection["authenticatorAttachment"] = "platform".into();
        selection["residentKey"] = "required".into();
        selection["requireResidentKey"] = true.into();
        let id = random_hex();
        let held = self.code.as_mut().ok_or(Refused::NoCode)?;
        held.pairing = Some(Enrolling {
            id: id.clone(),
            lapses: now + CEREMONY_SECS,
            name: name.into(),
            state,
        });
        Ok((id, options))
    }

    /// Keeps the device and closes the code; its token opens a session.
    pub fn pair(
        &mut self,
        code: &str,
        ceremony: &str,
        credential: &Value,
        caller: &Caller,
        now: i64,
    ) -> Result<Minted, Refused> {
        self.check(code, now)?;
        let held = self.code.as_mut().ok_or(Refused::NoCode)?;
        let Some(Enrolling { name, state, .. }) = held
            .pairing
            .take_if(|p| p.id == ceremony)
            .filter(|p| now < p.lapses)
        else {
            return Err(Refused::Passkey);
        };
        let credential: RegisterPublicKeyCredential =
            serde_json::from_value(credential.clone()).map_err(|_| Refused::Passkey)?;
        let passkey = self
            .webauthn
            .finish_passkey_registration(&credential, &state)
            .map_err(|_| Refused::Passkey)?;
        // The library leaves a credential id held by another device to the caller.
        if self
            .devices
            .iter()
            .any(|d| d.passkey.cred_id() == passkey.cred_id())
        {
            return Err(Refused::Passkey);
        }
        let device = random_hex()[..16].to_string();
        self.devices.push(Device {
            id: device.clone(),
            name,
            paired_utc: now,
            seen_utc: now,
            passkey,
        });
        held.paired = true;
        self.close();
        self.saved()?;
        let session = self.open(&device, false, caller, now);
        Ok(self.minted(device, session, None, now))
    }

    /// The request options' `publicKey`: a discoverable sign-in, its
    /// `mediation: "conditional"` dropped for a button, or, for the request
    /// token's device and the token, a step-up on its passkey alone that
    /// replaces the token.
    pub fn challenge(
        &mut self,
        by: Option<(&str, &str)>,
        now: i64,
    ) -> Result<(String, Value), Refused> {
        let Some((id, replaces)) = by else {
            let (options, state) = self
                .webauthn
                .start_discoverable_authentication()
                .map_err(|_| Refused::Passkey)?;
            let options = serde_json::to_value(options.public_key).map_err(|_| Refused::Passkey)?;
            return Ok((self.begin(Kind::SignIn(state), now), options));
        };
        let held = (self.devices.iter())
            .find(|d| d.id == id)
            .ok_or(Refused::Unknown)?;
        let (options, state) = self
            .webauthn
            .start_passkey_authentication(std::slice::from_ref(&held.passkey))
            .map_err(|_| Refused::Passkey)?;
        let options = serde_json::to_value(options.public_key).map_err(|_| Refused::Passkey)?;
        let ceremony = random_hex();
        self.step_ups.insert(
            id.into(),
            Ceremony {
                id: ceremony.clone(),
                lapses: now + CEREMONY_SECS,
                kind: Kind::StepUp {
                    device: id.into(),
                    replaces: replaces.into(),
                    state,
                },
            },
        );
        Ok((ceremony, options))
    }

    /// A device token for an assertion on `ceremony`: a sign-in's opens a
    /// session (`app` and `caller` kept on it), a step-up's carries the
    /// replaced token's and revokes that token at its first use
    /// ([`Remote::hear`]), so a page that has yet to hold it keeps the old.
    pub fn token(
        &mut self,
        ceremony: &str,
        credential: &Value,
        app: bool,
        caller: &Caller,
        now: i64,
    ) -> Result<Minted, Refused> {
        let kind = self.spend(ceremony, now).ok_or(Refused::Passkey)?;
        let credential: PublicKeyCredential =
            serde_json::from_value(credential.clone()).map_err(|_| Refused::Passkey)?;
        let at = |devices: &[Device], id: &[u8]| {
            devices
                .iter()
                .position(|d| d.passkey.cred_id().as_slice() == id)
                .ok_or(Refused::Unknown)
        };
        let (i, result, replaces) = match kind {
            Kind::SignIn(state) => {
                let (user, id) = self
                    .webauthn
                    .identify_discoverable_authentication(&credential)
                    .map_err(|_| Refused::Passkey)?;
                if user != self.user {
                    return Err(Refused::Unknown);
                }
                let i = at(&self.devices, id)?;
                let result = self.webauthn.finish_discoverable_authentication_v2(
                    &credential,
                    state,
                    &self.devices[i].passkey,
                );
                (i, result, None)
            }
            Kind::StepUp {
                device,
                replaces,
                state,
            } => {
                // Signed out, forgotten or lapsed since the step-up began.
                if self.device_of(&replaces, now).is_none() {
                    return Err(Refused::Token);
                }
                let i = at(&self.devices, credential.get_credential_id())?;
                if self.devices[i].id != device {
                    return Err(Refused::Passkey);
                }
                (
                    i,
                    self.webauthn
                        .finish_passkey_authentication(&credential, &state),
                    Some(replaces),
                )
            }
        };
        let result = result.map_err(|_| Refused::Passkey)?;
        let held = &mut self.devices[i];
        held.passkey.update_credential(&result);
        held.seen_utc = now;
        let device = held.id.clone();
        self.saved()?;
        let session = match (replaces.as_ref()).and_then(|token| self.tokens.get(token)) {
            Some(replaced) => replaced.session.clone(),
            None => self.open(&device, app, caller, now),
        };
        Ok(self.minted(device, session, replaces, now))
    }

    /// The device a token is, and whether it acts by hand: within 300 s of
    /// the assertion that minted it; none a day after it.
    pub fn device_of(&self, token: &str, now: i64) -> Option<(String, bool)> {
        (self.tokens.get(token))
            .filter(|held| now < held.minted + TOKEN_SECS)
            .map(|held| (held.device.clone(), now < held.minted + BY_HAND_SECS))
    }

    /// [`Remote::device_of`] as the phone's door hears `token` from
    /// `caller`: its session seen now from there, and its first use revokes
    /// the token its step-up replaces.
    pub fn hear(&mut self, token: &str, caller: &Caller, now: i64) -> Option<(String, bool)> {
        let heard = self.device_of(token, now)?;
        let held = self.tokens.get_mut(token)?;
        if let Some(replaced) = held.replaces.take() {
            self.tokens.remove(&replaced);
        }
        if let Some(session) = self.sessions.get_mut(&self.tokens[token].session) {
            session.seen_utc = now;
            session.ip.clone_from(&caller.ip);
            session.via = caller.via;
        }
        Some(heard)
    }

    /// `device`'s sessions a live token carries, newest sign-in first;
    /// `current` the one `asker` carries.
    pub fn sessions(&self, device: &str, asker: Option<&str>, now: i64) -> Vec<RemoteSession> {
        let current = asker
            .and_then(|token| self.tokens.get(token))
            .map(|held| &held.session);
        let mut listed: Vec<RemoteSession> = (self.sessions.iter())
            .filter(|(id, session)| {
                session.device == device && self.live_session(id, now).is_some()
            })
            .map(|(id, session)| RemoteSession {
                id: id.clone(),
                signed_in_utc: session.signed_in_utc,
                seen_utc: session.seen_utc,
                ip: session.ip.clone(),
                via: session.via,
                app: session.app,
                agent: session.agent.clone(),
                current: current == Some(id),
            })
            .collect();
        listed.sort_by(|a, b| (b.signed_in_utc, &b.id).cmp(&(a.signed_in_utc, &a.id)));
        listed
    }

    /// The device of `session`, while a live token carries it.
    fn live_session(&self, session: &str, now: i64) -> Option<&str> {
        (self.tokens.values())
            .find(|held| held.session == session && now < held.minted + TOKEN_SECS)
            .map(|held| held.device.as_str())
    }

    /// Whether `key` is a live session's frame key.
    pub fn frames(&self, key: &str, now: i64) -> bool {
        // Every session compared to its last byte: no early exit times a guess.
        (self.sessions.iter()).fold(false, |found, (id, session)| {
            let same = session.frames.len() == key.len()
                && (session.frames.bytes().zip(key.bytes())).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
            found | (same && self.live_session(id, now).is_some())
        })
    }

    /// Every token of `session` refused; whether it was open.
    pub fn sign_out(&mut self, session: &str, now: i64) -> bool {
        let open = self.live_session(session, now).is_some();
        self.tokens.retain(|_, held| held.session != session);
        self.sessions.remove(session);
        open
    }

    /// Every token minted `secs` earlier than it was.
    #[cfg(test)]
    pub(crate) fn age(&mut self, secs: i64) {
        for held in self.tokens.values_mut() {
            held.minted -= secs;
        }
    }

    pub fn forget(&mut self, device: &str) -> io::Result<()> {
        self.devices.retain(|d| d.id != device);
        self.tokens.retain(|_, held| held.device != device);
        self.sessions.retain(|_, session| session.device != device);
        self.step_ups.remove(device);
        self.save()
    }

    fn begin(&mut self, kind: Kind, now: i64) -> String {
        if self.ceremonies.len() == CEREMONIES {
            self.ceremonies.pop_front();
        }
        let id = random_hex();
        self.ceremonies.push_back(Ceremony {
            id: id.clone(),
            lapses: now + CEREMONY_SECS,
            kind,
        });
        id
    }

    /// The ceremony, gone whether or not it is still live.
    /// Whether `ceremony` is a step-up's, which keeps its session.
    fn steps_up(&self, ceremony: &str) -> bool {
        self.step_ups.values().any(|c| c.id == ceremony)
    }

    fn spend(&mut self, id: &str, now: i64) -> Option<Kind> {
        let stepping = (self.step_ups.iter())
            .find(|(_, c)| c.id == id)
            .map(|(device, _)| device.clone());
        let ceremony = match stepping {
            Some(device) => self.step_ups.remove(&device)?,
            None => {
                let i = self.ceremonies.iter().position(|c| c.id == id)?;
                self.ceremonies.remove(i)?
            }
        };
        (now < ceremony.lapses).then_some(ceremony.kind)
    }

    /// A new session's id, opened on `device` now from `caller`.
    fn open(&mut self, device: &str, app: bool, caller: &Caller, now: i64) -> String {
        let id = random_hex()[..16].to_string();
        self.sessions.insert(
            id.clone(),
            Session {
                device: device.into(),
                signed_in_utc: now,
                seen_utc: now,
                ip: caller.ip.clone(),
                via: caller.via,
                app,
                agent: caller.agent.clone(),
                frames: random_hex(),
            },
        );
        id
    }

    /// The session `token` is in, as [`Opened`].
    fn opened(&self, token: &str, paired: bool, caller: &Caller) -> Option<Opened> {
        let held = self.tokens.get(token)?;
        let phone = self.devices.iter().find(|one| one.id == held.device)?;
        Some(Opened {
            device: phone.name.clone(),
            session: held.session.clone(),
            paired,
            ip: caller.ip.clone(),
        })
    }

    fn minted(
        &mut self,
        device: String,
        session: String,
        replaces: Option<String>,
        now: i64,
    ) -> Minted {
        let token = random_hex();
        self.tokens.insert(
            token.clone(),
            Held {
                device,
                session,
                minted: now,
                replaces,
            },
        );
        self.tokens.retain(|_, held| now < held.minted + TOKEN_SECS);
        let tokens = &self.tokens;
        self.sessions
            .retain(|id, _| tokens.values().any(|held| held.session == *id));
        let frames = self.sessions[&tokens[&token].session].frames.clone();
        Minted {
            token,
            rp_id: self.rp_id.clone(),
            user_id: B64URL.encode(self.user.as_bytes()),
            accepted: self
                .devices
                .iter()
                .map(|d| B64URL.encode(d.passkey.cred_id()))
                .collect(),
            frames,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;
    use webauthn_authenticator_rs::WebauthnAuthenticator;
    use webauthn_authenticator_rs::prelude::{CreationChallengeResponse, RequestChallengeResponse};
    use webauthn_authenticator_rs::softpasskey::SoftPasskey;

    use super::*;

    pub(crate) const HOST: &str = "taji.tail-test.ts.net";
    const T0: i64 = 1_800_000_000;
    /// A request that told nothing of where it came from.
    const NOWHERE: Caller = Caller {
        ip: None,
        via: None,
        agent: None,
    };

    pub(crate) fn origin() -> Url {
        Url::parse(&format!("https://{HOST}")).unwrap()
    }

    fn remote() -> Remote {
        Remote::new(HOST, "Mac", taji_types::ids::mint("user")).unwrap()
    }

    /// `SoftPasskey::new(true)` claims user verification; it makes neither a
    /// platform nor a resident credential (its `perform_register` refuses
    /// both), so the options it is handed ask for neither.
    pub(crate) fn create(soft: &mut SoftPasskey, mut options: Value) -> Value {
        let selection = &mut options["authenticatorSelection"];
        selection
            .as_object_mut()
            .unwrap()
            .remove("authenticatorAttachment");
        selection["residentKey"] = "discouraged".into();
        selection["requireResidentKey"] = false.into();
        let options: CreationChallengeResponse =
            serde_json::from_value(json!({ "publicKey": options })).unwrap();
        serde_json::to_value(soft.do_registration(origin(), options).unwrap()).unwrap()
    }

    /// SoftPasskey cannot discover a credential (it signs only one
    /// `allowCredentials` names) and returns no user handle, so a
    /// discoverable request gets the browser's pick and the handle a resident
    /// passkey returns; neither is signed. `paired` is `soft`'s pairing,
    /// whose credential is the last `accepted`.
    pub(crate) fn get(
        soft: &mut SoftPasskey,
        mut options: Value,
        at: Url,
        paired: &Minted,
    ) -> Value {
        let discoverable = options["allowCredentials"].as_array().unwrap().is_empty();
        if discoverable {
            options["allowCredentials"] =
                json!([{ "type": "public-key", "id": paired.accepted.last() }]);
        }
        let options: RequestChallengeResponse =
            serde_json::from_value(json!({ "publicKey": options })).unwrap();
        let mut assertion =
            serde_json::to_value(soft.do_authentication(at, options).unwrap()).unwrap();
        if discoverable {
            assertion["response"]["userHandle"] = paired.user_id.clone().into();
        }
        assertion
    }

    pub(crate) fn paired(remote: &mut Remote, soft: &mut SoftPasskey, now: i64) -> Minted {
        let code = remote.mint(now);
        let (id, options) = remote.pair_options(&code, "iPhone", now).unwrap();
        let credential = create(soft, options);
        remote.pair(&code, &id, &credential, &NOWHERE, now).unwrap()
    }

    fn sign_in(
        remote: &mut Remote,
        soft: &mut SoftPasskey,
        paired: &Minted,
        now: i64,
    ) -> Result<Minted, Refused> {
        let (id, options) = remote.challenge(None, now).unwrap();
        let assertion = get(soft, options, origin(), paired);
        remote.token(&id, &assertion, false, &NOWHERE, now)
    }

    #[test]
    fn only_a_passkey_buys_a_token_remotely() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let code = remote.mint(T0);
        let (id, options) = remote.pair_options(&code, "iPhone", T0).unwrap();
        assert_eq!(options["rp"]["id"], HOST);
        assert_eq!(options["rp"]["name"], "Taji");
        assert_eq!(options["user"]["displayName"], "Taji on Mac");
        let selection = &options["authenticatorSelection"];
        assert_eq!(selection["authenticatorAttachment"], "platform");
        assert_eq!(selection["residentKey"], "required");
        assert_eq!(selection["requireResidentKey"], true);
        assert_eq!(selection["userVerification"], "required");

        let credential = create(&mut soft, options);
        assert!(!remote.paired());
        let first = remote.pair(&code, &id, &credential, &NOWHERE, T0).unwrap();
        assert!(remote.paired());
        assert_eq!(first.rp_id, HOST);
        assert_eq!(first.accepted, [credential["id"].as_str().unwrap()]);
        assert_eq!(
            remote.pair_options(&code, "iPhone", T0),
            Err(Refused::Lapsed),
            "the pair closed the code"
        );
        let device = &remote.devices()[0];
        assert_eq!(
            (device.name.as_str(), device.paired_utc, device.synced()),
            ("iPhone", T0, false)
        );
        let device = device.id.clone();
        assert_eq!(
            remote.device_of(&first.token, T0),
            Some((device.clone(), true))
        );

        let again = remote.mint(T0);
        assert!(!remote.paired(), "a new code waits on a second phone");
        let (_, options) = remote.pair_options(&again, "iPhone", T0).unwrap();
        assert_eq!(options["excludeCredentials"][0]["id"], first.accepted[0]);

        let (id, options) = remote.challenge(None, T0 + 10).unwrap();
        assert_eq!(options["allowCredentials"], json!([]));
        assert_eq!(options.get("mediation"), None);
        let assertion = get(&mut soft, options, origin(), &first);
        let mut forged = assertion.clone();
        forged["response"]["signature"] = first.user_id.clone().into();
        assert_eq!(
            remote.token(&id, &forged, false, &NOWHERE, T0 + 10).err(),
            Some(Refused::Passkey)
        );

        let signed = sign_in(&mut remote, &mut soft, &first, T0 + 20).unwrap();
        assert_ne!(signed.token, first.token);
        assert_eq!(
            remote.device_of(&signed.token, T0 + 20),
            Some((device.clone(), true))
        );
        assert_eq!(remote.devices()[0].seen_utc, T0 + 20);
        assert_eq!(remote.device_of("0".repeat(64).as_str(), T0 + 20), None);
    }

    #[test]
    fn a_ceremony_is_spent_once_and_lapses_in_300s() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);

        let (id, options) = remote.challenge(None, T0).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        assert!(remote.token(&id, &assertion, false, &NOWHERE, T0).is_ok());
        assert_eq!(
            remote.token(&id, &assertion, false, &NOWHERE, T0).err(),
            Some(Refused::Passkey)
        );

        let (id, options) = remote.challenge(None, T0).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        assert_eq!(
            remote
                .token(&id, &assertion, false, &NOWHERE, T0 + 300)
                .err(),
            Some(Refused::Passkey)
        );
        assert_eq!(
            remote
                .token(&id, &assertion, false, &NOWHERE, T0 + 299)
                .err(),
            Some(Refused::Passkey),
            "spent on refusal"
        );

        let (id, options) = remote.challenge(None, T0).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        assert!(
            remote
                .token(&id, &assertion, false, &NOWHERE, T0 + 299)
                .is_ok()
        );

        let (oldest, options) = remote.challenge(None, T0).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        for _ in 0..CEREMONIES {
            remote.challenge(None, T0).unwrap();
        }
        assert_eq!(
            remote.token(&oldest, &assertion, false, &NOWHERE, T0).err(),
            Some(Refused::Passkey),
            "evicted"
        );
    }

    #[test]
    fn no_flood_of_sign_ins_evicts_the_pairing() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let code = remote.mint(T0);
        let (id, options) = remote.pair_options(&code, "iPhone", T0).unwrap();
        for _ in 0..CEREMONIES {
            remote.challenge(None, T0).unwrap();
        }
        let credential = create(&mut soft, options);
        assert!(
            remote
                .pair(&code, &id, &credential, &NOWHERE, T0 + 299)
                .is_ok()
        );
    }

    #[test]
    fn no_flood_of_sign_ins_evicts_a_step_up() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices[0].id.clone();
        let (id, options) = remote
            .challenge(Some((&device, &paired.token)), T0)
            .unwrap();
        for _ in 0..CEREMONIES {
            remote.challenge(None, T0).unwrap();
        }
        let assertion = get(&mut soft, options, origin(), &paired);
        assert!(
            remote
                .token(&id, &assertion, false, &NOWHERE, T0 + 299)
                .is_ok()
        );
    }

    #[test]
    fn an_assertion_for_another_origin_is_refused() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        // A browser signs for a subdomain under the RP id; only `https://<host>` is the page.
        let (id, options) = remote.challenge(None, T0).unwrap();
        let elsewhere = Url::parse(&format!("https://phish.{HOST}")).unwrap();
        let assertion = get(&mut soft, options, elsewhere, &paired);
        assert_eq!(
            remote.token(&id, &assertion, false, &NOWHERE, T0).err(),
            Some(Refused::Passkey)
        );
        assert!(sign_in(&mut remote, &mut soft, &paired, T0).is_ok());
    }

    #[test]
    fn a_code_lapses_after_ten_minutes() {
        let mut remote = remote();
        let code = remote.mint(T0);
        assert_eq!(code.len(), CODE_LEN);
        assert!(code.bytes().all(|b| b.is_ascii_lowercase() && b != b'l'));
        assert!(remote.pair_options(&code, "iPhone", T0 + 599).is_ok());
        assert_eq!(
            remote.pair_options(&code, "iPhone", T0 + 600),
            Err(Refused::Lapsed)
        );

        let code = remote.mint(T0);
        remote.close();
        assert_eq!(
            remote.pair_options(&code, "iPhone", T0),
            Err(Refused::Lapsed)
        );

        let old = remote.mint(T0);
        let new = remote.mint(T0);
        assert_eq!(
            remote.pair_options(&old, "iPhone", T0),
            Err(Refused::Code),
            "a new mint replaces the old"
        );
        assert!(remote.pair_options(&new, "iPhone", T0).is_ok());
    }

    #[test]
    fn a_wrong_code_is_401_and_no_code_404() {
        let mut remote = remote();
        assert_eq!(
            remote.pair_options("abcdefgh", "iPhone", T0),
            Err(Refused::NoCode)
        );
        assert_eq!(Refused::NoCode.wire(), Code::NoCode);
        let code = remote.mint(T0);
        let wrong = if code == "abcdefgh" {
            "abcdefgk"
        } else {
            "abcdefgh"
        };
        assert_eq!(remote.pair_options(wrong, "iPhone", T0), Err(Refused::Code));
        assert_eq!(
            remote.pair_options(&code[..CODE_LEN - 1], "iPhone", T0),
            Err(Refused::Code)
        );
        assert_eq!(
            remote.pair_options(&format!("{code}a"), "iPhone", T0),
            Err(Refused::Code)
        );
        let mut flipped = code.clone().into_bytes();
        flipped[CODE_LEN - 1] = if flipped[CODE_LEN - 1] == b'a' {
            b'b'
        } else {
            b'a'
        };
        assert_eq!(
            remote.pair_options(std::str::from_utf8(&flipped).unwrap(), "iPhone", T0),
            Err(Refused::Code)
        );
        assert_eq!(Refused::Code.wire(), Code::Code);
        assert_eq!(Refused::Lapsed.wire().status(), 410);

        let mut soft = SoftPasskey::new(true);
        let (id, options) = remote.pair_options(&code, "iPhone", T0).unwrap();
        let credential = create(&mut soft, options);
        assert_eq!(
            remote.pair(wrong, &id, &credential, &NOWHERE, T0).err(),
            Some(Refused::Code)
        );
        assert!(remote.pair(&code, &id, &credential, &NOWHERE, T0).is_ok());
        assert_eq!(
            remote.pair_options(wrong, "iPhone", T0),
            Err(Refused::NoCode),
            "none live once paired"
        );
    }

    #[test]
    fn a_device_token_is_by_hand_for_300s() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        assert_eq!(
            remote.device_of(&paired.token, T0 + 299),
            Some((device.clone(), true))
        );
        assert_eq!(
            remote.device_of(&paired.token, T0 + 300),
            Some((device.clone(), false))
        );

        let by = Some((device.as_str(), paired.token.as_str()));
        let (id, options) = remote.challenge(by, T0 + 400).unwrap();
        assert_eq!(options["allowCredentials"][0]["id"], paired.accepted[0]);
        let assertion = get(&mut soft, options, origin(), &paired);
        let stepped = remote
            .token(&id, &assertion, false, &NOWHERE, T0 + 400)
            .unwrap();
        assert_eq!(
            remote.device_of(&stepped.token, T0 + 400),
            Some((device.clone(), true))
        );
        assert_eq!(
            remote.device_of(&paired.token, T0 + 400),
            Some((device.clone(), false)),
            "live until the new token is first heard"
        );
        assert_eq!(
            remote.hear(&stepped.token, &NOWHERE, T0 + 400),
            Some((device, true))
        );
        assert_eq!(remote.device_of(&paired.token, T0 + 400), None);
    }

    #[test]
    fn a_step_up_revokes_the_token_it_replaces_alone_at_the_new_ones_first_use() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let other = sign_in(&mut remote, &mut soft, &paired, T0).unwrap();
        let device = remote.devices()[0].id.clone();
        let by = Some((device.as_str(), paired.token.as_str()));

        let (id, options) = remote.challenge(by, T0).unwrap();
        let mut forged = get(&mut soft, options, origin(), &paired);
        forged["response"]["signature"] = paired.user_id.clone().into();
        assert_eq!(
            remote.token(&id, &forged, false, &NOWHERE, T0).err(),
            Some(Refused::Passkey)
        );
        assert!(
            remote.device_of(&paired.token, T0).is_some(),
            "a failed step-up revokes nothing"
        );

        let (id, options) = remote.challenge(by, T0).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        let stepped = remote.token(&id, &assertion, false, &NOWHERE, T0).unwrap();
        assert!(remote.hear(&paired.token, &NOWHERE, T0).is_some());
        assert!(remote.hear(&other.token, &NOWHERE, T0).is_some());
        assert!(
            remote.device_of(&paired.token, T0).is_some(),
            "a new token never presented revokes nothing"
        );
        assert_eq!(
            remote.hear(&stepped.token, &NOWHERE, T0),
            Some((device.clone(), true))
        );
        assert_eq!(remote.device_of(&paired.token, T0), None);
        assert_eq!(
            remote.device_of(&other.token, T0),
            Some((device.clone(), true))
        );
        assert_eq!(remote.device_of(&stepped.token, T0), Some((device, true)));
    }

    #[test]
    fn a_forgotten_device_buys_no_token() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let mut other = SoftPasskey::new(true);
        let kept = self::paired(&mut remote, &mut other, T0);
        let device = remote.devices()[0].id.clone();
        remote.forget(&device).unwrap();
        assert_eq!(remote.device_of(&paired.token, T0), None);
        assert!(remote.device_of(&kept.token, T0).is_some());
        assert_eq!(
            sign_in(&mut remote, &mut soft, &paired, T0).err(),
            Some(Refused::Unknown)
        );
        assert_eq!(
            remote.challenge(Some((&device, &paired.token)), T0).err(),
            Some(Refused::Unknown)
        );
        let signed = sign_in(&mut remote, &mut other, &kept, T0).unwrap();
        assert_eq!(signed.accepted, kept.accepted[1..]);
    }

    /// SoftPasskey sets neither BE nor BS and counts from 1 on its first
    /// assertion, so this holds what it can: a passkey stored at counter 0
    /// signs in, and is not synced.
    #[test]
    fn a_synced_passkey_at_counter_0_still_signs_in() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        assert!(!remote.devices()[0].synced());
        assert!(sign_in(&mut remote, &mut soft, &paired, T0).is_ok());
        assert!(sign_in(&mut remote, &mut soft, &paired, T0).is_ok());
    }

    #[test]
    fn a_counter_that_does_not_rise_is_refused() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let (first, options) = remote.challenge(None, T0).unwrap();
        let earlier = get(&mut soft, options, origin(), &paired);
        let (second, options) = remote.challenge(None, T0).unwrap();
        let later = get(&mut soft, options, origin(), &paired);
        assert!(remote.token(&second, &later, false, &NOWHERE, T0).is_ok());
        assert_eq!(
            remote.token(&first, &earlier, false, &NOWHERE, T0).err(),
            Some(Refused::Passkey)
        );
    }

    fn from(ip: &str, via: RemoteVia) -> Caller {
        Caller {
            ip: Some(ip.into()),
            via: Some(via),
            agent: Some("Mozilla/5.0 (iPhone)".into()),
        }
    }

    /// A step-up on `by`'s device replacing `by`, as `caller` asks it.
    fn step_up(
        remote: &mut Remote,
        soft: &mut SoftPasskey,
        by: &Minted,
        paired: &Minted,
    ) -> Minted {
        let device = remote.tokens[&by.token].device.clone();
        let (id, options) = remote.challenge(Some((&device, &by.token)), T0).unwrap();
        let assertion = get(soft, options, origin(), paired);
        remote.token(&id, &assertion, false, &NOWHERE, T0).unwrap()
    }

    #[test]
    fn a_sign_in_opens_a_session_and_a_step_up_keeps_it() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        let (id, options) = remote.challenge(None, T0 + 10).unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        let caller = from("100.64.0.7", RemoteVia::Tailnet);
        let signed = (remote.token(&id, &assertion, true, &caller, T0 + 10)).unwrap();

        let sessions = remote.sessions(&device, Some(&signed.token), T0 + 10);
        assert_eq!(sessions.len(), 2, "the pairing's and the sign-in's");
        let session = &sessions[0];
        assert_eq!(session.id.len(), 16);
        assert!(session.id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            (
                session.signed_in_utc,
                session.seen_utc,
                session.ip.as_deref(),
                session.via,
                session.app,
                session.agent.as_deref(),
                session.current,
            ),
            (
                T0 + 10,
                T0 + 10,
                Some("100.64.0.7"),
                Some(RemoteVia::Tailnet),
                true,
                Some("Mozilla/5.0 (iPhone)"),
                true
            )
        );
        assert_eq!(
            (
                sessions[1].signed_in_utc,
                sessions[1].app,
                sessions[1].current
            ),
            (T0, false, false),
            "newest first"
        );
        let opened = session.id.clone();

        let stepped = step_up(&mut remote, &mut soft, &signed, &paired);
        remote.hear(&stepped.token, &NOWHERE, T0 + 20);
        let sessions = remote.sessions(&device, Some(&stepped.token), T0 + 20);
        assert_eq!(sessions.len(), 2);
        assert_eq!((&sessions[0].id, sessions[0].current), (&opened, true));
    }

    #[test]
    fn a_frame_key_lives_and_dies_with_its_session() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let signed = sign_in(&mut remote, &mut soft, &paired, T0).unwrap();
        for key in [&paired.frames, &signed.frames] {
            assert_eq!(key.len(), 64);
            assert!(key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
            assert!(remote.frames(key, T0));
        }
        assert_ne!(paired.frames, signed.frames, "one per session");
        for wrong in ["0".repeat(64).as_str(), "", &paired.frames[..63]] {
            assert!(!remote.frames(wrong, T0), "{wrong}");
        }
        let device = remote.devices()[0].id.clone();
        let listed = serde_json::to_string(&remote.sessions(&device, None, T0)).unwrap();
        assert!(!listed.contains(&paired.frames), "{listed}");

        let stepped = step_up(&mut remote, &mut soft, &signed, &paired);
        assert_eq!(stepped.frames, signed.frames, "a step-up keeps the session");
        assert!(remote.frames(&signed.frames, T0));

        let session = remote.tokens[&paired.token].session.clone();
        remote.sign_out(&session, T0);
        assert!(!remote.frames(&paired.frames, T0));
        assert!(
            remote.frames(&signed.frames, T0),
            "the other session's holds"
        );
        assert!(
            !remote.frames(&signed.frames, T0 + TOKEN_SECS),
            "the token's day"
        );

        let other = sign_in(&mut remote, &mut soft, &paired, T0).unwrap();
        remote.forget(&device).unwrap();
        assert!(!remote.frames(&other.frames, T0));
        assert!(!self::remote().frames(&signed.frames, T0), "a relaunch");
    }

    #[test]
    fn hearing_a_token_moves_its_sessions_seen_and_where_from() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        let caller = from("203.0.113.9", RemoteVia::Internet);
        assert!(remote.hear(&paired.token, &caller, T0 + 60).is_some());
        let session = &remote.sessions(&device, None, T0 + 60)[0];
        assert_eq!(
            (
                session.signed_in_utc,
                session.seen_utc,
                session.ip.as_deref(),
                session.via,
                session.current
            ),
            (
                T0,
                T0 + 60,
                Some("203.0.113.9"),
                Some(RemoteVia::Internet),
                false
            )
        );
        assert!(remote.hear(&paired.token, &NOWHERE, T0 + 70).is_some());
        let session = &remote.sessions(&device, None, T0 + 70)[0];
        assert_eq!(
            (session.ip.as_deref(), session.via),
            (None, None),
            "the last request's"
        );
    }

    #[test]
    fn sign_out_ends_that_session_alone() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        let other = sign_in(&mut remote, &mut soft, &paired, T0).unwrap();
        let stepped = step_up(&mut remote, &mut soft, &paired, &paired);
        let session = remote.tokens[&paired.token].session.clone();

        assert!(remote.sign_out(&session, T0));
        assert_eq!(remote.device_of(&paired.token, T0), None);
        assert_eq!(
            remote.device_of(&stepped.token, T0),
            None,
            "its step-up's too"
        );
        assert!(remote.device_of(&other.token, T0).is_some());
        let left = remote.sessions(&device, None, T0);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, remote.tokens[&other.token].session);
        assert!(!remote.sign_out(&session, T0), "unknown once signed out");
        assert!(!remote.sign_out("0123456789abcdef", T0));
    }

    #[test]
    fn a_step_up_begun_before_sign_out_is_refused_token() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        let session = remote.tokens[&paired.token].session.clone();
        let (id, options) = remote
            .challenge(Some((&device, &paired.token)), T0)
            .unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        assert!(remote.sign_out(&session, T0));
        assert_eq!(
            remote.token(&id, &assertion, false, &NOWHERE, T0).err(),
            Some(Refused::Token)
        );
        assert_eq!(Refused::Token.wire(), Code::Token);
        assert!(remote.sessions(&device, None, T0).is_empty());
    }

    #[test]
    fn a_step_up_finished_after_its_token_lapsed_is_refused_token() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        let paired = paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        let late = T0 + TOKEN_SECS - 10;
        let (id, options) = remote
            .challenge(Some((&device, &paired.token)), late)
            .unwrap();
        let assertion = get(&mut soft, options, origin(), &paired);
        assert_eq!(
            remote
                .token(&id, &assertion, false, &NOWHERE, T0 + TOKEN_SECS)
                .err(),
            Some(Refused::Token)
        );
    }

    #[test]
    fn a_session_whose_tokens_lapsed_is_not_listed() {
        let mut remote = remote();
        let mut soft = SoftPasskey::new(true);
        paired(&mut remote, &mut soft, T0);
        let device = remote.devices()[0].id.clone();
        assert_eq!(remote.sessions(&device, None, T0 + TOKEN_SECS - 1).len(), 1);
        assert!(remote.sessions(&device, None, T0 + TOKEN_SECS).is_empty());
    }

    /// A [`Remote`] on [`HOST`] kept in `file`, serving.
    fn kept_in(file: &Path, user: Uuid) -> Remote {
        let mut remote = Remote::new(HOST, "Mac", user)
            .unwrap()
            .kept(file.into(), Vec::new());
        remote.serve(true).unwrap();
        remote
    }

    #[test]
    fn devices_and_the_user_handle_survive_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote.json");
        let user = taji_types::ids::mint("user");
        let mut soft = SoftPasskey::new(true);
        let first = paired(&mut kept_in(&file, user), &mut soft, T0);

        let kept = load(&file).unwrap();
        assert_eq!(
            (kept.user, kept.host.as_deref(), kept.serving),
            (user, Some(HOST), true)
        );
        let mut relaunched =
            (Remote::new(HOST, "Mac", kept.user).unwrap()).kept(file, kept.devices.into_owned());
        assert_eq!(
            (
                relaunched.devices().len(),
                relaunched.devices()[0].name.as_str()
            ),
            (1, "iPhone")
        );
        assert!(sign_in(&mut relaunched, &mut soft, &first, T0 + 10).is_ok());
    }

    #[test]
    fn an_assertion_keeps_its_counter() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote.json");
        let mut remote = kept_in(&file, taji_types::ids::mint("user"));
        let mut soft = SoftPasskey::new(true);
        let first = paired(&mut remote, &mut soft, T0);
        let counter = |file: &Path| {
            let device = load(file).unwrap().devices[0].clone();
            (Credential::from(device.passkey).counter, device.seen_utc)
        };
        assert_eq!(counter(&file), (0, T0));
        sign_in(&mut remote, &mut soft, &first, T0 + 10).unwrap();
        assert_eq!(counter(&file), (1, T0 + 10), "SoftPasskey counts from 1");
    }

    #[cfg(unix)]
    #[test]
    fn remote_json_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote.json");
        std::fs::write(&file, "{}").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        kept_in(&file, taji_types::ids::mint("user"));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let names: Vec<_> = (std::fs::read_dir(dir.path()).unwrap())
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["remote.json"], "no temp file left");
    }

    fn post_request(path: &str, body: &Value) -> Request {
        Request {
            method: "POST".into(),
            path: path.into(),
            body: body.to_string().into_bytes(),
            token: None,
            scope: taji_plugin::Scope::Page,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    #[test]
    fn a_sign_in_opens_a_session_once_and_a_refusal_or_step_up_never() {
        let mut soft = SoftPasskey::new(true);
        let mut inner = remote();
        let paired = paired(&mut inner, &mut soft, T0);
        let (bad_id, bad_options) = inner.challenge(None, T0 + 10).unwrap();
        let mut forged = get(&mut soft, bad_options, origin(), &paired);
        forged["response"]["signature"] = paired.user_id.clone().into();
        let (ok_id, ok_options) = inner.challenge(None, T0 + 20).unwrap();
        let assertion = get(&mut soft, ok_options, origin(), &paired);
        let remote = Mutex::new(inner);

        let mut opened: Vec<Opened> = Vec::new();
        let refused = route(
            &post_request(
                routes::APP_TOKEN,
                &json!({ "id": bad_id, "credential": forged }),
            ),
            &remote,
            None,
            &NOWHERE,
            T0 + 10,
            |_| false,
            |one| opened.push(one),
        )
        .unwrap();
        assert_eq!(refused.status, 401);
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.body).unwrap()["error"],
            "passkey"
        );
        assert!(opened.is_empty());

        let ok = route(
            &post_request(
                routes::APP_TOKEN,
                &json!({ "id": ok_id, "credential": assertion }),
            ),
            &remote,
            None,
            &NOWHERE,
            T0 + 20,
            |_| false,
            |one| opened.push(one),
        )
        .unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(opened.len(), 1);
        assert_eq!(
            (opened[0].device.as_str(), opened[0].paired),
            ("iPhone", false)
        );

        // A step-up keeps its session: nothing opened.
        let minted: Minted = serde_json::from_slice(&ok.body).unwrap();
        let (up_id, up_options) = {
            let mut held = remote.lock().unwrap();
            let device = held.tokens[&minted.token].device.clone();
            held.challenge(Some((&device, &minted.token)), T0 + 30)
                .unwrap()
        };
        let stepped = get(&mut soft, up_options, origin(), &paired);
        let up = route(
            &post_request(
                routes::APP_TOKEN,
                &json!({ "id": up_id, "credential": stepped }),
            ),
            &remote,
            None,
            &NOWHERE,
            T0 + 30,
            |_| false,
            |one| opened.push(one),
        )
        .unwrap();
        assert_eq!(up.status, 200);
        assert_eq!(opened.len(), 1);
    }

    struct StubArm;

    #[taji_plugin::async_trait]
    impl Arm for StubArm {
        fn id(&self) -> &'static str {
            "stub"
        }
        fn name(&self) -> &'static str {
            "Stub"
        }
        async fn link(&self, _: SocketAddr, _: &Report) -> Result<Reached, Failed> {
            Err(Failed::Word("stub".into()))
        }
        async fn run(&self, _: SocketAddr, _: &Report) -> Failed {
            Failed::Word("stub".into())
        }
        async fn unlink(&self) -> Result<(), Failed> {
            Ok(())
        }
    }

    #[test]
    fn synced_follows_the_passkeys_backup_state_across_sign_in_and_loads_old_remote_json() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote.json");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut soft = SoftPasskey::new(true);
        let mut inner = kept_in(&file, taji_types::ids::mint("user"));
        let paired = paired(&mut inner, &mut soft, T0);
        // Simulate a passkey whose backup state is true, then sign in with SoftPasskey (BS=false).
        let mut cred = Credential::from(inner.devices[0].passkey.clone());
        cred.backup_state = true;
        inner.devices[0].passkey = Passkey::from(cred);

        let control = Control::new(
            Arc::new(StubArm),
            dir.path(),
            rt.handle().clone(),
            Stamper::booted(),
        );
        let remote = Arc::new(Mutex::new(inner));
        control.held().remote = Some(remote.clone());

        assert!(
            control.node(None).devices[0].synced,
            "node reads synced off the passkey"
        );
        {
            let mut held = remote.lock().unwrap();
            assert!(sign_in(&mut held, &mut soft, &paired, T0 + 10).is_ok());
            assert!(
                !Credential::from(held.devices[0].passkey.clone()).backup_state,
                "update_credential cleared backup_state"
            );
        }
        assert!(
            !control.node(None).devices[0].synced,
            "node reflects the passkey's updated backup_state"
        );

        // An older remote.json carrying the removed `synced` field still loads.
        let mut legacy: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        legacy["devices"][0]["synced"] = json!(true);
        std::fs::write(&file, serde_json::to_string(&legacy).unwrap()).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.devices.len(), 1);
        assert!(!Credential::from(loaded.devices[0].passkey.clone()).backup_state);
    }

    /// An arm whose run says when it starts and, dropped, that it ended; its stop yields before saying so.
    struct Stopping {
        said: Arc<Mutex<Vec<&'static str>>>,
        started: std::sync::mpsc::Sender<()>,
    }

    struct Ended(Arc<Mutex<Vec<&'static str>>>);

    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("run ended");
        }
    }

    #[taji_plugin::async_trait]
    impl Arm for Stopping {
        fn id(&self) -> &'static str {
            "stopping"
        }
        fn name(&self) -> &'static str {
            "Stopping"
        }
        async fn link(&self, _: SocketAddr, _: &Report) -> Result<Reached, Failed> {
            Err(Failed::Word("stopping".into()))
        }
        async fn run(&self, _: SocketAddr, _: &Report) -> Failed {
            let _ended = Ended(self.said.clone());
            self.started.send(()).unwrap();
            std::future::pending().await
        }
        async fn stop(&self) {
            tokio::task::yield_now().await;
            self.said.lock().unwrap().push("stopped");
        }
        async fn unlink(&self) -> Result<(), Failed> {
            Ok(())
        }
    }

    #[test]
    fn halt_returns_once_the_arms_stop_has_after_its_run_ended() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        let (started, start) = std::sync::mpsc::channel();
        let arm = Arc::new(Stopping {
            said: said.clone(),
            started,
        });
        let control = Control::new(
            arm.clone(),
            dir.path(),
            rt.handle().clone(),
            Stamper::booted(),
        );
        let to = SocketAddr::from(([127, 0, 0, 1], 0));
        let report = control.report(None);
        {
            let mut held = control.held();
            held.state = RemoteState::On;
            held.run = Some(rt.spawn(async move {
                arm.run(to, &report).await;
            }));
        }
        start.recv().unwrap();
        control.halt().unwrap();
        assert_eq!(*said.lock().unwrap(), ["run ended", "stopped"]);
        assert_eq!(control.node(None).state, RemoteState::Unset);
    }

    /// `path` posted on the phone's door at `now`, on `token` where given,
    /// whose device the door hears as its connection does: [`route`]'s
    /// status and `error`, `None` where it passes the request on.
    fn posted(
        remote: &Mutex<Remote>,
        token: Option<&str>,
        path: &str,
        now: i64,
    ) -> Option<(u16, Value)> {
        let device = token.and_then(|token| remote.lock().unwrap().hear(token, &NOWHERE, now));
        let mut request = post_request(path, &json!({ "digest": "0" }));
        request.token = token.map(Into::into);
        let device = device.map(|(device, _)| device);
        let reply = route(
            &request,
            remote,
            device.as_deref(),
            &NOWHERE,
            now,
            |_| false,
            |_| {},
        )?;
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        Some((reply.status, body["error"].clone()))
    }

    /// The phone opts no plugin in to trade live, inside its by-hand window
    /// or past it, token or none; turning one off passes on to admission.
    #[test]
    fn the_phone_clears_but_never_sets_a_live_grant() {
        let mut soft = SoftPasskey::new(true);
        let mut inner = remote();
        let paired = paired(&mut inner, &mut soft, T0);
        let remote = Mutex::new(inner);
        let asked = |token: Option<&str>, on: bool, now: i64| {
            let device = token.and_then(|t| remote.lock().unwrap().hear(t, &NOWHERE, now));
            let body = json!({"id": "echo", "on": on, "digest": "0"});
            let mut request = post_request("/verb/plugins/live", &body);
            request.token = token.map(Into::into);
            let device = device.map(|(device, _)| device);
            let reply = route(
                &request,
                &remote,
                device.as_deref(),
                &NOWHERE,
                now,
                |_| false,
                |_| {},
            )?;
            let body: Value = serde_json::from_slice(&reply.body).unwrap();
            Some((reply.status, body["error"].clone()))
        };
        for (token, now) in [
            (Some(paired.token.as_str()), T0 + 1),
            (Some(paired.token.as_str()), T0 + 400),
            (None, T0),
        ] {
            assert_eq!(asked(token, true, now), Some((403, json!("hand"))), "{now}");
            assert_eq!(asked(token, false, now), None, "{now}");
        }
    }

    /// The phone's door refuses no arm or resume: every row of them, a near
    /// miss of their spelling included, passes on to admission, which hears
    /// a device token as the sheet's, by hand inside its 300 s window and
    /// 401 `passkey` past it.
    #[test]
    fn the_phones_door_hands_arm_and_resume_to_admission() {
        let mut soft = SoftPasskey::new(true);
        let mut inner = remote();
        let paired = paired(&mut inner, &mut soft, T0);
        let remote = Mutex::new(inner);
        let rows = (routes::CORE.iter().map(|row| row.route)).filter(|route| {
            route.starts_with("strategies/")
                && (route.ends_with("/arm") || route.ends_with("/resume"))
        });
        let mut paths: Vec<String> = (rows.chain([routes::ARM, routes::RESUME]))
            .map(|route| {
                format!(
                    "/verb/{}",
                    routes::erased(route, '{', '}').replace("{}", "x")
                )
            })
            .collect();
        paths.extend(
            [
                "/verb/strategies/d%2Fe/p/n/arm",
                "/verb/strategies/d/p/n%20x/resume",
                "/verb/strategies/desk/echo/live_buyer/arm",
                "/verb/strategies/desk/echo/sim_buyer/resume",
            ]
            .map(String::from),
        );
        for path in &paths {
            for (token, now) in [
                (Some(paired.token.as_str()), T0 + 1),
                (Some(paired.token.as_str()), T0 + 400),
                (None, T0),
            ] {
                assert_eq!(posted(&remote, token, path, now), None, "{path} at {now}");
            }
        }
    }
}
