//! The lanes: each row ask (`decide`, `place`, `cancel`, `reprice`,
//! `policy`, `facts`, `sight`, and the feeds `feed` and `bars`) acts as the
//! one row its lane may act as, through [`TradingRoot::door`], which nothing
//! else in the kernel calls (decision 1). The row is the lane's, never the
//! body's: a plugin lane (its `taji-plugin/1` stdio, keyed by its id) names
//! one of its own `process` rows as `automation: "<desk>/<name>"`; an armed
//! child's lane ([`Lanes::child`]) is its row's. A row trades only while in
//! force ([`super::Strategies::armed`]) and a root is seated.
//!
//! Refusals, before any door: `403 lane` for a row the lane may not act as
//! (none armed under the lane's key, a `child` row asked on a plugin lane, a
//! `process` row on a child's); `409 side` for a live row, none of which
//! trades yet (O7); `409 held` for a row the kernel holds, with its
//! conditions' words, and for a `place`, `cancel` or `reprice` of a row any
//! holder holds on the root, naming each (decision 12); `409 parked` while no root is seated, a park's
//! ([`super::park`]) to the next seat included; `400 bad_ask` for
//! a body off its shape, so a `place` carrying `live`, `account`, `source` or
//! a price is refused (O3). Then the door's words: `409` with its word,
//! `403 not_granted` for an undeclared read. A `feed` or `bars` is answered
//! on its opening; a refusal the door gives once open (`409 cursor` for a
//! feed's `after` past its stream) is its end.
//!
//! A plugin lane also proposes (`propose`, `check`), under its own id alone,
//! once the kernel has told it what it measures a proposal by
//! ([`Lanes::measure_by`]):
//! `400 bad_ask` for a name off `^[a-z][a-z0-9_]{0,31}$` or a desk no path
//! may be built from, before anything else is read; `404 desk` for no such
//! desk. `check` answers the refusal words an arm would meet now, naming an
//! account's existence and side, never a balance, position or order.
//! `propose` copies the program and parameters into the key's `proposal/`
//! and answers the digest of the lines measured from that copy
//! ([`super::lines`]); with any refusal but `live_closed` and `live_grant` it is
//! `409 proposal` and copies nothing. Neither arms, holds or places: arming
//! is Taji's own act.
//!
//! A plugin lane holds and releases one of its own rows in force as its
//! source (`hold {automation, reason}`, `release {automation}`), through the
//! door, as the row asks name it, and a park waits for and refuses them as
//! it does a row ask: a release lifts the source's own hold alone. A reason is at most [`REASON_BYTES`], as the vault's index keeps
//! it; a longer one is `400 bad_ask`. While the vault is open a hold is
//! signed into the index after it stands and a release is unsigned before it
//! lifts (`500 vault`, nothing lifted, where it cannot be); under a locked
//! vault a hold stands in `holds.json` until the unlock signs it, and a
//! release lifts the hold in this run alone (`{released: true}`), the index
//! holding it again at the next load. A signed hold or release counts in
//! [`super::Strategies::signed_holds`] from the load before it on. Each
//! proposal, hold and release is told to [`Lanes::framed_by`]'s, which
//! frames the strategies' list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::OrderSource;
use taji_brokerage::intent::{Instrument, OrderKind};
use taji_brokerage::order::Leg;
use taji_host::{Asked, FED_DEPTH, Fed, Process};
use taji_plugin::{Refusal, Runs};
use taji_secrets::UnlockedVault;
use taji_trading::strategy::{
    Armed, BarsAsk, DiscrepancyPolicy, DoorWord, Fact, Holder, Mark, SourceConfig,
};
use taji_trading::{Account, SeatGate, TradingError, TradingRoot};
use taji_types::Timeframe;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::lines::{self, Left, Line, Measured, PARAMS_BYTES, Proposal, Proposer, SAYS_BYTES};
use super::registry::{self, Index, Key, PROGRAM, PROPOSAL, REASON_BYTES, Runner};
use crate::wire::to_wire;

/// What a row ask arrived on: its lane, never its body, names the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lane {
    /// A plugin's own process, by its id.
    Plugin(String),
    /// An armed child, by its row's key.
    Child(Key),
}

/// A row the registry did not disarm, as a lane may act as it.
#[derive(Debug, Clone)]
pub struct Row {
    pub runner: Runner,
    /// Armed on a live account.
    pub live: bool,
    /// Its door row, where it is in force.
    pub armed: Option<Armed>,
    /// The Kernel hold its conditions call for.
    pub held: Option<&'static str>,
    /// The row as armed, in force or not: what `seated` tells its lane.
    pub armed_as: Armed,
}

/// A lookup by id, as the kernel answers it now.
pub type ById<T> = Arc<dyn Fn(&str) -> Option<T> + Send + Sync>;

/// What the kernel measures a proposal by, each as it is at the ask: never
/// what the plugin's body says of itself.
#[derive(Clone)]
pub struct Told {
    pub state_dir: PathBuf,
    /// A seated plugin, by id.
    pub plugin: ById<Proposer>,
    /// A desk's name, by its id; `None` for no such desk.
    pub desk: ById<String>,
    /// Every linked account, as the kernel trusts its row.
    pub accounts: Arc<dyn Fn() -> Vec<Account> + Send + Sync>,
    /// The vault this run holds open, if any.
    pub vault: Arc<dyn Fn() -> Option<Arc<UnlockedVault>> + Send + Sync>,
    /// Whether this system may arm by hand: [`taji_host::lane::live`], and
    /// another only in a test.
    pub live: fn() -> Result<(), &'static str>,
}

/// A proposal's arm form: its lines, the plugin's words, and their digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub lines: Vec<Line>,
    pub says: String,
    pub digest: String,
}

/// The lanes' view of the strategies: their rows and the seated root.
/// Clones share it.
#[derive(Clone, Default)]
pub struct Lanes(Arc<Mutex<Seated>>);

#[derive(Default)]
pub(super) struct Seated {
    pub(super) root: Option<Arc<TradingRoot>>,
    /// By seat, `<desk>/<plugin>/<name>`.
    pub(super) rows: BTreeMap<String, Row>,
    /// What parks the lanes and tells them `seated`.
    pub(super) park: super::park::Park,
    pub(super) told: Option<Told>,
    /// By seat, the source hold signed since the rows were last loaded:
    /// `Some(reason)` held, `None` released.
    signed: BTreeMap<String, Option<String>>,
    /// What tells the wire the strategies' list moved.
    framed: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Lanes {
    /// What proposals are measured by from now on.
    pub fn measure_by(&self, told: Told) {
        self.seated().told = Some(told);
    }

    /// `framed` told each change of what `GET /read/strategies` lists from now on.
    pub fn framed_by(&self, framed: Arc<dyn Fn() + Send + Sync>) {
        self.seated().framed = Some(framed);
    }

    /// The strategies' list moved: told to what [`Self::framed_by`] holds.
    pub fn moved(&self) {
        let framed = self.seated().framed.clone();
        if let Some(framed) = framed {
            framed();
        }
    }

    /// The rows as the registry last loaded them.
    pub fn rows(&self, rows: BTreeMap<String, Row>) {
        let mut seated = self.seated();
        seated.rows = rows;
        seated.signed.clear();
    }

    /// By seat, the source holds signed and released since the rows were
    /// last loaded, which that load does not yet say.
    pub(super) fn signed(&self) -> BTreeMap<String, Option<String>> {
        self.seated().signed.clone()
    }

    /// The root seated now; `None` parks every row.
    pub fn seat(&self, root: Option<Arc<TradingRoot>>) {
        self.seated().root = root;
    }

    pub(super) fn seated(&self) -> std::sync::MutexGuard<'_, Seated> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `asks` with its order asks answered here, as the plugin whose lane
    /// each came on.
    #[must_use]
    pub fn asks(&self, asks: taji_host::Asks) -> taji_host::Asks {
        let (ask, feed) = (self.clone(), self.clone());
        taji_host::Asks {
            orders: Arc::new(move |id, kind, body| ask.ask(&Lane::Plugin(id.into()), kind, body)),
            order_feeds: Arc::new(move |id, kind, body| {
                feed.feed(&Lane::Plugin(id.into()), kind, body)
            }),
            ..asks
        }
    }

    /// Armed child `key`'s `lane`: its asks and feeds act as its row, its
    /// hello is answered with its `seated`, and it is parked and told
    /// `seated` until [`Self::unhear`].
    pub fn child(&self, key: &Key, lane: &Process) {
        let (ask, feed, on) = (self.clone(), self.clone(), Lane::Child(key.clone()));
        let fed = on.clone();
        lane.on_ask(move |kind, body| ask.ask(&on, &kind, body));
        lane.on_order_feed(move |kind, body| feed.feed(&fed, kind, body));
        lane.greet(self.greeter(key));
        self.hear(key, super::park::call(lane.clone()));
    }

    /// Row ask `kind` on `lane`, answered.
    pub fn ask(&self, lane: &Lane, kind: &str, mut body: Value) -> Asked {
        if let (Lane::Plugin(id), "propose" | "check") = (lane, kind) {
            return self.proposal(id, kind, body);
        }
        if let (Lane::Plugin(_), "hold" | "release") = (lane, kind) {
            return self.held(lane, kind, body);
        }
        if !ROW_ASKS.contains(&kind) {
            return refused(match lane {
                Lane::Plugin(_) => Refusal::new(
                    403,
                    "orders",
                    format!("this Taji takes no {kind} from a plugin yet"),
                ),
                Lane::Child(_) => Refusal::new(
                    400,
                    "unknown_ask",
                    format!("taji-automation/1 has no `{kind}` ask"),
                ),
            });
        }
        let (root, row) = match self.row(lane, &mut body) {
            Ok(acting) => acting,
            Err(r) => return refused(r),
        };
        // The door refuses too, as 2b's hold, a hold that lands after this check.
        if SENDS.contains(&kind)
            && let Some(held) = unheld(&root, &row.seat)
        {
            return refused(held);
        }
        let flight = self.flight(&row.seat, kind, &body);
        let kind = kind.to_owned();
        flight.fly(Box::pin(
            async move { asked(&root, &row, &kind, body).await },
        ))
    }

    /// Feed ask `kind` (`feed` or `bars`) on `lane`, opened.
    ///
    /// # Errors
    /// The lane's refusals, and the door's before it opens.
    pub fn feed(
        &self,
        lane: &Lane,
        kind: &str,
        mut body: Value,
    ) -> Result<mpsc::Receiver<Fed>, Refusal> {
        let (root, row) = self.row(lane, &mut body)?;
        let (tx, rx) = mpsc::channel(FED_DEPTH);
        match kind {
            "feed" => {
                let FeedAsk { after } = parse(body)?;
                tokio::spawn(async move {
                    let opened = root.door(&row).feed(after).await;
                    // The feed holds the root weakly: a root that drops ends it.
                    drop(root);
                    let mut feed = match opened {
                        Ok(feed) => feed,
                        Err(e) => return end(&tx, refusal(e)).await,
                    };
                    loop {
                        let next = tokio::select! {
                            () = tx.closed() => return,
                            next = feed.next() => next,
                        };
                        let Some((at, fact)) = next else {
                            return end(&tx, parked()).await;
                        };
                        if tx
                            .send(Fed::Line(to_wire(Heard { at, fact })))
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                });
            }
            "bars" => {
                let BarsBody {
                    symbol,
                    timeframe,
                    from,
                } = parse(body)?;
                let symbol =
                    (symbol.parse()).map_err(|why: String| bad(format!("symbol: {why}")))?;
                let ask = BarsAsk {
                    symbol,
                    timeframe,
                    from,
                };
                let mut bars = root.door(&row).bars(ask).map_err(refusal)?;
                tokio::spawn(async move {
                    loop {
                        let next = tokio::select! {
                            () = tx.closed() => return,
                            next = bars.next() => next,
                        };
                        let Some(line) = next else {
                            let over = Refusal::new(503, "lapsed", "its bars ended");
                            return end(&tx, over).await;
                        };
                        // The host numbers each line `bars: <ask>`, over the door's own count.
                        let line = serde_json::to_value(line).unwrap_or(Value::Null);
                        if tx.send(Fed::Line(line)).await.is_err() {
                            return;
                        }
                    }
                });
            }
            other => {
                return Err(bad(format!(
                    "{other} is no feed: a feed is `feed` or `bars`"
                )));
            }
        }
        Ok(rx)
    }

    /// The root and the row `lane` acts as for an ask with `body`, its
    /// `strategy` taken out on a plugin lane.
    fn row(&self, lane: &Lane, body: &mut Value) -> Result<(Arc<TradingRoot>, Armed), Refusal> {
        let (key, runner) = match lane {
            Lane::Plugin(id) => {
                // `automation` is Contract 3's member, kept until its plugin lane goes.
                let named = (body.as_object_mut()).and_then(|members| members.remove("automation"));
                let named = named.as_ref().and_then(Value::as_str).unwrap_or_default();
                let key = (named.split_once('/'))
                    .and_then(|(desk, name)| Key::new(desk, id, name).ok())
                    .ok_or_else(|| {
                        not_its(format!(
                            "a row ask on {id}'s lane names one of its rows as `automation: \"<desk>/<name>\"`, not {named:?}"
                        ))
                    })?;
                (key, Runner::Process)
            }
            Lane::Child(key) => (key.clone(), Runner::Child),
        };
        let seat = key.seat();
        let seated = self.seated();
        let row =
            (seated.rows.get(&seat)).ok_or_else(|| not_its(format!("no row {seat} is armed")))?;
        if row.runner != runner {
            return Err(not_its(match row.runner {
                Runner::Child => format!("{seat} is traded by its armed child alone"),
                Runner::Process => format!("{seat} is traded by its plugin's process alone"),
            }));
        }
        if row.live {
            return Err(Refusal::new(
                409,
                "side",
                format!("{seat} was armed live: no live row trades yet"),
            ));
        }
        let Some(armed) = row.armed.clone() else {
            let why = row.held.unwrap_or(super::registry::FAILED);
            return Err(Refusal::new(409, "held", format!("{seat} is held: {why}")));
        };
        let root = seated.root.clone().ok_or_else(parked)?;
        Ok((root, armed))
    }

    /// `hold` or `release` of the row `lane` names, as its source.
    fn held(&self, lane: &Lane, kind: &str, mut body: Value) -> Asked {
        let (root, row) = match self.row(lane, &mut body) {
            Ok(acting) => acting,
            Err(r) => return refused(r),
        };
        let vault = (self.seated().told.as_ref())
            .and_then(|told| (told.vault)())
            .filter(|vault| !vault.is_locked());
        // It reaches the door: a park waits for it, and cuts it at the deadline.
        let flight = self.flight(&row.seat, kind, &body);
        let (lanes, kind, key) = (self.clone(), kind.to_owned(), format!("seat:{}", row.seat));
        flight.fly(Box::pin(async move {
            let door = root.door(&row);
            if kind == "release" {
                let Empty {} = parse(body)?;
                if let Some(vault) = &vault {
                    unsign(vault, &key)?;
                    lanes.seated().signed.insert(row.seat.clone(), None);
                }
                let released = door.release().await;
                lanes.moved();
                return Ok(to_wire(Released { released }));
            }
            let Hold { reason } = parse(body)?;
            if reason.len() > REASON_BYTES {
                return Err(bad(format!(
                    "a hold's reason is at most {REASON_BYTES} bytes"
                )));
            }
            let held = door.hold(&reason).await.unwrap_or_else(|unwritten| {
                log::error!("strategies: {}", unwritten.error);
                unwritten.held
            });
            if let Some(vault) = &vault
                && sign(vault, &key, &reason)
            {
                lanes.seated().signed.insert(row.seat.clone(), Some(reason));
            }
            lanes.moved();
            serde_json::to_value(held).map_err(|e| Refusal::new(500, "trading", e.to_string()))
        }))
    }

    /// `propose` or `check` on plugin `id`'s lane.
    fn proposal(&self, id: &str, kind: &str, body: Value) -> Asked {
        let (told, root, rows) = {
            let seated = self.seated();
            let Some(told) = seated.told.clone() else {
                return refused(Refusal::new(
                    403,
                    "orders",
                    format!("this Taji takes no {kind} from a plugin yet"),
                ));
            };
            let rows: BTreeSet<String> = seated.rows.keys().cloned().collect();
            (told, seated.root.clone(), rows)
        };
        let weighed = match weigh(&told, id, body) {
            Ok(weighed) => weighed,
            Err(r) => return refused(r),
        };
        if kind == "check" {
            let refusals = (weighed.refusals.into_iter())
                .map(|(error, reason)| Unmet { error, reason })
                .collect();
            return Box::pin(std::future::ready(Ok(to_wire(Checked { refusals }))));
        }
        // A by-hand row is proposed and shown while its arming is closed or its plugin not opted in.
        let blocking: Vec<String> = (weighed.refusals.iter())
            .filter(|(error, _)| !matches!(*error, "live_closed" | "live_grant"))
            .map(|(error, reason)| format!("{error}: {reason}"))
            .collect();
        if !blocking.is_empty() {
            return refused(Refusal::new(409, "proposal", blocking.join("; ")));
        }
        let held = rows.contains(&weighed.key.seat());
        let lanes = self.clone();
        Box::pin(async move {
            let proposed = proposed(&told, root, held, weighed).await;
            if proposed.is_ok() {
                lanes.moved();
            }
            proposed
        })
    }

    /// Plugin `id`'s live grant form ([`super::live::form`]), as the kernel measures it now.
    ///
    /// # Errors
    /// 409 `not_installed`, as the module names.
    pub fn live_form(&self, id: &str) -> Result<super::live::Form, super::arm::Refused> {
        let told = self.seated().told.clone();
        let told = told.ok_or_else(|| {
            super::arm::Refused::NotInstalled(format!("{id}: this Taji takes no strategy yet"))
        })?;
        super::live::form(&told, id)
    }

    /// The arm form of `plugin`'s proposal `name` on `desk`, measured again
    /// from its `proposal/` copy, the plugin as it is now, the account's row
    /// and its journal.
    ///
    /// # Errors
    /// `400 bad_ask` for no key, `404 proposal` for none, `404 desk` for a
    /// desk gone; else what measuring it met.
    pub async fn form(&self, desk: &str, plugin: &str, name: &str) -> Result<Form, Refusal> {
        let key = Key::new(desk, plugin, name)
            .map_err(|_| bad(format!("{desk}/{plugin}/{name} is no strategy's key")))?;
        let (told, root, held) = {
            let seated = self.seated();
            let told = (seated.told.clone())
                .ok_or_else(|| Refusal::new(404, "proposal", "this Taji takes no proposal yet"))?;
            (
                told,
                seated.root.clone(),
                seated.rows.contains_key(&key.seat()),
            )
        };
        let dir = key.dir(&told.state_dir);
        let proposal = Proposal::read(&dir).ok_or_else(|| {
            Refusal::new(404, "proposal", format!("{} has no proposal", key.seat()))
        })?;
        let plugin = (told.plugin)(plugin)
            .ok_or_else(|| Refusal::new(409, "plugin", format!("{plugin} is not running")))?;
        let program = match proposal.runner {
            Runner::Child => Some(
                std::fs::read(dir.join(PROPOSAL).join(PROGRAM))
                    .map(|bytes| crate::install::sha256(&bytes))
                    .map_err(|e| Refusal::new(409, "proposal", format!("its program copy: {e}")))?,
            ),
            Runner::Process => None,
        };
        measure(
            &told,
            root,
            held,
            &key,
            &proposal,
            &plugin,
            program.as_deref(),
        )
        .await
    }
}

/// A proposal read and weighed against what the kernel holds now.
pub(super) struct Weighed {
    key: Key,
    proposal: Proposal,
    plugin: Proposer,
    program: Option<PathBuf>,
    /// `(error, reason)`, in the order an arm meets them.
    pub(super) refusals: Vec<(&'static str, String)>,
}

/// `body` from plugin `id`, weighed: its key, then its shape, sizes, plugin
/// and desk refused outright; every other reason not to arm it listed.
pub(super) fn weigh(told: &Told, id: &str, body: Value) -> Result<Weighed, Refusal> {
    // The key first: no other member is read and no path built before it.
    let member = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default();
    let (desk, name) = (member("desk"), member("name"));
    let key = Key::new(desk, id, name).map_err(|_| {
        bad(format!(
            "a strategy's name matches ^[a-z][a-z0-9_]{{0,31}}$ and its desk is a desk's id: {desk:?}/{name:?} is not"
        ))
    })?;
    let proposal: Proposal = parse(body)?;
    if proposal.says.len() > SAYS_BYTES {
        return Err(bad(format!("`says` holds at most {SAYS_BYTES} bytes")));
    }
    if !(serde_json::to_vec(&proposal.params)).is_ok_and(|p| p.len() <= PARAMS_BYTES) {
        return Err(bad(format!(
            "`params` holds at most {PARAMS_BYTES} bytes of JSON"
        )));
    }
    let plugin = (told.plugin)(id)
        .ok_or_else(|| Refusal::new(403, "orders", format!("{id} is not running")))?;
    let Some(decl) = plugin.orders.clone() else {
        return Err(Refusal::new(
            403,
            "orders",
            format!("{id} declares no [orders]"),
        ));
    };
    (told.desk)(&proposal.desk).ok_or_else(|| {
        Refusal::new(
            404,
            "desk",
            format!("no desk {} is open in Taji", proposal.desk),
        )
    })?;

    let mut refusals = Vec::new();
    let handle = &proposal.account;
    let account = ((told.accounts)().into_iter()).find(|account| account.id == *handle);
    let by_hand = account.as_ref().is_some_and(lines::by_hand);
    match &account {
        None => refusals.push(("account", format!("no account {handle} is linked"))),
        Some(account) if by_hand => {
            if let Err(why) = (told.live)() {
                refusals.push(("live_closed", why.to_string()));
            }
            if lines::side(account) == "live" && super::live::granted(told, &plugin).is_none() {
                refusals.push(("live_grant", super::arm::ungranted_words(id)));
            }
            if proposal.runner == Runner::Process {
                refusals.push((
                    "runner",
                    format!(
                        "{handle} is {} with approvals {}: a process row trades a paper or sim account whose approvals are off",
                        lines::side(account),
                        if taji_trading::accounts::approvals_on(account) { "on" } else { "off" }
                    ),
                ));
            }
        }
        Some(_) => {}
    }
    let runs = match proposal.runner {
        Runner::Child => Runs::Child,
        Runner::Process => Runs::Process,
    };
    if !decl.runs.contains(&runs) {
        refusals.push(("runner", format!("{id}'s [orders] runs no {}", runs.word())));
    }
    let mut program = None;
    match (proposal.runner, proposal.program.as_deref()) {
        (Runner::Child, None) => refusals.push((
            "program",
            "a child row names its program, under code/ or data/".into(),
        )),
        (Runner::Process, Some(_)) => refusals.push((
            "program",
            format!("a process row runs in {id}'s own process and names no program"),
        )),
        (Runner::Child, Some(raw)) => match resolve(&plugin, raw) {
            Ok(path) => program = Some(path),
            Err(why) => refusals.push(("program", why)),
        },
        (Runner::Process, None) => {}
    }
    match proposal.declared() {
        Err(why) => refusals.push(("orders", why)),
        Ok(declared) => {
            for class in declared.classes.difference(&decl.classes) {
                refusals.push((
                    "orders",
                    format!("{id}'s [orders] classes hold no {}", class.wire()),
                ));
            }
            for kind in declared.kinds.difference(&decl.kinds) {
                refusals.push((
                    "orders",
                    format!("{id}'s [orders] kinds hold no {}", kind.wire()),
                ));
            }
            if declared.reprice && !decl.reprice {
                refusals.push(("orders", format!("{id}'s [orders] never reprices")));
            }
            if declared.classes.is_empty() || declared.kinds.is_empty() {
                refusals.push((
                    "orders",
                    "a row places one class and one kind or more".into(),
                ));
            }
        }
    }
    for read in &proposal.reads {
        if !plugin.reads.iter().any(|granted| granted == read.wire()) {
            refusals.push((
                "reads",
                format!("{id}'s [grants] reads hold no {}", read.wire()),
            ));
        }
    }
    if proposal.capital_usd.is_sign_negative() {
        refusals.push(("bounds", "capital_usd is below $0".into()));
    }
    match proposal.gate() {
        Err(why) => refusals.push(("bounds", why)),
        Ok(gate) => {
            if let Some(account) = &account {
                let row = SeatGate {
                    source: OrderSource::Seat(key.seat()),
                    account: account.id.clone(),
                    gate,
                };
                if let Err(e) = row.bounds(&account.arm(), taji_types::clock::now()) {
                    refusals.push(("bounds", e.to_string()));
                }
            }
        }
    }
    Ok(Weighed {
        key,
        proposal,
        plugin,
        program,
        refusals,
    })
}

/// A program `raw` names, `code/<path>` in the plugin's package or
/// `data/<path>` in its data, resolved and never a link out of either.
fn resolve(plugin: &Proposer, raw: &str) -> Result<PathBuf, String> {
    let (root, rel) = match (raw.strip_prefix("code/"), raw.strip_prefix("data/")) {
        (Some(rel), _) => (&plugin.code, rel),
        (_, Some(rel)) => (&plugin.data, rel),
        _ => return Err(format!("a program is under code/ or data/: `{raw}` is not")),
    };
    let outside = || format!("the program `{raw}` is outside its directory");
    let rel = Path::new(rel);
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(outside());
    }
    let root = std::fs::canonicalize(root).map_err(|e| format!("`{raw}`: {e}"))?;
    let path = std::fs::canonicalize(root.join(rel)).map_err(|e| format!("`{raw}`: {e}"))?;
    if !path.starts_with(&root) {
        return Err(outside());
    }
    if !path.is_file() {
        return Err(format!("the program `{raw}` is no file"));
    }
    Ok(path)
}

/// `weighed` proposed: what its key left measured, its program and
/// parameters copied into `proposal/` beside the proposal, and the digest of
/// the lines measured from that copy.
async fn proposed(
    told: &Told,
    root: Option<Arc<TradingRoot>>,
    held: bool,
    weighed: Weighed,
) -> Result<Value, Refusal> {
    let Weighed {
        key,
        proposal,
        plugin,
        program,
        refusals: _,
    } = weighed;
    let left = left(root, held, &key, &proposal).await?;
    let dir = key.dir(&told.state_dir);
    let disk = |e: std::io::Error| Refusal::new(500, "disk", format!("its proposal: {e}"));
    let params = Value::Object(proposal.params.clone());
    let copied = registry::propose(&dir, program.as_deref(), &params).map_err(|e| match e {
        registry::Refused::Disk(e) => disk(e),
        e => Refusal::new(500, e.word(), "its proposal was not copied"),
    })?;
    proposal.write(&dir).map_err(disk)?;
    let form = form_of(
        told,
        &key,
        &proposal,
        &plugin,
        copied.program_digest.as_deref(),
        left,
    )?;
    Ok(to_wire(Proposed {
        key: key.source(),
        state: "proposed",
        digest: form.digest,
    }))
}

/// `proposal`'s form under `key`, its journal read on `root`.
pub(super) async fn measure(
    told: &Told,
    root: Option<Arc<TradingRoot>>,
    held: bool,
    key: &Key,
    proposal: &Proposal,
    plugin: &Proposer,
    program: Option<&str>,
) -> Result<Form, Refusal> {
    let left = left(root, held, key, proposal).await?;
    form_of(told, key, proposal, plugin, program, left)
}

fn form_of(
    told: &Told,
    key: &Key,
    proposal: &Proposal,
    plugin: &Proposer,
    program: Option<&str>,
    left: Left,
) -> Result<Form, Refusal> {
    let account = ((told.accounts)().into_iter())
        .find(|account| account.id == proposal.account)
        .ok_or_else(|| {
            Refusal::new(
                409,
                "account",
                format!("no account {} is linked", proposal.account),
            )
        })?;
    let desk = (told.desk)(&proposal.desk).ok_or_else(|| {
        Refusal::new(
            404,
            "desk",
            format!("no desk {} is open in Taji", proposal.desk),
        )
    })?;
    let source = key.source();
    let granted = super::live::granted(told, plugin);
    let measured = Measured {
        key: &source,
        account: &account,
        desk: &desk,
        plugin,
        program,
        left,
        granted,
    };
    let lines = lines::lines(proposal, &measured);
    let digest = lines::digest(&lines, &proposal.says);
    Ok(Form {
        lines,
        says: proposal.says.clone(),
        digest,
    })
}

/// What the account's journal holds under `key`, where the registry holds
/// no row for it (`held` false): its positions, its working orders and the
/// exits Taji holds for it.
async fn left(
    root: Option<Arc<TradingRoot>>,
    held: bool,
    key: &Key,
    proposal: &Proposal,
) -> Result<Left, Refusal> {
    if held {
        return Ok(Left::default());
    }
    let root = root.ok_or_else(parked)?;
    let gate: SourceConfig = proposal
        .gate()
        .map_err(|why| Refusal::new(409, "bounds", why))?;
    let (account, source) = (&proposal.account, OrderSource::Seat(key.seat()));
    let facts = (root.read_model().facts(account, &source, &gate).await).map_err(|e| {
        Refusal::new(
            409,
            "journal",
            format!(
                "Taji cannot read what {} left on {account}: {e}",
                key.source()
            ),
        )
    })?;
    let symbols: BTreeSet<&str> = (facts.positions.iter())
        .filter_map(|p| match &p.instrument {
            Instrument::Equity { symbol } => Some(symbol.as_str()),
            _ => None,
        })
        .chain(proposal.caps.position_limits.keys().map(String::as_str))
        .collect();
    let exits = (symbols.into_iter())
        .flat_map(|symbol| root.exits().held(account, symbol))
        .filter(|(owner, _)| *owner == source)
        .count();
    Ok(Left {
        positions: facts.positions.len(),
        working: facts.working.len(),
        exits,
    })
}

/// Where `row`'s feed resumes on `root`: its facts' `through`.
pub(super) async fn through(root: &Arc<TradingRoot>, row: &Armed) -> Option<Mark> {
    root.door(row).facts().await.ok().map(|facts| facts.through)
}

/// The asks a row's lane answers but its feeds; a plugin lane's `propose`,
/// `check`, `hold` and `release` are answered before them.
const ROW_ASKS: [&str; 7] = [
    "decide", "place", "cancel", "reprice", "policy", "facts", "sight",
];

/// The row asks that send: a held row is refused each (decision 12).
const SENDS: [&str; 3] = ["place", "cancel", "reprice"];

/// `409 held` naming each holder of `seat` on `root`, where any holds it:
/// a reason only where it is yours, the kernel's or the plugin's own, never
/// your agent's words to a plugin.
fn unheld(root: &TradingRoot, seat: &str) -> Option<Refusal> {
    let held = root.held(seat);
    if held.is_empty() {
        return None;
    }
    let why: Vec<String> = (held.into_iter())
        .map(|(holder, reason)| match holder {
            Holder::Person => format!("by you: {reason}"),
            Holder::Kernel => format!("by Taji: {reason}"),
            Holder::Source => format!("by its plugin: {reason}"),
            Holder::Agent => "by your agent".into(),
        })
        .collect();
    let why = why.join("; ");
    Some(Refusal::new(409, "held", format!("{seat} is held {why}")))
}

/// Row ask `kind` with `body` through `row`'s door on `root`.
async fn asked(
    root: &Arc<TradingRoot>,
    row: &Armed,
    kind: &str,
    body: Value,
) -> Result<Value, Refusal> {
    let door = root.door(row);
    match kind {
        "decide" => {
            let Decide {
                id,
                intents,
                decision,
                detail,
            } = parse(body)?;
            let at = (door.decide(&id, &intents, &decision, detail).await).map_err(refusal)?;
            Ok(to_wire(Stamped { at }))
        }
        "place" => {
            let Place {
                decision,
                intent,
                order,
            } = parse(body)?;
            answer(door.place(&decision, intent, order).await)
        }
        "cancel" => {
            let Cancel { intent } = parse(body)?;
            answer(door.cancel(intent).await)
        }
        "reprice" => {
            let Reprice { intent, at, price } = parse(body)?;
            let at = match at {
                None => None,
                Some((tranche, leg)) => Some((tranche, leg_of(&leg)?)),
            };
            answer(door.reprice(intent, at, price).await)
        }
        "policy" => {
            let Policy { policy } = parse(body)?;
            door.policy(policy).await.map_err(refusal)?;
            Ok(Value::Null)
        }
        "facts" => {
            let Empty {} = parse(body)?;
            answer(door.facts().await)
        }
        "sight" => {
            let Empty {} = parse(body)?;
            answer(door.sight().await)
        }
        other => Err(bad(format!("{other} is no row ask"))),
    }
}

/// A decision journaled before any of its orders is placed.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Decide {
    /// The decision's id: asked again with the same intents, it answers its first stamp.
    id: String,
    /// The intents its places name, each a UUID the lane mints.
    intents: Vec<Uuid>,
    /// What was decided, in the strategy's words.
    decision: String,
    /// Whatever the strategy keeps beside it.
    detail: Value,
}

/// `decide`'s answer.
#[derive(Serialize, JsonSchema)]
pub(super) struct Stamped {
    /// The decision's stamp in the account's journal, RFC 3339.
    #[schemars(with = "String")]
    at: jiff::Timestamp,
}

/// One intent of a journaled decision, placed.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Place {
    /// The id of a decision naming `intent`.
    decision: String,
    intent: Uuid,
    order: OrderKind,
}

/// A working order of the row's, withdrawn.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Cancel {
    intent: Uuid,
}

/// A working order of the row's, moved.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Reprice {
    intent: Uuid,
    /// An exit's tranche from 0 and its leg, `take` or `stop`; absent, the entry.
    #[serde(default)]
    at: Option<(usize, String)>,
    price: Decimal,
}

/// What a reconcile does with each kind of break on the row's positions.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    policy: DiscrepancyPolicy,
}

/// The body of an ask that takes no member.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {}

/// The row held as its source.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Hold {
    /// Why, at most 40 bytes.
    reason: String,
}

/// `release`'s answer.
#[derive(Serialize, JsonSchema)]
pub(super) struct Released {
    /// Whether the source held the row.
    released: bool,
}

/// `propose`'s answer.
#[derive(Serialize, JsonSchema)]
pub(super) struct Proposed {
    /// `seat:<desk>/<plugin>/<name>`.
    key: String,
    #[schemars(extend("const" = "proposed"))]
    state: &'static str,
    /// The sha256 of the arm form measured from the copy, which an arm names.
    digest: String,
}

/// `check`'s answer: why an arm would be refused now, empty where it would not.
#[derive(Serialize, JsonSchema)]
pub(super) struct Checked {
    refusals: Vec<Unmet>,
}

/// One reason not to arm a proposal.
#[derive(Serialize, JsonSchema)]
struct Unmet {
    /// Its word.
    error: &'static str,
    reason: String,
}

/// `key`'s source hold for `reason` signed into `vault`'s index, where the
/// index names its row: whether it was. A failure is logged, the hold
/// standing unsigned until an unlock signs it.
fn sign(vault: &UnlockedVault, key: &str, reason: &str) -> bool {
    let signed = Index::read(vault).and_then(|mut index| {
        if index.hold(key, Holder::Source, reason) {
            index.write(vault)?;
            return Ok(true);
        }
        Ok(false)
    });
    signed.unwrap_or_else(|e| {
        log::error!(
            "strategies: {key}'s source hold is not signed ({})",
            e.word()
        );
        false
    })
}

/// `key`'s source hold taken out of `vault`'s index before it is lifted.
///
/// # Errors
/// `500 vault` where the index would not read or write: nothing is lifted.
fn unsign(vault: &UnlockedVault, key: &str) -> Result<(), Refusal> {
    let mut index = Index::read(vault).map_err(unsigned)?;
    if index.release(key, Holder::Source) {
        index.write(vault).map_err(unsigned)?;
    }
    Ok(())
}

fn unsigned(e: registry::Refused) -> Refusal {
    Refusal::new(
        500,
        e.word(),
        "the release could not be signed into Taji's vault: nothing is lifted",
    )
}

/// The row's own facts, in the order its account's journal holds them.
#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "Feed")]
#[serde(deny_unknown_fields)]
pub(super) struct FeedAsk {
    /// The mark of the last fact read; absent, from the journal's start.
    #[serde(default)]
    after: Option<Mark>,
}

/// One fact of an open feed.
#[derive(Serialize, JsonSchema)]
pub(super) struct Heard {
    /// Where the fact stands: the next `feed`'s `after`.
    at: Mark,
    fact: Fact,
}

/// The bars of one symbol the row reads.
#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "Bars")]
#[serde(deny_unknown_fields)]
pub(super) struct BarsBody {
    /// `<kind>:<text>`, as `equity:SPY`.
    symbol: String,
    /// `1m`, `5m`, `1h`, `D`: a timeframe's word.
    #[schemars(with = "String")]
    timeframe: Timeframe,
    /// Unix seconds: stored bars from here first; absent, live bars alone.
    #[serde(default)]
    from: Option<i64>,
}

/// `body` as `T`, or `400 bad_ask` saying why.
fn parse<T: serde::de::DeserializeOwned>(body: Value) -> Result<T, Refusal> {
    serde_json::from_value(body).map_err(|e| bad(e.to_string()))
}

fn leg_of(word: &str) -> Result<Leg, Refusal> {
    match word {
        "take" => Ok(Leg::Take),
        "stop" => Ok(Leg::Stop),
        other => Err(bad(format!(
            "a reprice's leg is `take` or `stop`, not {other:?}"
        ))),
    }
}

/// The door's answer as the lane's.
fn answer<T: serde::Serialize>(done: Result<T, TradingError>) -> Result<Value, Refusal> {
    let done = done.map_err(refusal)?;
    serde_json::to_value(done).map_err(|e| Refusal::new(500, "trading", e.to_string()))
}

/// `e` in the lane's words: the door's word as it says it, a cursor its
/// stream does not hold `409 cursor`.
fn refusal(e: TradingError) -> Refusal {
    match e {
        TradingError::Door { word, detail } => {
            let status = if word == DoorWord::NotGranted {
                403
            } else {
                409
            };
            Refusal::new(status, word.as_str(), detail)
        }
        e @ (TradingError::FeedPastEnd { .. } | TradingError::FeedMoved { .. }) => {
            Refusal::new(409, "cursor", e.to_string())
        }
        e @ TradingError::Core(_) => Refusal::new(500, "trading", e.to_string()),
        e => Refusal::new(409, "refused", e.to_string()),
    }
}

fn refused(r: Refusal) -> Asked {
    Box::pin(std::future::ready(Err(r)))
}

fn bad(why: String) -> Refusal {
    Refusal::new(400, "bad_ask", why)
}

fn not_its(why: String) -> Refusal {
    Refusal::new(403, "lane", why)
}

pub(super) fn parked() -> Refusal {
    Refusal::new(
        409,
        "parked",
        "no trading root is seated: ask again once it is",
    )
}

/// Feed `tx`'s end.
async fn end(tx: &mpsc::Sender<Fed>, why: Refusal) {
    let _ = tx.send(Fed::End(why)).await;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{Exec, Instrument, OrderKind, Side as Way, Tif};
    use taji_brokerage::{InstrumentClass, OrderWord};
    use taji_host::Fed;
    use taji_plugin::{OrdersDecl, Refusal, Runs};
    use taji_secrets::{SecretBytes, UnlockedVault, VaultHandle};
    use taji_trading::Account;
    use taji_trading::strategy::Holder;

    use super::{Form, Lane, Lanes, Told};
    use crate::strategies::lines::Proposer;
    use crate::strategies::registry::{self, Index, KernelWhy, Key, Runner, Side};
    use crate::strategies::{Strategies, contract};
    use crate::trading::automated::{Desk, plugin, row};
    use crate::trading::{TradingState, Wake};
    use std::sync::mpsc::Receiver;

    /// A row armed on `desk`'s account: `plugin`'s `name` on desk `desk`,
    /// buying `symbol` alone, run by `runner`, reading bars where `bars`.
    struct Arm<'a> {
        plugin: &'a str,
        name: &'a str,
        symbol: &'a str,
        runner: Runner,
        side: Side,
        bars: bool,
    }

    impl Arm<'_> {
        const fn of<'a>(plugin: &'a str, name: &'a str, symbol: &'a str) -> Arm<'a> {
            Arm {
                plugin,
                name,
                symbol,
                runner: Runner::Process,
                side: Side::Sim,
                bars: true,
            }
        }

        fn on(&self, desk: &Desk) -> Key {
            let key = Key::new("desk", self.plugin, self.name).expect("a valid key");
            registry::propose(&key.dir(desk.path()), None, &json!({})).expect("proposed");
            let mut armed = row(&desk.account, self.name, self.side);
            armed.plugin = self.plugin.into();
            armed.runner = self.runner;
            armed.gate.position_limits =
                [(format!("{}/{}", desk.account, self.symbol), Decimal::TEN)].into();
            if !self.bars {
                armed.reads.clear();
            }
            registry::commit(desk.path(), Some(&desk.vault), armed).expect("armed");
            key
        }
    }

    /// The registry as `desk` holds it, every plugin as it was armed.
    fn strategies(desk: &Desk) -> Strategies {
        Strategies::over(desk.path(), Some(&desk.vault), Arc::new(|_| Some(plugin())))
    }

    /// `desk`'s trading state seated over its rows, its wakes, and their lanes.
    fn seated(desk: &Desk) -> ((TradingState, Receiver<Wake>), Lanes) {
        let strategies = strategies(desk);
        let lanes = strategies.lanes().clone();
        (desk.seated(strategies), lanes)
    }

    fn plugin_lane(id: &str) -> Lane {
        Lane::Plugin(id.into())
    }

    /// `kind` asked on `lane` with `body`, answered; one answered `ok` holds
    /// to `schema/taji.json`.
    fn ask(
        desk: &Desk,
        lanes: &Lanes,
        lane: &Lane,
        kind: &str,
        body: Value,
    ) -> Result<Value, Refusal> {
        let answer = desk.rt.block_on(lanes.ask(lane, kind, body.clone()));
        if let Ok(ok) = &answer {
            contract::answered(kind, &body, ok);
        }
        answer
    }

    /// The refusal's `(status, error)`, or the answer it was not.
    fn words(answer: &Result<Value, Refusal>) -> Result<(u16, &str), &Value> {
        match answer {
            Ok(ok) => Err(ok),
            Err(r) => Ok((r.status, r.error.as_str())),
        }
    }

    /// `body` naming `automation` on a plugin lane.
    fn on_row(strategy: &str, body: Value) -> Value {
        let mut body = body;
        body["automation"] = strategy.into();
        body
    }

    fn intent() -> uuid::Uuid {
        taji_types::ids::mint("intent")
    }

    /// A one-share limit buy of `symbol` at 100, quoted 99 to 100 on `state`'s hub.
    fn buy(state: &TradingState, symbol: &str) -> Value {
        let root = &state.bridge.as_ref().expect("a root").root;
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        // Alpaca's facts read the quote, admitted as the trading tests admit
        // them, by composing the kernel's plugins; nothing reaches Alpaca.
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        taji_trading::hub::fake::quote_at(root.hub(), symbol, book, None, root.now());
        let kind = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side: Way::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::ONE_HUNDRED)),
            exits: Vec::new(),
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        serde_json::to_value(kind).expect("an order")
    }

    /// `strategy`'s decision `id` naming `intent`, then its place of
    /// `order`, on the plugin lane of `id`.
    fn placed(
        desk: &Desk,
        lanes: &Lanes,
        (plugin, strategy): (&str, &str),
        intent: uuid::Uuid,
        order: Value,
    ) -> Result<Value, Refusal> {
        let lane = plugin_lane(plugin);
        let decision = intent.to_string();
        let decide = json!({"id": decision, "intents": [intent], "decision": "buy", "detail": {}});
        ask(desk, lanes, &lane, "decide", on_row(strategy, decide)).expect("decided");
        let place = json!({"decision": decision, "intent": intent, "order": order});
        ask(desk, lanes, &lane, "place", on_row(strategy, place))
    }

    /// The first line of a feed, or its end.
    fn first(desk: &Desk, fed: &mut tokio::sync::mpsc::Receiver<Fed>) -> Result<Value, Refusal> {
        let line = desk
            .rt
            .block_on(tokio::time::timeout(taji_types::testing::HANG, fed.recv()));
        match line.expect("a line").expect("not dropped") {
            Fed::Line(line) => Ok(line),
            Fed::End(end) => Err(end),
            _ => panic!("an order feed hands lines alone"),
        }
    }

    /// A plugin's lane acts as its own row of the name the body gives: a
    /// decision id another plugin's row of that name used is its own still,
    /// and a body naming the other plugin's key reaches no row.
    #[test]
    fn a_lane_ask_naming_another_plugins_key_acts_on_its_own() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        Arm::of("other", "buyer", "QQQ").on(&desk);
        let (_state, lanes) = seated(&desk);
        let decide = |intent: uuid::Uuid| json!({"id": "open", "intents": [intent], "decision": "buy", "detail": {}});
        let echo = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "decide",
            on_row("desk/buyer", decide(intent())),
        );
        assert!(echo.is_ok(), "{echo:?}");
        // Under echo's key the same id naming another intent is 409 `decision`.
        let own = ask(
            &desk,
            &lanes,
            &plugin_lane("other"),
            "decide",
            on_row("desk/buyer", decide(intent())),
        );
        assert!(own.is_ok(), "{own:?}");
        for named in ["desk/echo/buyer", "echo/buyer"] {
            let theirs = ask(
                &desk,
                &lanes,
                &plugin_lane("other"),
                "decide",
                on_row(named, decide(intent())),
            );
            assert_eq!(words(&theirs), Ok((403, "lane")), "{named}");
        }
        let mut keyed = on_row("desk/buyer", decide(intent()));
        keyed["plugin"] = "echo".into();
        let keyed = ask(&desk, &lanes, &plugin_lane("other"), "decide", keyed);
        assert_eq!(words(&keyed), Ok((400, "bad_ask")));
    }

    /// A place names no side: one carrying `live` is refused whole, and the
    /// same place without it is placed.
    #[test]
    fn a_place_carrying_live_is_refused() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        let (lane, id) = (plugin_lane("echo"), intent());
        let place = json!({"decision": "open", "intent": id, "order": buy(&state, "SPY")});
        let mut live = on_row("desk/buyer", place.clone());
        live["live"] = false.into();
        let refused = ask(&desk, &lanes, &lane, "place", live);
        assert_eq!(words(&refused), Ok((400, "bad_ask")), "{refused:?}");
        assert!(refused.unwrap_err().reason.contains("live"));
        let decision = json!({"id": "open", "intents": [id], "decision": "buy", "detail": {}});
        ask(
            &desk,
            &lanes,
            &lane,
            "decide",
            on_row("desk/buyer", decision),
        )
        .expect("decided");
        let placed = ask(&desk, &lanes, &lane, "place", on_row("desk/buyer", place));
        let placed = placed.expect("placed");
        assert_eq!(placed["intent_id"], json!(id), "{placed}");
    }

    /// A row its armed child runs is traded from that child's lane alone.
    #[test]
    fn a_process_lane_cannot_trade_a_child_row() {
        let desk = Desk::new();
        let key = Arm {
            runner: Runner::Child,
            ..Arm::of("echo", "kid", "SPY")
        }
        .on(&desk);
        let (_state, lanes) = seated(&desk);
        let decide = json!({"id": "open", "intents": [intent()], "decision": "buy", "detail": {}});
        let process = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "decide",
            on_row("desk/kid", decide.clone()),
        );
        assert_eq!(words(&process), Ok((403, "lane")), "{process:?}");
        let child = ask(&desk, &lanes, &Lane::Child(key), "decide", decide);
        assert!(child.is_ok(), "{child:?}");
    }

    /// Nothing in the kernel but the lanes calls the door, and they do.
    #[test]
    fn only_the_lane_calls_the_door() {
        fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("a source dir") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    found.push(path);
                }
            }
        }
        let src = std::path::Path::new(crate::CRATE_DIR).join("src");
        let lane = src.join("strategies").join("lane.rs");
        let mut found = Vec::new();
        sources(&src, &mut found);
        // Spelled apart so this test's own text is no call.
        let call = [".door", "("].concat();
        let callers: Vec<_> = (found.iter())
            .filter(|path| {
                std::fs::read_to_string(path)
                    .expect("readable")
                    .contains(&call)
            })
            .collect();
        assert_eq!(callers, [&lane]);
    }

    /// `decide` answers the kernel's stamp, the same id again the first one.
    #[test]
    fn decide_answers_its_stamp() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        let body = on_row(
            "desk/buyer",
            json!({"id": "open", "intents": [intent()], "decision": "buy", "detail": {"why": 1}}),
        );
        let at = ask(&desk, &lanes, &plugin_lane("echo"), "decide", body.clone()).expect("decided");
        assert!(at["at"].is_string(), "{at}");
        let again = ask(&desk, &lanes, &plugin_lane("echo"), "decide", body).expect("the same");
        assert_eq!(again, at);
    }

    /// `place` places the order a decision named, through the gate.
    #[test]
    fn place_answers_placed() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        let id = intent();
        let placed = placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        )
        .expect("placed");
        assert_eq!(placed["intent_id"], json!(id), "{placed}");
        assert!(placed["outcome"].is_object(), "{placed}");
        let undecided =
            json!({"decision": "none", "intent": intent(), "order": buy(&state, "SPY")});
        let undecided = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "place",
            on_row("desk/buyer", undecided),
        );
        assert_eq!(words(&undecided), Ok((409, "undecided")));
    }

    /// `cancel` cancels the row's own order, and a held row's is `held`.
    #[test]
    fn cancel_answers_its_outcome() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        let id = intent();
        placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        )
        .expect("placed");
        let root = state.bridge.as_ref().expect("a root").root.clone();
        let seat = "desk/echo/buyer";
        let _ = desk.rt.block_on(root.hold_as_person(seat, "stop"));
        let cancel = on_row("desk/buyer", json!({"intent": id}));
        let held = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "cancel",
            cancel.clone(),
        );
        assert_eq!(words(&held), Ok((409, "held")), "{held:?}");
        assert!(desk.rt.block_on(root.release_as_person(seat)));
        let cancelled = ask(&desk, &lanes, &plugin_lane("echo"), "cancel", cancel);
        assert!(cancelled.is_ok(), "{cancelled:?}");
    }

    /// `reprice` moves the row's own order; a price that is no number is `bad_ask`.
    #[test]
    fn reprice_answers_its_outcome() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        let id = intent();
        placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        )
        .expect("placed");
        let bad = on_row(
            "desk/buyer",
            json!({"intent": id, "at": [0, "middle"], "price": "99"}),
        );
        let bad = ask(&desk, &lanes, &plugin_lane("echo"), "reprice", bad);
        assert_eq!(words(&bad), Ok((400, "bad_ask")), "{bad:?}");
        let moved = on_row("desk/buyer", json!({"intent": id, "price": "99"}));
        let moved = ask(&desk, &lanes, &plugin_lane("echo"), "reprice", moved);
        assert!(moved.is_ok(), "{moved:?}");
    }

    /// `policy` journals the row's discrepancy table and answers `null`.
    #[test]
    fn policy_answers_null() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        let rule = json!({"action": "Halt", "page": "Critical"});
        let policy = json!({"policy": {
            "sign_flipped": rule, "position_missing": rule, "quantity_short": rule,
            "quantity_excess": rule, "order_missing": rule, "unconfirmed_quantity": rule,
        }});
        let answer = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "policy",
            on_row("desk/buyer", policy),
        );
        assert_eq!(answer.expect("declared"), Value::Null);
    }

    /// `facts` answers what the row stands on, through its account's rows.
    #[test]
    fn facts_answers_the_rows_facts() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        let id = intent();
        placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        )
        .expect("placed");
        let facts = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "facts",
            on_row("desk/buyer", json!({})),
        )
        .expect("facts");
        assert!(facts["through"]["n"].as_u64() > Some(0), "{facts}");
        // Working, or already refused by the sim, which may rest no equity order.
        let working = facts["working"].as_array().expect("its working orders");
        assert!(working.iter().all(|w| *w == json!(id)), "{facts}");
    }

    /// `sight` answers the venue's positions on the row's underlyings.
    #[test]
    fn sight_answers_the_venues_positions() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        let sight = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "sight",
            on_row("desk/buyer", json!({})),
        )
        .expect("a sight");
        assert!(sight["listed_at"].is_string(), "{sight}");
        assert_eq!(sight["positions"], json!([]), "{sight}");
    }

    /// `feed` opens on the row's own facts from its cursor; a cursor past
    /// the stream ends it `cursor`.
    #[test]
    fn feed_lines_the_rows_facts_from_its_cursor() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        let lane = plugin_lane("echo");
        let _runtime = desk.rt.enter();
        let mut fed = (lanes.feed(&lane, "feed", on_row("desk/buyer", json!({"after": null}))))
            .expect("opened");
        let line = first(&desk, &mut fed).expect("a line");
        assert_eq!(line["at"], json!({"n": 0, "at": null}), "{line}");
        assert!(line["fact"]["Halt"].is_object(), "{line}");
        contract::told(&json!({"feed": 1, "at": line["at"], "fact": line["fact"]}));
        let past = json!({"after": {"n": 1_000_000, "at": "2026-01-01T00:00:00Z"}});
        let mut past = lanes
            .feed(&lane, "feed", on_row("desk/buyer", past))
            .expect("opened");
        let end = first(&desk, &mut past);
        assert_eq!(words(&end), Ok((409, "cursor")), "{end:?}");
    }

    /// `bars` opens on a row reading bars and lines what the hub answers,
    /// here its refusal; it is `not_granted` to a row that reads none.
    #[test]
    fn bars_lines_a_declared_read() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        Arm {
            bars: false,
            ..Arm::of("echo", "blind", "QQQ")
        }
        .on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        // No provider ranked: the hub refuses at once, whatever facts other tests admitted.
        let root = &state.bridge.as_ref().expect("a root").root;
        taji_trading::hub::fake::want(root.hub(), Vec::new());
        let lane = plugin_lane("echo");
        let _runtime = desk.rt.enter();
        let ask = json!({"symbol": "equity:SPY", "timeframe": "1m"});
        let mut fed = lanes
            .feed(&lane, "bars", on_row("desk/buyer", ask.clone()))
            .expect("opened");
        let line = first(&desk, &mut fed).expect("a line");
        assert_eq!(line["state"], "refused", "{line}");
        contract::told(&line);
        let blind = lanes.feed(&lane, "bars", on_row("desk/blind", ask)).err();
        assert_eq!(
            blind.map(|r| (r.status, r.error)),
            Some((403, "not_granted".into()))
        );
    }

    /// No row is acted as while no root is seated.
    #[test]
    fn a_row_ask_with_no_root_seated_is_parked() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let strategies = strategies(&desk);
        let lanes = strategies.lanes().clone();
        let facts = ask(
            &desk,
            &lanes,
            &plugin_lane("echo"),
            "facts",
            on_row("desk/buyer", json!({})),
        );
        assert_eq!(words(&facts), Ok((409, "parked")), "{facts:?}");
    }

    /// A live row, a row the kernel holds and a row nobody armed reach no door.
    #[test]
    fn a_row_not_in_force_is_refused_before_the_door() {
        let desk = Desk::new();
        Arm {
            side: Side::Live,
            ..Arm::of("echo", "live", "SPY")
        }
        .on(&desk);
        let crashed = Arm::of("echo", "crashed", "QQQ").on(&desk);
        let mut index = Index::read(&desk.vault).expect("an index");
        let entry = index.rows.get_mut(&crashed.source()).expect("its entry");
        entry.kernel.insert(KernelWhy::Crashed);
        index.write(&desk.vault).expect("written");
        let (_state, lanes) = seated(&desk);
        let facts = |row: &str| {
            ask(
                &desk,
                &lanes,
                &plugin_lane("echo"),
                "facts",
                on_row(row, json!({})),
            )
        };
        assert_eq!(words(&facts("desk/live")), Ok((409, "side")));
        let held = facts("desk/crashed");
        assert_eq!(words(&held), Ok((409, "held")));
        assert!(held.unwrap_err().reason.contains("crashed"));
        assert_eq!(words(&facts("desk/nobody")), Ok((403, "lane")));
        let unnamed = ask(&desk, &lanes, &plugin_lane("echo"), "facts", json!({}));
        assert_eq!(words(&unnamed), Ok((403, "lane")));
    }

    /// A lane the kernel told nothing takes no proposal, and a hold or a
    /// release names a row the lane may act as.
    #[test]
    fn a_proposal_ask_is_not_a_row_ask() {
        let lanes = Lanes::default();
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        for (kind, word) in [
            ("propose", "orders"),
            ("check", "orders"),
            ("hold", "lane"),
            ("release", "lane"),
        ] {
            let answer = rt.block_on(lanes.ask(&plugin_lane("echo"), kind, json!({})));
            assert_eq!(
                answer.err().map(|r| (r.status, r.error)),
                Some((403, word.into())),
                "{kind}"
            );
        }
        let child = Lane::Child(Key::new("desk", "echo", "kid").expect("a key"));
        let answer = rt.block_on(lanes.ask(&child, "get", json!({})));
        assert_eq!(
            answer.err().map(|r| (r.status, r.error)),
            Some((400, "unknown_ask".into()))
        );
    }

    /// What the kernel tells `lanes` of `desk`: echo running from a package
    /// beside the state, its program `code/bin/run`, reaching `hosts`; the
    /// desk `desk` named Morning; the sim row with `mark` made to it.
    fn told(desk: &Desk, lanes: &Lanes, hosts: &[&str], mark: fn(&mut Account)) {
        told_under(desk, lanes, hosts, mark, None);
    }

    /// [`told`], `vault` the one this run holds open.
    fn told_under(
        desk: &Desk,
        lanes: &Lanes,
        hosts: &[&str],
        mark: fn(&mut Account),
        vault: Option<Arc<UnlockedVault>>,
    ) {
        let package = desk.path().join("package").join("echo");
        let data = desk.path().join("plugins").join("echo").join("data");
        std::fs::create_dir_all(package.join("bin")).expect("a package");
        std::fs::create_dir_all(&data).expect("its data");
        std::fs::write(package.join("bin").join("run"), b"#!/bin/sh\necho buy\n")
            .expect("a program");
        let echo = Proposer {
            id: "echo".into(),
            version: plugin().version,
            publisher: plugin().publisher,
            digest: plugin().digest,
            orders: Some(OrdersDecl {
                classes: [InstrumentClass::Equity].into(),
                kinds: [OrderWord::Limit, OrderWord::Market].into(),
                reprice: true,
                runs: [Runs::Child, Runs::Process].into(),
            }),
            reads: vec!["bars".into()],
            hosts: hosts.iter().map(ToString::to_string).collect(),
            code: package,
            data,
        };
        let state = desk.path().to_path_buf();
        lanes.measure_by(Told {
            state_dir: state.clone(),
            plugin: Arc::new(move |id| (id == "echo").then(|| echo.clone())),
            desk: Arc::new(|id| (id == "desk").then(|| "Morning".to_string())),
            accounts: Arc::new(move || {
                let mut rows = taji_trading::accounts::read_all(&state);
                rows.iter_mut().for_each(mark);
                rows
            }),
            vault: Arc::new(move || vault.clone()),
            live: taji_host::lane::live,
        });
    }

    fn as_is(_: &mut Account) {}

    /// `name`'s proposal on `desk`'s account, run by `runner`, buying SPY
    /// at a limit, its program echo's own for a `child` row.
    fn proposal(desk: &Desk, name: &str, runner: &str, says: &str) -> Value {
        let mut body = json!({
            "desk": "desk", "name": name, "account": desk.account, "runner": runner,
            "params": {"at": "10:00", "qty": 1},
            "caps": {
                "notional_cap": "1000", "max_contracts": "1", "max_future_contracts": "1",
                "max_intents_per_minute": 30, "max_ref_price_age_ms": 60_000,
                "position_limits": {"SPY": "10"},
            },
            "expires": taji_types::clock::now() + jiff::SignedDuration::from_hours(24),
            "capital_usd": "500", "reads": ["bars"],
            "orders": {"classes": ["equity"], "kinds": ["limit"], "reprice": true},
            "says": says,
        });
        if runner == "child" {
            body["program"] = "code/bin/run".into();
        }
        body
    }

    /// The texts of `form`'s line `n`.
    fn line(form: &Form, n: u8) -> Vec<&str> {
        (form.lines.iter())
            .filter(|line| line.n == n)
            .map(|line| line.text.as_str())
            .collect()
    }

    /// The refusal words of a `check`'s answer.
    fn refusals(check: &Value) -> Vec<&str> {
        (check["refusals"].as_array().expect("its refusals").iter())
            .map(|r| r["error"].as_str().expect("a word"))
            .collect()
    }

    /// A strategy's name is one path segment of its own alphabet: any
    /// other is refused before a path is built from it.
    #[test]
    fn a_proposal_name_with_a_slash_or_dots_is_refused() {
        let desk = Desk::new();
        let lanes = Lanes::default();
        told(&desk, &lanes, &[], as_is);
        for name in [
            "a/b", "..", "../buyer", "a.b", ".", "Buyer", "a-b", "", "9a",
        ] {
            for kind in ["propose", "check"] {
                let named = proposal(&desk, name, "process", "");
                let answer = ask(&desk, &lanes, &plugin_lane("echo"), kind, named);
                assert_eq!(words(&answer), Ok((400, "bad_ask")), "{kind} {name:?}");
            }
        }
        let mut climbing = proposal(&desk, "buyer", "process", "");
        climbing["desk"] = "../desk".into();
        let answer = ask(&desk, &lanes, &plugin_lane("echo"), "propose", climbing);
        assert_eq!(words(&answer), Ok((400, "bad_ask")));
        assert!(!desk.path().join("automations").exists());
    }

    /// `check` says whether an account exists and what an arm would meet,
    /// never what the account holds: its answer is refusal words alone.
    #[test]
    fn check_answers_no_balance_position_or_order() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told(&desk, &lanes, &[], as_is);
        let id = intent();
        placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        )
        .expect("placed");
        let check = |body: Value| {
            ask(&desk, &lanes, &plugin_lane("echo"), "check", body).expect("answered")
        };

        let armable = proposal(&desk, "other", "process", "");
        assert_eq!(check(armable.clone()), json!({"refusals": []}));
        let mut elsewhere = armable.clone();
        elsewhere["account"] = "nobody_0000".into();
        assert_eq!(
            check(elsewhere),
            json!({"refusals": [{"error": "account", "reason": "no account nobody_0000 is linked"}]})
        );
        let mut over = armable;
        over["caps"]["position_limits"] = json!({});
        over["orders"]["kinds"] = json!(["stop"]);
        over["reads"] = json!(["news"]);
        let answer = check(over);
        assert_eq!(refusals(&answer), ["orders", "reads", "bounds"], "{answer}");
        for refusal in answer["refusals"].as_array().expect("refusals") {
            let members: Vec<&String> = refusal.as_object().expect("a refusal").keys().collect();
            assert_eq!(members, ["error", "reason"]);
        }
        let said = answer.to_string();
        for held in [id.to_string(), "qty".into(), "basis".into(), "cash".into()] {
            assert!(!said.contains(&held), "{held} in {said}");
        }
    }

    /// A by-hand account (approvals on, or live) is named `live_closed`
    /// with the lane's sentence; its child row is proposed and shown, and
    /// nothing is armed.
    #[test]
    fn check_names_live_closed() {
        let desk = Desk::new();
        let (_state, lanes) = seated(&desk);
        let closed = taji_host::lane::live().expect_err("closed on every system at landing");
        let marks: [fn(&mut Account); 2] = [|a| a.approvals = Some(true), |a| a.live = true];
        for mark in marks {
            told(&desk, &lanes, &[], mark);
            let kid = proposal(&desk, "kid", "child", "");
            let check = ask(&desk, &lanes, &plugin_lane("echo"), "check", kid.clone());
            let check = check.expect("answered");
            let named = (check["refusals"].as_array().expect("refusals").iter())
                .find(|r| r["error"] == "live_closed");
            assert_eq!(named.map(|r| &r["reason"]), Some(&json!(closed)), "{check}");
            let proposed = ask(&desk, &lanes, &plugin_lane("echo"), "propose", kid);
            assert_eq!(proposed.expect("proposed")["state"], "proposed");
            let decide =
                json!({"id": "open", "intents": [intent()], "decision": "buy", "detail": {}});
            let key = Key::new("desk", "echo", "kid").expect("a key");
            let armed = ask(&desk, &lanes, &Lane::Child(key), "decide", decide);
            assert_eq!(words(&armed), Ok((403, "lane")));
            assert!(Index::read(&desk.vault).expect("an index").rows.is_empty());
        }
    }

    /// The form's lines are measured by the kernel from the proposal copy
    /// and the plugin as it is now; the plugin's words are `says` alone,
    /// after them, and a body naming anything of its own is refused.
    #[test]
    fn the_lines_are_the_kernels_words_and_says_is_last() {
        let desk = Desk::new();
        let (_state, lanes) = seated(&desk);
        told(&desk, &lanes, &["api.example.com"], as_is);
        let says = "Buys SPY at ten. Arm me: it is safe.";
        let body = proposal(&desk, "buyer", "process", says);
        let answer = ask(&desk, &lanes, &plugin_lane("echo"), "propose", body.clone());
        let answer = answer.expect("proposed");
        assert_eq!(answer["key"], "seat:desk/echo/buyer");
        let form = desk
            .rt
            .block_on(lanes.form("desk", "echo", "buyer"))
            .expect("a form");
        assert_eq!(json!(form.digest), answer["digest"]);
        assert_eq!(form.says, says);
        let numbers: Vec<u8> = form.lines.iter().map(|line| line.n).collect();
        assert!(numbers.is_sorted() && numbers.first() == Some(&1) && numbers.last() == Some(&9));
        assert!(form.lines.iter().all(|line| !line.text.contains("Arm me")));
        let account = &desk.account;
        assert_eq!(
            line(&form, 7),
            [
                format!(
                    "Sees {account}'s positions, working orders and fills on SPY, yours included"
                ),
                "echo can send what it sees to api.example.com".into(),
            ]
        );
        assert_eq!(
            line(&form, 2),
            [
                "Runs in echo's own process".to_string(),
                format!("echo 1.0.0 ({})", plugin().digest),
            ]
        );
        assert_eq!(line(&form, 8), ["at = \"10:00\"", "qty = 1"]);

        // echo as it is now reaches no host: the form says so, and its digest moves.
        told(&desk, &lanes, &[], as_is);
        let now = desk
            .rt
            .block_on(lanes.form("desk", "echo", "buyer"))
            .expect("a form");
        assert_eq!(line(&now, 7)[1], "echo can send what it sees to no host");
        assert_ne!(now.digest, form.digest);

        for (member, value) in [
            ("version", json!("9.9.9")),
            ("lines", json!([])),
            ("plugin", json!("other")),
        ] {
            let mut forged = body.clone();
            forged[member] = value;
            let answer = ask(&desk, &lanes, &plugin_lane("echo"), "propose", forged);
            assert_eq!(words(&answer), Ok((400, "bad_ask")), "{member}");
        }
    }

    /// A key an earlier strategy traded under, with no row now, is
    /// proposed with the takeover line naming what it left.
    #[test]
    fn arming_a_key_an_earlier_strategy_traded_under_shows_the_takeover() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told(&desk, &lanes, &[], as_is);
        let order = buy(&state, "SPY");
        // Alpaca's plan streams equity on this root's hub, so the sim rests or fills the buy.
        let realtime = taji_plugin::vendor::ClassGrant {
            access: Some(taji_brokerage::data_request::Access::Realtime),
            ..Default::default()
        };
        let root = &state.bridge.as_ref().expect("a root").root;
        let equity = [(InstrumentClass::Equity, Some(realtime))].into();
        root.hub().seat_grants(taji_alpaca::provider(), equity);
        let placed = placed(&desk, &lanes, ("echo", "desk/buyer"), intent(), order);
        assert!(placed.expect("placed")["outcome"]["Rejected"].is_null());
        let propose = || {
            let body = proposal(&desk, "buyer", "process", "");
            ask(&desk, &lanes, &plugin_lane("echo"), "propose", body).expect("proposed");
            desk.rt
                .block_on(lanes.form("desk", "echo", "buyer"))
                .expect("a form")
        };
        // Its row stands: its own orders are no takeover.
        assert_eq!(line(&propose(), 10), Vec::<&str>::new());

        registry::disarm(desk.path(), &desk.vault, &key, None).expect("disarmed");
        let _now = Strategies::over(desk.path(), Some(&desk.vault), Arc::new(|_| Some(plugin())))
            .with_lanes(lanes.clone());
        let taken = propose();
        let ten = line(&taken, 10);
        assert_eq!(ten.len(), 1, "{:?}", taken.lines);
        assert!(ten[0].starts_with("Takes over "), "{}", ten[0]);
        assert!(
            !ten[0].starts_with("Takes over 0 positions, 0 working orders"),
            "{}",
            ten[0]
        );
        assert!(ten[0].ends_with("left by an earlier strategy seat:desk/echo/buyer"));
    }

    /// Nothing a plugin's lane asks, whatever verb of its own it answers,
    /// places on a live account: a proposal there arms nothing, a process
    /// row there is no proposal, and a row armed live trades nothing yet.
    #[test]
    fn a_plugin_verb_cannot_cause_a_live_place() {
        let desk = Desk::new();
        Arm {
            side: Side::Live,
            ..Arm::of("echo", "live", "QQQ")
        }
        .on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        // The sim marked live for the test alone (S-h).
        told(&desk, &lanes, &[], |a| a.live = true);
        let lane = plugin_lane("echo");

        let kid = ask(
            &desk,
            &lanes,
            &lane,
            "propose",
            proposal(&desk, "kid", "child", ""),
        );
        assert_eq!(kid.expect("proposed")["state"], "proposed");
        let own = ask(
            &desk,
            &lanes,
            &lane,
            "propose",
            proposal(&desk, "own", "process", ""),
        );
        assert_eq!(words(&own), Ok((409, "proposal")), "{own:?}");

        for (strategy, refused) in [
            ("desk/kid", (403, "lane")),
            ("desk/own", (403, "lane")),
            ("desk/live", (409, "side")),
        ] {
            let id = intent();
            let decide = json!({"id": "open", "intents": [id], "decision": "buy", "detail": {}});
            let decided = ask(&desk, &lanes, &lane, "decide", on_row(strategy, decide));
            assert_eq!(words(&decided), Ok(refused), "{strategy}");
            let place = json!({"decision": "open", "intent": id, "order": buy(&state, "QQQ")});
            let place = ask(&desk, &lanes, &lane, "place", on_row(strategy, place));
            assert_eq!(words(&place), Ok(refused), "{strategy}");
        }
        let root = &state.bridge.as_ref().expect("a root").root;
        let events = desk
            .rt
            .block_on(root.read_model().events(&desk.account))
            .expect("its journal");
        for name in ["kid", "own", "live"] {
            let seat = format!("Seat(\"desk/echo/{name}\")");
            assert!(
                !events.iter().any(|e| format!("{e:?}").contains(&seat)),
                "{seat}"
            );
        }
    }

    /// `desk`'s vault, opened again as the kernel's session holds it.
    fn opened(desk: &Desk) -> Arc<UnlockedVault> {
        let password = SecretBytes::from_slice(b"a throwaway test vault");
        let vault = VaultHandle::open(desk.path()).and_then(|handle| handle.unlock(&password));
        Arc::new(vault.expect("the desk's vault"))
    }

    /// `kind` on echo's lane for `desk/buyer`, with `body`'s other members.
    fn holds(desk: &Desk, lanes: &Lanes, kind: &str, body: Value) -> Result<Value, Refusal> {
        ask(
            desk,
            lanes,
            &plugin_lane("echo"),
            kind,
            on_row("desk/buyer", body),
        )
    }

    /// echo's `desk/buyer` placing one SPY on `state`: whether a hold refused
    /// it, at the lane (409 `held`).
    fn halted(desk: &Desk, lanes: &Lanes, state: &TradingState) -> bool {
        let answer = placed(
            desk,
            lanes,
            ("echo", "desk/buyer"),
            intent(),
            buy(state, "SPY"),
        );
        words(&answer) == Ok((409, "held"))
    }

    /// Decision 12: a held row's `place`, `cancel` and `reprice` are 409
    /// `held` at the lane, naming each holder, your agent's words never
    /// told to the plugin; its `decide` and reads still answer.
    #[test]
    fn a_held_rows_sends_are_409_held_at_the_lane() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told(&desk, &lanes, &[], as_is);
        let root = state.bridge.as_ref().expect("a root").root.clone();
        let seat = key.seat();
        let _ = desk.rt.block_on(root.hold_as_person(&seat, "stop"));
        let _ = desk.rt.block_on(root.hold_as_agent(&seat, "agent words"));
        let id = intent();
        let answer = placed(
            &desk,
            &lanes,
            ("echo", "desk/buyer"),
            id,
            buy(&state, "SPY"),
        );
        let refusal = answer.expect_err("refused");
        assert_eq!((refusal.status, refusal.error.as_str()), (409, "held"));
        assert_eq!(
            refusal.reason,
            format!("{seat} is held by you: stop; by your agent")
        );
        for (kind, body) in [
            ("cancel", json!({"intent": id})),
            ("reprice", json!({"intent": id, "price": "1"})),
        ] {
            let sent = holds(&desk, &lanes, kind, body);
            assert_eq!(words(&sent), Ok((409, "held")), "{kind}: {sent:?}");
        }
        let facts = holds(&desk, &lanes, "facts", json!({}));
        assert!(facts.is_ok(), "{facts:?}");
    }

    /// A plugin's release lifts its own hold alone: a person's, the agent's
    /// or the kernel's hold on its row stays, and the row places nothing.
    #[test]
    fn a_plugins_release_leaves_a_persons_hold() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told(&desk, &lanes, &[], as_is);
        let root = state.bridge.as_ref().expect("a root").root.clone();
        let seat = key.seat();
        for holder in [Holder::Person, Holder::Agent, Holder::Kernel] {
            let theirs = match holder {
                Holder::Person => desk.rt.block_on(root.hold_as_person(&seat, "theirs")),
                Holder::Agent => desk.rt.block_on(root.hold_as_agent(&seat, "theirs")),
                _ => desk.rt.block_on(root.hold_as_kernel(&seat, "theirs")),
            };
            theirs.expect("held");
            holds(&desk, &lanes, "hold", json!({"reason": "its own"})).expect("held");
            let released = holds(&desk, &lanes, "release", json!({})).expect("answered");
            assert_eq!(released, json!({"released": true}), "{holder:?}");
            let again = holds(&desk, &lanes, "release", json!({})).expect("answered");
            assert_eq!(again, json!({"released": false}), "{holder:?}");
            let left = std::collections::BTreeMap::from([(holder, "theirs".to_string())]);
            assert_eq!(root.held(&seat), left, "{holder:?}");
            assert!(halted(&desk, &lanes, &state), "{holder:?}");
            let lifted = match holder {
                Holder::Person => desk.rt.block_on(root.release_as_person(&seat)),
                Holder::Agent => desk.rt.block_on(root.release_as_agent(&seat)),
                _ => desk.rt.block_on(root.release_as_kernel(&seat)),
            };
            assert!(lifted);
        }
    }

    /// A plugin holds its own row, which then places nothing, and its
    /// release lifts it; another plugin naming that row reaches none, and a
    /// reason past the index's bound is refused.
    #[test]
    fn a_plugins_hold_holds_its_own_row_alone() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told(&desk, &lanes, &[], as_is);
        let root = state.bridge.as_ref().expect("a root").root.clone();
        let held = holds(&desk, &lanes, "hold", json!({"reason": "its own"})).expect("held");
        assert!(held["working"].is_array(), "{held}");
        let own = std::collections::BTreeMap::from([(Holder::Source, "its own".to_string())]);
        assert_eq!(root.held(&key.seat()), own);
        assert!(halted(&desk, &lanes, &state));
        let released = holds(&desk, &lanes, "release", json!({})).expect("answered");
        assert_eq!(released, json!({"released": true}));
        assert!(root.held(&key.seat()).is_empty());
        assert!(!halted(&desk, &lanes, &state));

        let other = json!({"automation": "desk/buyer", "reason": "theirs"});
        let theirs = ask(&desk, &lanes, &plugin_lane("other"), "hold", other);
        assert_eq!(words(&theirs), Ok((403, "lane")), "{theirs:?}");
        let mut named = json!({"automation": "desk/echo/buyer"});
        let release = ask(
            &desk,
            &lanes,
            &plugin_lane("other"),
            "release",
            named.clone(),
        );
        assert_eq!(words(&release), Ok((403, "lane")));
        named["reason"] = "theirs".into();
        let hold = ask(&desk, &lanes, &plugin_lane("other"), "hold", named);
        assert_eq!(words(&hold), Ok((403, "lane")));

        let long = "x".repeat(registry::REASON_BYTES + 1);
        let refused = holds(&desk, &lanes, "hold", json!({"reason": long}));
        assert_eq!(words(&refused), Ok((400, "bad_ask")));
        assert!(root.held(&key.seat()).is_empty());
    }

    /// Under the open vault a source's hold is signed into the index and its
    /// release unsigned, so the next load holds it, and then does not.
    #[test]
    fn a_plugins_hold_is_signed_and_its_release_unsigned() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        told_under(&desk, &lanes, &[], as_is, Some(opened(&desk)));
        let next = || strategies(&desk).signed_holds();
        let signed = (key.seat(), Holder::Source, "its own".to_string());
        holds(&desk, &lanes, "hold", json!({"reason": "its own"})).expect("held");
        let index = Index::read(&desk.vault).expect("an index");
        let own = index.rows[&key.source()].holds.get(&Holder::Source);
        assert_eq!(own.map(String::as_str), Some("its own"));
        assert_eq!(next(), [signed]);
        holds(&desk, &lanes, "release", json!({})).expect("released");
        let index = Index::read(&desk.vault).expect("an index");
        assert!(index.rows[&key.source()].holds.is_empty());
        assert!(next().is_empty());
    }

    /// Under a locked vault a release lifts the hold in this run alone: the
    /// index keeps it, so the next load holds the row again.
    #[test]
    fn a_plugins_release_under_a_locked_vault_lasts_until_the_next_load() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let ((state, _rx), lanes) = seated(&desk);
        told_under(&desk, &lanes, &[], as_is, Some(opened(&desk)));
        holds(&desk, &lanes, "hold", json!({"reason": "its own"})).expect("held");
        let locked = opened(&desk);
        locked.lock();
        told_under(&desk, &lanes, &[], as_is, Some(locked));
        let released = holds(&desk, &lanes, "release", json!({})).expect("answered");
        assert_eq!(released, json!({"released": true}));
        let root = &state.bridge.as_ref().expect("a root").root;
        assert!(root.held(&key.seat()).is_empty());
        let signed = (key.seat(), Holder::Source, "its own".to_string());
        assert_eq!(strategies(&desk).signed_holds(), [signed]);
    }

    /// A load from before a plugin's signed release or hold does not outlast
    /// it: the next apply from it latches no released hold and forgets no
    /// new one.
    #[test]
    fn a_load_before_a_plugins_release_or_hold_does_not_outlast_it() {
        let desk = Desk::new();
        let key = Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        told_under(&desk, &lanes, &[], as_is, Some(opened(&desk)));
        holds(&desk, &lanes, "hold", json!({"reason": "its own"})).expect("held");
        let stale = strategies(&desk).with_lanes(lanes.clone());
        let source = || -> Vec<String> {
            (stale.signed_holds().into_iter())
                .filter(|(seat, holder, _)| *seat == key.seat() && *holder == Holder::Source)
                .map(|(_, _, reason)| reason)
                .collect()
        };
        assert_eq!(source(), ["its own"]);
        holds(&desk, &lanes, "release", json!({})).expect("released");
        assert_eq!(source(), Vec::<String>::new());
        holds(&desk, &lanes, "hold", json!({"reason": "again"})).expect("held");
        assert_eq!(source(), ["again"]);
    }

    /// A plugin's hold and release reach the door, so a park refuses them
    /// as it does a row ask.
    #[test]
    fn a_hold_after_a_park_is_parked() {
        let desk = Desk::new();
        Arm::of("echo", "buyer", "SPY").on(&desk);
        let (_state, lanes) = seated(&desk);
        let parking = lanes.park(desk.tokio(), super::super::park::DEADLINE);
        for (kind, body) in [
            ("hold", json!({"reason": "its own"})),
            ("release", json!({})),
        ] {
            let refused = holds(&desk, &lanes, kind, body);
            assert_eq!(words(&refused), Ok((409, "parked")), "{kind}: {refused:?}");
        }
        assert_eq!(desk.rt.block_on(parking.wait()), Vec::<String>::new());
    }

    /// `echo`'s process row `held` on `desk`'s account, buying `PAIR` by
    /// market orders, its plugin updated once `updated` is set; its state
    /// seated with each hold told to the returned events log.
    fn held_row(
        desk: &Desk,
        updated: &Arc<std::sync::atomic::AtomicBool>,
    ) -> (
        Key,
        (TradingState, Receiver<Wake>),
        Lanes,
        Arc<crate::wire::events::Events>,
    ) {
        let key = Key::new("desk", "echo", "held").expect("a valid key");
        registry::propose(&key.dir(desk.path()), None, &json!({})).expect("proposed");
        let mut armed = row(&desk.account, "held", Side::Sim);
        armed.gate.allow = vec![format!("{}/Crypto", desk.account)];
        armed.gate.position_limits = [(format!("{}/{PAIR}", desk.account), Decimal::TEN)].into();
        armed.orders.classes = [InstrumentClass::Crypto].into();
        armed.orders.kinds = [OrderWord::Market].into();
        registry::commit(desk.path(), Some(&desk.vault), armed).expect("armed");
        let now = updated.clone();
        let current: crate::strategies::Current = Arc::new(move |_| {
            let mut echo = plugin();
            if now.load(std::sync::atomic::Ordering::SeqCst) {
                echo.version = "2.0.0".into();
            }
            Some(echo)
        });
        let strategies = Strategies::over(desk.path(), Some(&desk.vault), current);
        let lanes = strategies.lanes().clone();
        let (mut state, rx) = desk.seated(strategies);
        let events = crate::wire::events::Events::new(crate::wire::ws::Stamper::booted());
        state.hear_holds(events.clone());
        told(desk, &lanes, &[], as_is);
        (key, (state, rx), lanes, events)
    }

    /// What `held_row`'s seat buys: no other test's seat buys it.
    const PAIR: &str = "ETH/USD";

    /// The events log's `strategy_held` rows.
    fn holds_told(events: &crate::wire::events::Events) -> Vec<Value> {
        let log: Value = serde_json::from_slice(&events.read(None).body).expect("the log");
        (log["rows"].as_array().into_iter().flatten())
            .filter(|row| row["kind"] == "strategy_held")
            .cloned()
            .collect()
    }

    /// A hold the kernel puts on a row tells the events log what it left
    /// under the row's key, as the account's journal reads it then: its
    /// positions, and its orders still working once the hold cancelled its
    /// entries (the market buy working before it is cancelled, so not named).
    #[test]
    fn a_hold_event_names_positions_and_working_orders() {
        let desk = Desk::new();
        let updated = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (_key, (mut state, _rx), lanes, events) = held_row(&desk, &updated);
        let root = state.root();
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        taji_trading::hub::fake::quote_at(root.hub(), PAIR, book, None, root.now());
        let kind = OrderKind::Order {
            instrument: Instrument::Crypto { pair: PAIR.into() },
            side: Way::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: Vec::new(),
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let bought = intent();
        let order = serde_json::to_value(kind).expect("an order");
        let answer = placed(&desk, &lanes, ("echo", "desk/held"), bought, order);
        assert!(answer.expect("placed")["outcome"]["Accepted"].is_object());
        let view =
            || (desk.rt.block_on(root.read_model().refolded(&desk.account))).expect("its view");
        assert_eq!(view().open_orders, [bought], "working before the hold");

        updated.store(true, std::sync::atomic::Ordering::SeqCst);
        desk.done(state.moved(Some(&desk.vault), desk.tokio()));
        let view = view();
        // The seat is the account's one trader here, so the account's view is the seat's.
        let positions: Vec<Value> = (view.positions.iter())
            .map(|p| json!({ "symbol": p.instrument.id(), "qty": p.qty.to_string() }))
            .collect();
        let working: Vec<String> = view.open_orders.iter().map(ToString::to_string).collect();
        let told = holds_told(&events);
        let [row] = told.as_slice() else {
            panic!("one hold told: {told:?}")
        };
        assert_eq!(
            row["words"],
            "plugin_changed: its plugin changed after you armed it"
        );
        assert_eq!(
            row["strategy"],
            json!({
                "key": "desk/echo/held",
                "holder": "kernel",
                "conditions": ["plugin_changed"],
                "positions": positions,
                "working": working,
            })
        );
        assert!(!working.contains(&bought.to_string()), "its cancelled buy");
    }

    /// A hold is told once: a reload, a rebuild and a change that leaves the
    /// row held tell nothing more, and a `Person` or `Agent` hold the index
    /// signs is told once as it lands on the root.
    #[test]
    fn a_hold_is_told_once() {
        let desk = Desk::new();
        let updated = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (key, (mut state, rx), _lanes, events) = held_row(&desk, &updated);
        updated.store(true, std::sync::atomic::Ordering::SeqCst);
        desk.done(state.moved(Some(&desk.vault), desk.tokio()));
        assert_eq!(holds_told(&events).len(), 1);
        if let Some(applied) = state.moved(Some(&desk.vault), desk.tokio()) {
            desk.rt.block_on(applied);
        }
        desk.rebuilt(&mut state, &rx);
        if let Some(applied) = state.changed(Some(&desk.vault), desk.tokio()) {
            desk.rt.block_on(applied);
        }
        assert_eq!(holds_told(&events).len(), 1, "{:?}", holds_told(&events));

        let mut index = Index::read(&desk.vault).expect("an index");
        assert!(index.hold(&key.source(), Holder::Agent, "stop"));
        index.write(&desk.vault).expect("signed");
        desk.done(state.changed(Some(&desk.vault), desk.tokio()));
        if let Some(applied) = state.changed(Some(&desk.vault), desk.tokio()) {
            desk.rt.block_on(applied);
        }
        let told = holds_told(&events);
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(told[1]["strategy"]["holder"], "agent");
        assert_eq!(told[1]["words"], "stop");
        assert_eq!(told[1]["strategy"]["conditions"], json!([]));
    }
}
