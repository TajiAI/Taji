//! `GET /read/ui/settings`, `POST /verb/ui/settings/set`: the window's settings,
//! key to JSON, in `<state dir>/settings.json`. Answered on the connection
//! thread: no app state is read, and the map is the kernel's so it outlives the
//! window's origin, which moves with the port. The kernel keeps its own keys
//! here too ([`Settings::keep`]): the last session chosen per class, the active
//! Desk and the display zone.

use crate::wire::Code;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Map, Value, json};
use taji_brokerage::{EquitySession, InstrumentClass, ProviderId};
use taji_persist::write_atomic;
use taji_trading::ModelEvent;
use taji_types::DeskId;

use super::answers;
use super::data::bad_ask;
use super::{Reply, Request};
use crate::wire::ws::Stamper;

/// What `ui/settings/set` answers: the key set.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct SettingSet {
    /// The key set or, for a `null` value, removed.
    pub key: String,
    /// The `/ws/live` number of the last frame the write sent, which shows it.
    pub seq: u64,
}

/// The window's settings, key to value, `{}` on a fresh state dir.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct SettingValues(pub Map<String, Value>);

/// One window setting to set.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// The setting's name.
    #[schemars(pattern(r"^[a-z0-9._-]{1,128}$"))]
    pub key: String,
    /// Any JSON; `null` removes the key.
    pub value: Value,
}

const FILE: &str = "settings.json";
/// Where an unparsable [`FILE`] is kept; a later one replaces it.
const BAD: &str = "settings.json.bad";
const MAX_VALUE: usize = 256 * 1024;
const MAX_MAP: usize = 4 * 1024 * 1024;

/// The kernel's one `Settings`, which the listener installs; keyed by its
/// path, since the lib test binary is one process over many state dirs.
static INSTALLED: OnceLock<Settings> = OnceLock::new();

pub struct Settings {
    path: PathBuf,
    map: Mutex<Map<String, Value>>,
}

impl Settings {
    /// `state`'s settings, loaded once per process and shared by the
    /// connection thread and the loop. A second install for another state
    /// dir panics: its writes would land in the first one's file.
    pub fn install(state: &Path) -> &'static Self {
        let installed = INSTALLED.get_or_init(|| Self::load(state));
        assert!(
            installed.path == state.join(FILE),
            "settings: installed for {}, asked for {}",
            installed.path.display(),
            state.display()
        );
        installed
    }

    /// The installed settings, if the listener has installed them.
    #[must_use]
    pub fn current() -> Option<&'static Self> {
        INSTALLED.get()
    }

    /// Every provider whose data these settings switch off: its `data.<p>` is
    /// `false`, or its facts are `opt_in` and its `data.<p>` is not `true`.
    /// Read under the lock without copying the map.
    #[must_use]
    pub fn data_off(&self) -> Vec<ProviderId> {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        let mut providers: Vec<_> = (taji_trading::hub::capped().into_iter())
            .map(|(p, _)| p)
            .collect();
        // A source needs no bars row to be switchable.
        for (source, _) in taji_trading::hub::seats() {
            if !providers.contains(&source) {
                providers.push(source);
            }
        }
        providers.retain(|p| match map.get(&format!("data.{}", p.wire())) {
            Some(Value::Bool(on)) => !on,
            _ => taji_trading::hub::opt_in(*p),
        });
        providers
    }

    /// Every option a provider declares ([`taji_trading::hub::declared_options`])
    /// whose `data.<p>.<key>` is `true`, as `(p, key)`.
    #[must_use]
    pub fn options_on(&self) -> Vec<(ProviderId, &'static str)> {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        (taji_trading::hub::declared_options().into_iter())
            .filter(|(p, option)| map.get(&option_key(*p, option.key)) == Some(&Value::Bool(true)))
            .map(|(p, option)| (p, option.key))
            .collect()
    }

    /// Whether the recorder is off: `recorder_off` is `true`; any other
    /// value, or none, leaves it on.
    #[must_use]
    pub fn recorder_off(&self) -> bool {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        map.get("recorder_off") == Some(&Value::Bool(true))
    }

    /// What the recorder tapes: `recorder_tape`'s items, `recorder_tape_days`
    /// and `recorder_tape_gb`.
    #[must_use]
    pub fn tape(&self) -> crate::recorder::Tape {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        crate::recorder::Tape::of(
            map.get("recorder_tape"),
            map.get("recorder_tape_days"),
            map.get("recorder_tape_gb"),
        )
    }

    /// Whether One-click trading is on: `taji.trading` is an object whose
    /// `one_click` is `true`; any other value, or none, is off.
    #[must_use]
    pub fn one_click(&self) -> bool {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        map.get("taji.trading")
            .and_then(|trading| trading.get("one_click"))
            == Some(&Value::Bool(true))
    }

    /// The session the user last chose on a chart of `class`, which the next
    /// chart of it opens on; `None` before a choice and for a class with no
    /// session control.
    #[must_use]
    pub fn chosen_session(&self, class: InstrumentClass) -> Option<EquitySession> {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(&session_key(class)?)?
            .as_str()
            .and_then(EquitySession::of_wire)
    }

    /// `key`'s value when it is a string.
    #[must_use]
    pub fn string(&self, key: &str) -> Option<String> {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(key)?.as_str().map(str::to_string)
    }

    /// The kernel's own write, as `ui/settings/set` is the window's: `value`
    /// under `key`, pushed as `changed ui/settings`. Whether it was kept.
    pub fn keep(&self, key: &str, value: Value, changes: &Stamper) -> bool {
        let kept = self.put(key, value);
        if kept {
            changes.send(ModelEvent::Changed {
                path: "ui/settings".into(),
            });
        }
        kept
    }

    /// [`Self::keep`] unpushed, for a writer that pushes once for several keys.
    pub fn put(&self, key: &str, value: Value) -> bool {
        match self.set(json!({ "key": key, "value": value }).to_string().as_bytes()) {
            Ok(_) => true,
            Err(reply) => {
                log::warn!("settings: {key} was not kept ({})", reply.status);
                false
            }
        }
    }

    fn sweep(&self, should_drop: impl Fn(&str) -> bool, changes: &Stamper) {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if !map.keys().any(|k| should_drop(k)) {
            return;
        }
        let mut next = map.clone();
        next.retain(|k, _| !should_drop(k));
        let bytes = serde_json::to_vec(&next).expect("a map prints");
        if let Err(e) = write_atomic(&self.path, &bytes) {
            log::warn!("settings: sweep failed ({e})");
            return;
        }
        *map = next;
        drop(map);
        changes.send(ModelEvent::Changed {
            path: "ui/settings".into(),
        });
    }

    /// Drops every per-pane setting for `panes` on `desk`.
    pub fn sweep_panes(&self, desk: DeskId, panes: &[u32], changes: &Stamper) {
        if panes.is_empty() {
            return;
        }
        let suffixes: Vec<String> = panes.iter().map(|pane| format!(".{desk}.{pane}")).collect();
        self.sweep(|k| suffixes.iter().any(|s| k.ends_with(s)), changes);
    }

    /// Drops every setting naming `desk` (`.DESK.`).
    pub fn sweep_desk(&self, desk: DeskId, changes: &Stamper) {
        let needle = format!(".{desk}.");
        self.sweep(|k| k.contains(&needle), changes);
    }

    /// Keeps `session` as the last one chosen on a chart of `class`, pushed
    /// with `data/coverage/<class>`, whose default it moves.
    pub fn choose_session(
        &self,
        class: InstrumentClass,
        session: EquitySession,
        changes: &Stamper,
    ) {
        if let Some(key) = session_key(class)
            && self.keep(&key, session.wire().into(), changes)
        {
            changes.send(ModelEvent::Changed {
                path: coverage_path(class),
            });
        }
    }

    /// An unreadable or unparsable file is one log line and an empty map; an
    /// unparsable one is first moved to [`BAD`], so the next write cannot
    /// overwrite it.
    #[must_use]
    pub fn load(state: &Path) -> Self {
        let path = state.join(FILE);
        let map = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                let bad = state.join(BAD);
                let kept = match std::fs::rename(&path, &bad) {
                    Ok(()) => format!("kept as {}", bad.display()),
                    Err(why) => format!("not kept aside: {why}"),
                };
                log::warn!(
                    "settings: {} is not a JSON object ({e}), {kept}; starting empty",
                    path.display()
                );
                Map::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(e) => {
                log::warn!(
                    "settings: {} unreadable ({e}); starting empty",
                    path.display()
                );
                Map::new()
            }
        };
        Self {
            path,
            map: Mutex::new(map),
        }
    }

    fn read(&self) -> SettingValues {
        SettingValues(
            self.map
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    }

    /// `null` removes the key. Written before it is held, so a failed write
    /// changes nothing. The key set.
    fn set(&self, body: &[u8]) -> Result<String, Reply> {
        let Setting { key, mut value } = answers::ask(body)?;
        if !well_formed(&key) {
            return Err(bad_ask("key is 1 to 128 of [a-z0-9._-]"));
        }
        if key == "recorder_tape" {
            value = crate::recorder::Tape::canonical(value);
        }
        if value.to_string().len() > MAX_VALUE {
            return Err(Reply::refusal(Code::TooLarge, "a value is 256 KiB at most"));
        }
        // A framed pane may write its plugin's `plugin.<id>.*` keys
        // (`packages/plugin/frame/floor.ts`); together they hold this much, so
        // one plugin cannot fill the map until the user's own sets are refused.
        const MAX_PLUGIN: usize = 256 * 1024;
        let plugin = key
            .strip_prefix("plugin.")
            .and_then(|rest| rest.split_once('.'))
            .map(|(id, _)| id.to_string())
            .filter(|_| !value.is_null());
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = map.clone();
        if value.is_null() {
            next.remove(&key);
        } else {
            next.insert(key.clone(), value);
        }
        if let Some(id) = plugin {
            let prefix = format!("plugin.{id}.");
            let held: serde_json::Map<String, Value> = next
                .iter()
                .filter(|(k, _)| k.starts_with(&prefix))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if serde_json::to_vec(&held).expect("a map prints").len() > MAX_PLUGIN {
                return Err(Reply::refusal(
                    Code::TooLarge,
                    format!("plugin {id}'s settings are 256 KiB at most"),
                ));
            }
        }
        let bytes = serde_json::to_vec(&next).expect("a map prints");
        if bytes.len() > MAX_MAP {
            return Err(Reply::refusal(
                Code::TooLarge,
                "the settings are 4 MiB at most",
            ));
        }
        if let Err(e) = write_atomic(&self.path, &bytes) {
            return Err(Reply::refusal(Code::Io, format!("settings.json: {e}")));
        }
        *map = next;
        Ok(key)
    }
}

/// Whether Taji reads `provider`'s data: its `data.<provider>` setting is
/// anything but `false`, or absent; `true` for a provider whose facts are
/// `opt_in`. Off leaves its accounts linked and tradable.
#[must_use]
pub fn data_on(state: &Path, provider: ProviderId) -> bool {
    !data_off(state).contains(&provider)
}

/// Every provider whose data the settings in `state` switch off: the
/// installed map when it is `state`'s, else the file.
#[must_use]
pub fn data_off(state: &Path) -> Vec<ProviderId> {
    match Settings::current().filter(|s| s.path == state.join(FILE)) {
        Some(installed) => installed.data_off(),
        None => Settings::load(state).data_off(),
    }
}

/// The options the settings in `state` switch on, read as [`data_off`] reads them.
#[must_use]
pub fn options_on(state: &Path) -> Vec<(ProviderId, &'static str)> {
    match Settings::current().filter(|s| s.path == state.join(FILE)) {
        Some(installed) => installed.options_on(),
        None => Settings::load(state).options_on(),
    }
}

/// Whether the settings in `state` switch the recorder off, read as
/// [`data_off`] reads them.
#[must_use]
pub fn recorder_off(state: &Path) -> bool {
    match Settings::current().filter(|s| s.path == state.join(FILE)) {
        Some(installed) => installed.recorder_off(),
        None => Settings::load(state).recorder_off(),
    }
}

/// What the settings in `state` tape, read as [`data_off`] reads them.
#[must_use]
pub fn tape(state: &Path) -> crate::recorder::Tape {
    match Settings::current().filter(|s| s.path == state.join(FILE)) {
        Some(installed) => installed.tape(),
        None => Settings::load(state).tape(),
    }
}

/// `key`'s string value in the settings in `state`, read as [`data_off`] reads them.
#[must_use]
pub fn string_in(state: &Path, key: &str) -> Option<String> {
    match Settings::current().filter(|s| s.path == state.join(FILE)) {
        Some(installed) => installed.string(key),
        None => Settings::load(state).string(key),
    }
}

/// The keys an agent's `ui/settings/set` waits for approval on, always:
/// `taji.trading` holds One-click trading, the one gate before an order sent
/// unconfirmed, `taji.plugins.registry` names where plugins install from, and
/// `taji.keys` the hotkeys, an order's among them, and `taji.open_at_login`
/// starts Taji at each login, `taji.agent.wakes` which tools and strategies
/// start the agent's turns; the update page and the report site are where
/// the logs are sent.
const NOT_THE_AGENTS: [&str; 7] = [
    "taji.trading",
    "taji.plugins.registry",
    "taji.keys",
    "taji.open_at_login",
    "taji.agent.wakes",
    crate::update::URL_SETTING,
    crate::report::SETTING,
];

/// Whether `body`, a `ui/settings/set`'s, sets a key in [`NOT_THE_AGENTS`] or
/// a provider's option (`data.<provider>.<key>`), declared yet or not, read as
/// `Settings::set` reads it.
#[must_use]
pub fn not_the_agents(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|body| {
        (body.get("key").and_then(Value::as_str)).is_some_and(|key| {
            NOT_THE_AGENTS.contains(&key)
                || key
                    .strip_prefix("data.")
                    .is_some_and(|rest| rest.split('.').count() == 2)
        })
    })
}

/// The setting that switches `p`'s option `key`.
fn option_key(p: ProviderId, key: &str) -> String {
    format!("data.{}.{key}", p.wire())
}

/// Whether `reply`, a `ui/settings/set`'s, set a `data.<provider>` key.
#[must_use]
pub fn switches_data(reply: &Reply) -> bool {
    reply.status == 200
        && serde_json::from_slice::<Value>(&reply.body)
            .is_ok_and(|set| set["key"].as_str().is_some_and(is_data))
}

fn is_data(key: &str) -> bool {
    key.starts_with("data.")
}

/// The class whose last chosen session `key`, a `ui/settings/set`'s, set.
fn chooses_session(key: &str) -> Option<InstrumentClass> {
    [InstrumentClass::Equity, InstrumentClass::Future]
        .into_iter()
        .find(|class| session_key(*class).as_deref() == Some(key))
}

/// The read whose `default_session` a choice for `class` moves.
fn coverage_path(class: InstrumentClass) -> String {
    format!("data/coverage/{}", class.wire())
}

/// The setting holding the last session chosen on a chart of `class`: a
/// stock's or a future's, no other class has a session control.
fn session_key(class: InstrumentClass) -> Option<String> {
    match class {
        InstrumentClass::Equity => Some("chart.session.equity".into()),
        InstrumentClass::Future => Some("chart.session.future".into()),
        _ => None,
    }
}

fn well_formed(key: &str) -> bool {
    (1..=128).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// `None` is "not this route".
#[must_use]
pub fn intercept(
    request: &Request,
    settings: &Settings,
    changes: &Stamper,
    small: &super::ws::Carried,
) -> Option<Reply> {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/read/ui/settings") => Some(Reply::of(200, &settings.read())),
        ("GET", "/describe/ui/settings") => Some(Reply::json(
            200,
            &json!({ "line": "the window's settings, by key" }),
        )),
        ("POST", "/verb/ui/settings/set") => {
            let key = match settings.set(&request.body) {
                Ok(key) => key,
                Err(refusal) => return Some(refusal),
            };
            let mut seq = changes.send(ModelEvent::Changed {
                path: "ui/settings".into(),
            });
            if let Some(class) = chooses_session(&key) {
                seq = changes.send(ModelEvent::Changed {
                    path: coverage_path(class),
                });
            }
            // `link.data.<provider>.enabled` reads `data.<provider>`.
            if is_data(&key) {
                // A `link` the loop composed before this write is stale:
                // its frames go path-only until the loop composes anew.
                small
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .generation += 1;
                seq = changes.send(ModelEvent::Changed {
                    path: "link".into(),
                });
            }
            // The answer names the last frame's `seq`, which shows the write.
            Some(Reply::of(200, &SettingSet { key, seq }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_agent_waits_on_each_key_that_is_the_users_to_set_and_no_other() {
        let set = |key: &str| {
            super::not_the_agents(json!({"key": key, "value": {}}).to_string().as_bytes())
        };
        assert!(set("taji.keys") && set("taji.trading") && set("taji.plugins.registry"));
        assert!(set("taji.open_at_login") && set("taji.agent.wakes"));
        assert!(set("update_url") && set("report_url"));
        assert!(!set("taji.dock.edge"));
    }

    /// An option key parks before any source declaring it is admitted; the provider's own switch does not.
    #[test]
    fn an_agents_set_of_any_provider_option_parks() {
        let set = |key: &str| {
            super::not_the_agents(json!({"key": key, "value": true}).to_string().as_bytes())
        };
        assert!(set("data.x.window"));
        assert!(!set("data.x"));
    }

    use super::*;
    use crate::wire::ws::Stamped;

    fn post(body: Value) -> Request {
        Request {
            method: "POST".into(),
            path: "/verb/ui/settings/set".into(),
            body: body.to_string().into_bytes(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            pane: None,
        }
    }

    fn get() -> Request {
        Request {
            method: "GET".into(),
            path: "/read/ui/settings".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            pane: None,
        }
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    /// [`data_off`] but the `opt_in` providers, which another test here may
    /// register while this one runs.
    fn switched_off(state: &Path) -> Vec<ProviderId> {
        let mut off = data_off(state);
        off.retain(|p| !taji_trading::hub::opt_in(*p));
        off
    }

    #[test]
    fn settings_outlive_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let settings = Settings::load(dir.path());
        assert_eq!(
            body(&intercept(&get(), &settings, &changes, &Default::default()).unwrap()),
            json!({})
        );
        for set in [
            json!({"key": "taji.trading", "value": {"one_click": false, "sound": true}}),
            json!({"key": "taji.dock.edge", "value": "left"}),
            json!({"key": "taji.strip", "value": false}),
            json!({"key": "taji.strip", "value": null}),
        ] {
            let reply = intercept(&post(set), &settings, &changes, &Default::default()).unwrap();
            assert_eq!(reply.status, 200, "{}", body(&reply));
        }
        let again = Settings::load(dir.path());
        let read = intercept(&get(), &again, &changes, &Default::default()).unwrap();
        crate::wire::answers::conforms(
            "GET",
            "/read/ui/settings",
            "",
            read.status,
            "application/json",
            &String::from_utf8_lossy(&read.body),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        assert_eq!(
            body(&intercept(&get(), &again, &changes, &Default::default()).unwrap()),
            json!({"taji.trading": {"one_click": false, "sound": true}, "taji.dock.edge": "left"}),
        );
    }

    #[test]
    fn the_tape_is_stored_as_the_kernel_names_each_item() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings::load(dir.path());
        let set = json!({"key": "recorder_tape", "value": ["index:SPX", "equity: spy", "junk"]});
        let reply = intercept(
            &post(set),
            &settings,
            &Stamper::booted(),
            &Default::default(),
        );
        assert_eq!(reply.unwrap().status, 200);
        assert_eq!(
            Settings::load(dir.path()).read().0["recorder_tape"],
            json!(["index:$SPX", "equity:SPY", "junk"])
        );
    }

    #[test]
    fn the_last_chosen_session_is_per_class() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings::load(dir.path());
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        assert_eq!(settings.chosen_session(InstrumentClass::Equity), None);
        let set = |key: &str, value: Value| {
            let set = settings.set(json!({"key": key, "value": value}).to_string().as_bytes());
            assert!(set.is_ok());
        };
        set("chart.session.equity", json!("24h"));
        assert_eq!(
            settings.chosen_session(InstrumentClass::Equity),
            Some(EquitySession::H24)
        );
        assert_eq!(settings.chosen_session(InstrumentClass::Future), None);
        set("chart.session.future", json!("regular"));
        set("chart.session.equity", json!("nonsense"));
        assert_eq!(
            settings.chosen_session(InstrumentClass::Future),
            Some(EquitySession::Regular)
        );
        assert_eq!(settings.chosen_session(InstrumentClass::Equity), None);
        assert_eq!(settings.chosen_session(InstrumentClass::Crypto), None);
        assert!(heard.try_recv().is_err(), "a direct set frames nothing");
        let mut framed = || {
            std::iter::from_fn(|| heard.try_recv().ok())
                .map(|Stamped(_, event)| match event {
                    ModelEvent::Changed { path } => path,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        settings.choose_session(InstrumentClass::Equity, EquitySession::Extended, &changes);
        // The class's served default moved with it.
        assert_eq!(framed(), ["ui/settings", "data/coverage/equity"]);
        let pick = post(json!({"key": "chart.session.future", "value": "regular"}));
        assert_eq!(
            intercept(&pick, &settings, &changes, &Default::default())
                .unwrap()
                .status,
            200
        );
        assert_eq!(framed(), ["ui/settings", "data/coverage/future"]);
        settings.choose_session(InstrumentClass::Crypto, EquitySession::Extended, &changes);
        assert!(
            framed().is_empty(),
            "a class with no control frames nothing"
        );
        let again = Settings::load(dir.path());
        assert_eq!(
            (
                again.chosen_session(InstrumentClass::Equity),
                again.chosen_session(InstrumentClass::Future),
                again.chosen_session(InstrumentClass::Crypto)
            ),
            (
                Some(EquitySession::Extended),
                Some(EquitySession::Regular),
                None
            ),
            "a choice outlives a relaunch, a class with no control keeps none"
        );
    }

    #[test]
    fn a_providers_data_is_on_unless_set_false() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        let settings = Settings::load(dir.path());
        let small = super::super::ws::Carried::default();
        let mut switches = 0;
        for provider in [taji_yahoo::provider(), taji_alpaca::provider()] {
            assert!(data_on(dir.path(), provider));
            for (value, on) in [
                (json!(false), false),
                (json!(true), true),
                (json!(null), true),
            ] {
                let key = format!("data.{}", provider.wire());
                let set = post(json!({"key": key, "value": value}));
                assert_eq!(
                    intercept(&set, &settings, &changes, &small).unwrap().status,
                    200
                );
                switches += 1;
                // Each switch stales a `link` the loop composed before it.
                assert_eq!(small.lock().unwrap().generation, switches);
                assert_eq!(data_on(dir.path(), provider), on, "{key} {value}");
                assert_eq!(
                    switched_off(dir.path()),
                    if on { vec![] } else { vec![provider] }
                );
                let paths: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
                    .map(|Stamped(_, event)| match event {
                        ModelEvent::Changed { path } => path,
                        other => panic!("{other:?}"),
                    })
                    .collect();
                assert_eq!(paths, ["ui/settings", "link"]);
            }
        }
    }

    /// A set's 200 names the `seq` of the last frame it sent: `ui/settings`'s,
    /// or `link`'s after it for a provider's switch.
    #[test]
    fn a_set_answers_the_seq_of_its_last_frame() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        let settings = Settings::load(dir.path());
        for (key, frames) in [("taji.dock.edge", 1), ("data.yahoo", 2)] {
            let set = post(json!({"key": key, "value": false}));
            let reply = body(&intercept(&set, &settings, &changes, &Default::default()).unwrap());
            let seqs: Vec<u64> = std::iter::from_fn(|| heard.try_recv().ok())
                .map(|Stamped(seq, _)| seq)
                .collect();
            assert_eq!(seqs.len(), frames, "{key}");
            assert_eq!(reply, json!({"key": key, "seq": seqs.last()}), "{key}");
        }
    }

    #[test]
    fn indicator_favorites_and_templates_outlive_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let settings = Settings::load(dir.path());
        let picks = json!({
            "taji.indicators.favorites": ["rsi", "aroon"],
            "taji.indicators.templates": [{
                "name": "Mine",
                "indicators": [{"definition": "rsi@1", "params": {"length": 14}}],
                "symbol": "SPY",
                "interval": "5m",
            }],
            "taji.indicators.templates.recent": ["Mine"],
        });
        for (key, value) in picks.as_object().unwrap() {
            let reply = intercept(
                &post(json!({"key": key, "value": value})),
                &settings,
                &changes,
                &Default::default(),
            )
            .unwrap();
            assert_eq!(reply.status, 200, "{}", body(&reply));
        }
        let again = Settings::load(dir.path());
        assert_eq!(
            body(&intercept(&get(), &again, &changes, &Default::default()).unwrap()),
            picks
        );
    }

    #[test]
    fn a_bad_key_is_400_an_oversized_value_413_and_a_set_is_framed() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        let settings = Settings::load(dir.path());
        for bad in [
            json!({"value": 1}),
            json!({"key": "taji.dock.edge"}),
            json!({"key": "Taji.Panel", "value": 1}),
            json!({"key": "", "value": 1}),
            json!({"key": "a".repeat(129), "value": 1}),
        ] {
            assert_eq!(
                intercept(&post(bad), &settings, &changes, &Default::default())
                    .unwrap()
                    .status,
                400
            );
        }
        let huge = json!({"key": "big", "value": "x".repeat(MAX_VALUE)});
        assert_eq!(
            intercept(&post(huge), &settings, &changes, &Default::default())
                .unwrap()
                .status,
            413
        );
        assert!(heard.try_recv().is_err(), "a refusal frames nothing");
        let small = super::super::ws::Carried::default();
        let reply = intercept(
            &post(json!({"key": "taji.dock.edge", "value": ""})),
            &settings,
            &changes,
            &small,
        )
        .unwrap();
        assert_eq!(body(&reply)["key"], "taji.dock.edge");
        assert_eq!(
            small.lock().unwrap().generation,
            0,
            "no data switch, `link` holds"
        );
        match heard.try_recv() {
            Ok(Stamped(_, ModelEvent::Changed { path })) => assert_eq!(path, "ui/settings"),
            other => panic!("expected changed ui/settings, got {other:?}"),
        }
    }

    #[test]
    fn a_plugins_keys_hold_256_kib_and_a_core_key_still_sets_past_them() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let settings = Settings::load(dir.path());
        let set = |key: &str, value: Value| {
            intercept(
                &post(json!({"key": key, "value": value})),
                &settings,
                &changes,
                &Default::default(),
            )
            .unwrap()
        };
        let half = "x".repeat(MAX_VALUE / 2);
        assert_eq!(set("plugin.p.a", json!(half)).status, 200);
        let refused = set("plugin.p.b", json!(half));
        assert_eq!(refused.status, 413);
        assert_eq!(body(&refused)["error"], "too_large");
        assert_eq!(
            set("plugin.q.a", json!(half)).status,
            200,
            "another plugin's budget is its own"
        );
        assert_eq!(
            set("plugin.p.a", Value::Null).status,
            200,
            "a plugin may free its own keys"
        );
        assert_eq!(set("taji.trading", json!({"one_click": false})).status, 200);
        assert_eq!(
            settings.read().0["taji.trading"],
            json!({"one_click": false})
        );
    }

    /// The one install in this binary: every other test's tempdir is another
    /// path, so it reads its own file.
    #[test]
    fn data_off_reads_the_installed_settings_not_the_file() {
        let _vendors = crate::wire::fixture::composed();
        let (installed, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let changes = Stamper::booted();
        let settings = Settings::install(installed.path());
        assert!(std::ptr::eq(settings, Settings::current().unwrap()));
        assert!(std::ptr::eq(settings, Settings::install(installed.path())));
        let set = post(json!({"key": "data.yahoo", "value": false}));
        assert_eq!(
            intercept(&set, settings, &changes, &Default::default())
                .unwrap()
                .status,
            200
        );
        std::fs::write(
            installed.path().join(FILE),
            json!({"data.alpaca": false}).to_string(),
        )
        .unwrap();
        assert_eq!(switched_off(installed.path()), vec![taji_yahoo::provider()]);
        assert!(!data_on(installed.path(), taji_yahoo::provider()));
        assert!(data_on(installed.path(), taji_alpaca::provider()));
        std::fs::write(
            other.path().join(FILE),
            json!({"data.alpaca": false}).to_string(),
        )
        .unwrap();
        assert_eq!(switched_off(other.path()), vec![taji_alpaca::provider()]);
    }

    /// A registered source that declares nothing: no bars row, no read.
    struct Toy;

    static TOY: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "switch-toy",
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for Toy {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &TOY
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("toy".into()))
        }
    }

    #[test]
    fn a_registered_source_switches_off() {
        let _vendors = crate::wire::fixture::composed();
        taji_trading::hub::Vendors::default()
            .add(
                vec![std::sync::Arc::new(|| std::sync::Arc::new(Toy) as _)],
                Vec::new(),
                Vec::new(),
            )
            .expect("a source no one holds");
        let toy = ProviderId::from_wire("switch-toy").expect("registered");
        assert!(taji_trading::hub::capped().iter().all(|(p, _)| *p != toy));
        let dir = tempfile::tempdir().unwrap();
        assert!(data_on(dir.path(), toy));
        std::fs::write(
            dir.path().join(FILE),
            json!({"data.switch-toy": false, "data.yahoo": false}).to_string(),
        )
        .unwrap();
        assert_eq!(switched_off(dir.path()), vec![taji_yahoo::provider(), toy]);
        assert!(!data_on(dir.path(), toy));
    }

    /// A keyless source whose data is off until switched on, recording each
    /// [`taji_plugin::vendor::Source::switch`] it is told.
    /// A source that records each switch and option call it is told.
    struct OptIn(
        &'static taji_plugin::vendor::Facts,
        Mutex<Vec<bool>>,
        Mutex<Vec<(String, bool)>>,
    );

    impl OptIn {
        /// `facts`' source, registered on vendors of its own.
        fn registered(
            facts: &'static taji_plugin::vendor::Facts,
        ) -> (std::sync::Arc<Self>, taji_trading::hub::Vendors) {
            let _vendors = crate::wire::fixture::composed();
            let source = std::sync::Arc::new(Self(facts, Mutex::default(), Mutex::default()));
            let made = source.clone();
            let mut vendors = taji_trading::hub::Vendors::default();
            vendors
                .add(
                    vec![std::sync::Arc::new(move || made.clone() as _)],
                    Vec::new(),
                    Vec::new(),
                )
                .expect("a source no one holds");
            (source, vendors)
        }

        fn told(&self) -> Vec<bool> {
            self.1.lock().unwrap().clone()
        }

        fn options(&self) -> Vec<(String, bool)> {
            self.2.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for OptIn {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.0
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            Some(taji_plugin::vendor::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("opt-in".into()))
        }

        fn switch(&self, _: &taji_plugin::Cx, on: bool) {
            self.1.lock().unwrap().push(on);
        }

        fn option(&self, _: &taji_plugin::Cx, key: &str, on: bool) {
            self.2.lock().unwrap().push((key.into(), on));
        }
    }

    /// An `opt_in` source is off with no setting and with `false`, on only
    /// with `true`; one that is not stays on with no setting.
    #[test]
    fn an_opt_in_source_is_off_until_set_true() {
        static OPT_IN: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "opt-in-toy",
            opt_in: true,
            ..taji_plugin::vendor::Facts::NONE
        };
        let _registered = OptIn::registered(&OPT_IN);
        let toy = ProviderId::from_wire(OPT_IN.id).expect("registered");
        let yahoo = taji_yahoo::provider();
        for (value, toy_on, yahoo_on) in [
            (None, false, true),
            (Some(false), false, false),
            (Some(true), true, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            if let Some(value) = value {
                std::fs::write(
                    dir.path().join(FILE),
                    json!({"data.opt-in-toy": value, "data.yahoo": value}).to_string(),
                )
                .unwrap();
            }
            let off = data_off(dir.path());
            assert_eq!(!off.contains(&toy), toy_on, "{value:?}: {off:?}");
            assert_eq!(!off.contains(&yahoo), yahoo_on, "{value:?}: {off:?}");
            assert_eq!(data_on(dir.path(), toy), toy_on, "{value:?}");
        }
    }

    /// The kernel's boot ([`crate::trading::bridge::prepare`]) never tells an
    /// `opt_in` source it is read; a `ui/settings/set` of `true`, then the
    /// switch the kernel makes after it, does.
    #[test]
    fn a_booted_opt_in_source_is_read_only_once_set_true() {
        static BOOTED: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "opt-in-booted",
            opt_in: true,
            ..taji_plugin::vendor::Facts::NONE
        };
        let (source, vendors) = OptIn::registered(&BOOTED);
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let prepared = crate::trading::bridge::prepare(
            &[],
            rt.handle(),
            dir.path().to_path_buf(),
            None,
            None,
            (Vec::new(), Vec::new()),
            &vendors,
        );
        let hub = prepared.config.carry.expect("a hub").hub;
        assert!(!source.told().is_empty(), "boot tells it");
        assert!(
            source.told().iter().all(|on| !on),
            "booted: {:?}",
            source.told()
        );
        let settings = Settings::load(dir.path());
        let set = post(json!({"key": "data.opt-in-booted", "value": true}));
        let reply = intercept(&set, &settings, &Stamper::booted(), &Default::default()).unwrap();
        assert_eq!(reply.status, 200);
        hub.data_off(data_off(hub.state_dir()));
        assert_eq!(source.told().last(), Some(&true), "{:?}", source.told());
    }

    /// A declared option is told off at seat with its key unset, on once it is
    /// set, off while its provider's data is off and on again with it.
    #[test]
    fn an_options_switch_follows_its_key_and_the_data_switch() {
        static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "option-toy",
            options: &[taji_plugin::vendor::SourceOption {
                key: "window",
                label: "Window",
                caption: "A window.",
                products: &[],
            }],
            ..taji_plugin::vendor::Facts::NONE
        };
        let (source, vendors) = OptIn::registered(&FACTS);
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let prepared = crate::trading::bridge::prepare(
            &[],
            rt.handle(),
            dir.path().to_path_buf(),
            None,
            None,
            (Vec::new(), Vec::new()),
            &vendors,
        );
        let hub = prepared.config.carry.expect("a hub").hub;
        crate::trading::switch_data(&hub);
        let seated = source.options();
        assert!(!seated.is_empty(), "the seat tells it");
        assert!(
            seated.iter().all(|told| *told == ("window".into(), false)),
            "{seated:?}"
        );
        let settings = Settings::load(dir.path());
        for (key, value, on) in [
            ("data.option-toy.window", true, true),
            ("data.option-toy", false, false),
            ("data.option-toy", true, true),
        ] {
            let set = post(json!({"key": key, "value": value}));
            let reply =
                intercept(&set, &settings, &Stamper::booted(), &Default::default()).unwrap();
            assert_eq!(reply.status, 200);
            crate::trading::switch_data(&hub);
            assert_eq!(
                source.options().last(),
                Some(&("window".into(), on)),
                "{key} {value}: {:?}",
                source.options()
            );
        }
    }

    #[test]
    fn a_kept_key_is_written_and_pushed() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        let settings = Settings::load(dir.path());
        assert!(settings.keep("ui.display_tz", json!("Europe/London"), &changes));
        assert_eq!(
            Settings::load(dir.path())
                .string("ui.display_tz")
                .as_deref(),
            Some("Europe/London")
        );
        match heard.try_recv() {
            Ok(Stamped(_, ModelEvent::Changed { path })) => assert_eq!(path, "ui/settings"),
            other => panic!("expected changed ui/settings, got {other:?}"),
        }
        assert!(heard.try_recv().is_err(), "one push");
        assert!(!settings.keep("Bad Key", json!(1), &changes));
        assert!(heard.try_recv().is_err(), "a refused key pushes nothing");
    }

    #[test]
    fn an_unparsable_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert!(Settings::load(dir.path()).read().0.is_empty());
    }

    #[test]
    fn an_unparsable_file_is_kept_aside_before_the_first_write() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        let settings = Settings::load(dir.path());
        assert!(settings.keep("ui.display_tz", json!("UTC"), &Stamper::booted()));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(BAD)).unwrap(),
            "not json"
        );
    }
}
