//! Strategies: rows a process plugin proposed and you armed, each a source
//! that places orders on one account inside what you armed. The rows, their
//! copies and the vault's index of them are [`registry`]'s; [`Strategies`]
//! holds what the last load made of them for the trading root: the rows in
//! force at every build, and the holds the vault and the Kernel conditions
//! state (decision 11). Its [`lane::Lanes`] answer the rows' asks: each load
//! tells them the rows, and the trading state the root seated; [`park`]
//! parks them before a root drops and tells them `seated` after; its
//! [`armed::Children`] run each row in force that a child trades. [`arm`]
//! arms a proposal on the form a person read; a row of an account whose
//! approvals are on, not armed by hand, is held `approvals_on`, signed into
//! the vault's index, until an arm on the by-hand sheet token. [`halt`]
//! holds or disarms a row as its caller; [`Strategies::resume`] lifts your
//! and your agent's holds and the conditions a resume may lift, under the
//! by-hand rule as an arm is; your agent's lifts its own hold alone, and
//! parks for your approval where the row is by hand or you hold it. [`answered`] answers each
//! of the four verbs and their form as the wire asks them. A plugin
//! disabled or not seated holds its rows `plugin_off`, as a brokerage this
//! launch left out (turned off) holds the rows on its accounts, and one whose own
//! process turned off its `process` rows; an uninstall
//! ([`registry::disarm_plugin`]) and a desk delete ([`Strategies::desk_deleted`])
//! disarm theirs, each told as it leaves; the loop's sweep every [`SWEEP`]
//! holds a row past its expiry `expired`. Each of these takes the row out
//! of force, which cancels its entries, leaves its exits and ends its child.
//!
//! Known gap: a desk deleted under a locked vault leaves its keys in the
//! vault's index until the unlock takes them out. Until then this run keeps
//! them out of force whatever files reappear, but a restart before that
//! unlock forgets them: with the vault locked from the delete through the
//! restart, someone with write access to the state dir who put back a
//! copied `row.json` and `snapshot/` would see them verify at the unlock.

pub mod arm;
pub mod armed;
mod callers;
#[cfg(test)]
pub(crate) mod contract;
pub mod halt;
pub mod lane;
pub mod lines;
pub mod live;
pub mod park;
pub mod registry;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use taji_brokerage::OrderSource;
use taji_host::child::Off;
use taji_secrets::UnlockedVault;
use taji_trading::SeatGate;
use taji_trading::strategy::{Armed, Declared, Holder, Side};

use crate::wire::Reply;
use crate::wire::events::{StrategyHold, StrategyHolder};
use crate::wire::strategies::Asked;
use lane::Lanes;
use registry::{FAILED, Index, KernelWhy, Key, Loaded, Plugin, Verified};

/// A plugin as it is now, by id: what a row's `plugin_digest` and version are
/// held to; `None` where the kernel cannot say, which holds the row.
pub type Current = Arc<dyn Fn(&str) -> Option<Plugin> + Send + Sync>;

/// The registry as the kernel last loaded it.
pub struct Strategies {
    /// `None` reads no row: a recording's, or a state with no root.
    state_dir: Option<PathBuf>,
    current: Current,
    loaded: Vec<Loaded>,
    /// Whether a load changed what [`Self::in_force`] or the holds say since
    /// [`Self::take_changed`] last asked.
    changed: bool,
    /// The lanes acting as these rows.
    lanes: Lanes,
    /// The armed children of its rows.
    children: armed::Children,
    /// The event-made conditions (`crashed`, `plugin_off`, `approvals_on`) no
    /// open vault has signed yet: held here, and signed into the index at the
    /// next load under an open vault. A Taji restart before then forgets them:
    /// every row then loads held `vault_locked` until the unlock, whose load
    /// measures `plugin_off` and `approvals_on` again, and a crashed child is
    /// started anew, its five exits counted again before it can hold its row
    /// once more. Only a sim account's approvals switch under a locked vault,
    /// so only its rows lose an `approvals_on` its approvals no longer show.
    unsigned: BTreeMap<Key, BTreeSet<KernelWhy>>,
    /// The conditions measured off a row's child, by seat, with the row MAC
    /// they were measured on: only arming the row again lifts them.
    measured: BTreeMap<String, (String, BTreeSet<KernelWhy>)>,
    /// The Kernel conditions each row's hold was last put on the root on, by
    /// seat: a hold event names a row only when it gains one.
    told: BTreeMap<String, BTreeSet<KernelWhy>>,
    /// By account handle, whether its approvals were on as last read
    /// trusted: a row there not armed by hand gains `approvals_on`.
    approvals: BTreeMap<String, bool>,
    /// The holds a resume lifted, by seat, that the next change puts on the
    /// root: the index states them no more.
    releases: Vec<(String, Holder)>,
    /// The seats whose row left the registry (a disarm): once the next
    /// change has taken them out of force, every hold on each goes too.
    gone: BTreeSet<String>,
    /// The keys a desk delete under a locked vault removed, which the index
    /// still names: no file of theirs puts them back in force, and the
    /// unlock takes them out of the index, file or none. A restart before
    /// that unlock forgets them (the module's known gap).
    deleted: BTreeSet<Key>,
    /// Why a row is leaving, by seat, where the kernel said ([`DESK_DELETED`]).
    leave: BTreeMap<String, &'static str>,
    /// The `Kernel` holds the next change puts on rows that left with no
    /// hold of yours or your agent's: each cancels their entries and is told.
    leaving: Vec<Hold>,
    /// The wall clock a row's expiry is read against.
    clock: Clock,
    /// Each plugin's live grant as the last load under an open vault read
    /// it; `None` since a load under a locked one.
    grants: Option<BTreeMap<String, registry::LiveGrant>>,
    /// The plugins whose grant a clear under a locked vault dropped, which
    /// the next load under an open one drops from the index.
    ungranted: BTreeSet<String>,
    /// The brokerages this launch left out, their plugins recorded turned
    /// off when it opened ([`crate::install::off`]).
    venues_off: BTreeSet<String>,
    /// By account handle, those on a brokerage in `venues_off`: a row
    /// there is held `plugin_off`.
    accounts_off: BTreeSet<String>,
}

/// What reads the wall clock: [`taji_types::clock::now`] but in a test.
pub type Clock = Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>;

/// How often the loop sweeps the rows for one past its expiry
/// ([`Strategies::swept`]), on a clock a suspend stops: so a wake past an
/// expiry is swept within this.
pub const SWEEP: std::time::Duration = std::time::Duration::from_secs(60);

/// The hold a row of a deleted desk leaves under.
pub const DESK_DELETED: &str = "desk_deleted: its desk was deleted";
/// The hold a row of an uninstalled plugin leaves under.
pub const UNINSTALLED: &str = "uninstalled: its plugin was uninstalled";
/// The hold a row whose `row.json` went otherwise leaves under.
pub const REMOVED: &str = "removed: its row is gone";

/// A hold to put on the seated root and tell as an `strategy_held` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub seat: String,
    pub account: String,
    pub holder: StrategyHolder,
    pub reason: String,
    /// The row's Kernel conditions, all of them, for a `Kernel` hold.
    pub conditions: Vec<KernelWhy>,
}

/// What a resume lifted, and what still holds its row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resumed {
    /// `seat:<desk>/<plugin>/<name>`.
    pub key: String,
    /// The holds it lifted: yours, your agent's.
    pub released: Vec<Holder>,
    /// The conditions it lifted.
    pub lifted: Vec<KernelWhy>,
    /// The conditions that still hold it: only arming lifts them.
    pub conditions: Vec<KernelWhy>,
    /// Its plugin's own hold, which no resume lifts.
    pub source: Option<String>,
}

/// What your approval of your agent's resume is asked over: the row as armed
/// then, your hold's and your agent's reasons (the vault's index and the
/// trading root together) and its conditions. Any of it moved since is
/// [`arm::Refused::Changed`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeOver {
    pub armed_at: jiff::Timestamp,
    pub person: Option<String>,
    pub agent: Option<String>,
    pub conditions: BTreeSet<KernelWhy>,
}

/// A strategy verb answered off the kernel's loop.
#[derive(Debug)]
pub enum Answered {
    /// The answer as it stands.
    Now(Reply),
    /// The answer once the registry loaded again (an arm, a halt, a
    /// disarm), each of `told` told as an `strategy_held` row.
    Loaded {
        reply: Reply,
        told: Vec<(Hold, StrategyHold)>,
    },
    /// A resume, made and answered on the kernel's loop
    /// ([`Strategies::resume`]); `over` what your approval was asked over.
    Resume {
        key: Key,
        by: registry::ArmBy,
        over: Option<ResumeOver>,
    },
    /// A live grant set or cleared, made and answered on the kernel's loop
    /// ([`Strategies::grant`]).
    Grant {
        id: String,
        on: bool,
        digest: Option<String>,
        hand: bool,
    },
}

/// `asked` answered as the wire says it, on `lanes`.
pub async fn answered(lanes: &Lanes, asked: Asked) -> Answered {
    use crate::wire::strategies as wire;
    let loaded = |reply, told: Option<(Hold, StrategyHold)>| Answered::Loaded {
        reply,
        told: told.into_iter().collect(),
    };
    match asked {
        Asked::Sheet { desk, id, name } => {
            Answered::Now(wire::sheet(lanes.sheet(&desk, &id, &name).await))
        }
        Asked::Arm {
            desk,
            id,
            name,
            digest,
            by,
            over,
        } => match lanes.arm((&desk, &id, &name), &digest, by, over).await {
            Ok(armed) => loaded(wire::armed(Ok(armed)), None),
            refused => Answered::Now(wire::armed(refused)),
        },
        Asked::Halt {
            desk,
            id,
            name,
            by,
            reason,
        } => match lanes.halt((&desk, &id, &name), by, reason).await {
            Ok(mut halted) => {
                let told = halted.told.take();
                loaded(wire::halted(Ok(halted)), told)
            }
            refused => Answered::Now(wire::halted(refused)),
        },
        Asked::Disarm { desk, id, name, by } => match lanes.disarm((&desk, &id, &name), by).await {
            Ok(mut disarmed) => {
                let told = disarmed.told.take();
                loaded(wire::disarmed(Ok(disarmed)), told)
            }
            refused => Answered::Now(wire::disarmed(refused)),
        },
        Asked::LiveForm { id } => Answered::Now(wire::live_form(lanes.live_form(&id))),
        Asked::Grant {
            id,
            on,
            digest,
            hand,
        } => Answered::Grant {
            id,
            on,
            digest,
            hand,
        },
        Asked::Resume {
            desk,
            id,
            name,
            by,
            over,
        } => match Key::new(&desk, &id, &name) {
            Ok(key) => Answered::Resume { key, by, over },
            Err(_) => Answered::Now(wire::resumed(Err(arm::Refused::BadAsk(format!(
                "{desk}/{id}/{name} is no strategy's key"
            ))))),
        },
    }
}

impl Strategies {
    /// Every row under `state_dir`, verified under `vault`, each plugin held to
    /// its installed record ([`installed`]).
    #[must_use]
    pub fn open(state_dir: &Path, vault: Option<&UnlockedVault>) -> Self {
        let state = state_dir.to_path_buf();
        Self::over(state_dir, vault, Arc::new(move |id| installed(&state, id)))
    }

    /// [`Self::open`] with `current` telling each plugin as it is now.
    #[must_use]
    pub fn over(state_dir: &Path, vault: Option<&UnlockedVault>, current: Current) -> Self {
        let mut strategies = Self {
            state_dir: Some(state_dir.to_path_buf()),
            current,
            loaded: Vec::new(),
            changed: false,
            lanes: Lanes::default(),
            children: armed::Children::default(),
            unsigned: BTreeMap::new(),
            measured: BTreeMap::new(),
            told: BTreeMap::new(),
            approvals: BTreeMap::new(),
            releases: Vec::new(),
            gone: BTreeSet::new(),
            deleted: BTreeSet::new(),
            leave: BTreeMap::new(),
            leaving: Vec::new(),
            clock: Arc::new(taji_types::clock::now),
            grants: None,
            ungranted: BTreeSet::new(),
            venues_off: crate::install::off(state_dir),
            accounts_off: BTreeSet::new(),
        };
        strategies.load(vault);
        strategies
    }

    /// Its rows told to `lanes`, which answer for them from now on.
    #[must_use]
    pub fn with_lanes(mut self, lanes: Lanes) -> Self {
        self.lanes = lanes;
        self.lanes.rows(self.lane_rows());
        self
    }

    /// The lanes acting as its rows.
    #[must_use]
    pub fn lanes(&self) -> &Lanes {
        &self.lanes
    }

    /// No row, and none ever read.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            state_dir: None,
            current: Arc::new(|_| None),
            loaded: Vec::new(),
            changed: false,
            lanes: Lanes::default(),
            children: armed::Children::default(),
            unsigned: BTreeMap::new(),
            measured: BTreeMap::new(),
            told: BTreeMap::new(),
            approvals: BTreeMap::new(),
            releases: Vec::new(),
            gone: BTreeSet::new(),
            deleted: BTreeSet::new(),
            leave: BTreeMap::new(),
            leaving: Vec::new(),
            clock: Arc::new(taji_types::clock::now),
            grants: None,
            ungranted: BTreeSet::new(),
            venues_off: BTreeSet::new(),
            accounts_off: BTreeSet::new(),
        }
    }

    fn load(&mut self, vault: Option<&UnlockedVault>) {
        let Some(state_dir) = &self.state_dir else {
            return;
        };
        let loaded = registry::load(state_dir, vault, &*self.current);
        self.read_approvals(vault);
        self.read_grants(vault);
        self.settle(loaded);
        if let Some(vault) = vault.filter(|vault| !vault.is_locked()) {
            self.sign(vault);
        }
    }

    /// Loaded again under `vault` where it is open, else what was loaded
    /// held again on the conditions kept here: a row verified before keeps
    /// trading through a lock (owner call 16) unless one holds it.
    fn reload(&mut self, vault: Option<&UnlockedVault>) {
        match vault.filter(|vault| !vault.is_locked()) {
            Some(vault) => self.load(Some(vault)),
            None => {
                self.read_approvals(None);
                self.read_grants(None);
                let state_dir = self.state_dir.clone();
                // A row.json gone (a desk deleted) trades nothing, verified before or not.
                let kept = (self.loaded.iter())
                    .filter(|l| {
                        (state_dir.as_deref())
                            .is_some_and(|dir| registry::row_file(dir, &l.key).is_file())
                    })
                    .cloned()
                    .collect();
                self.settle(kept);
            }
        }
    }

    /// Each plugin's live grant read under `vault` where it is open, each that
    /// no longer holds dropped from the index; unknown under a locked one.
    fn read_grants(&mut self, vault: Option<&UnlockedVault>) {
        let Some(vault) = vault.filter(|vault| !vault.is_locked()) else {
            self.grants = None;
            return;
        };
        self.grants = match Index::read(vault) {
            Ok(mut index) => {
                if self.drop_lapsed(&mut index)
                    && let Err(e) = index.write(vault)
                {
                    log::error!(
                        "strategies: a lapsed live grant is not dropped ({})",
                        e.word()
                    );
                }
                Some(index.live)
            }
            Err(_) => None,
        };
    }

    /// Each account's approvals read again, trusted under `vault` where it is
    /// open; else a sim row's alone, which reads as written, the rest kept as
    /// last read under an open vault. Those on a brokerage this launch left
    /// out are read whatever the vault.
    fn read_approvals(&mut self, vault: Option<&UnlockedVault>) {
        let Some(state_dir) = &self.state_dir else {
            return;
        };
        let open = vault.filter(|vault| !vault.is_locked());
        let rows = taji_trading::accounts::read_all(state_dir);
        self.accounts_off = (rows.iter())
            .filter(|row| self.venues_off.contains(row.brokerage.wire()))
            .map(|row| row.id.clone())
            .collect();
        for row in taji_trading::accounts::trusted(state_dir, open, rows) {
            if open.is_some() || row.arm() == taji_trading::Arm::Sim {
                let on = taji_trading::accounts::approvals_on(&row);
                self.approvals.insert(row.id, on);
            }
        }
    }

    /// Each unsigned condition signed into the index under `vault`, and
    /// forgotten here once it is.
    fn sign(&mut self, vault: &UnlockedVault) {
        if self.unsigned.is_empty() {
            return;
        }
        let signed = Index::read(vault).and_then(|mut index| {
            let mut new = false;
            for (key, why) in &self.unsigned {
                if let Some(entry) = index.rows.get_mut(&key.source()) {
                    for why in why {
                        new |= entry.kernel.insert(*why);
                    }
                }
            }
            if new { index.write(vault) } else { Ok(()) }
        });
        match signed {
            Ok(()) => self.unsigned.clear(),
            Err(e) => log::error!(
                "strategies: a crash or a plugin turned off is not signed ({})",
                e.word()
            ),
        }
    }

    /// `loaded` held on the conditions kept here too, as the rows from now on.
    fn settle(&mut self, mut loaded: Vec<Loaded>) {
        loaded.retain(|l| !self.deleted.contains(&l.key));
        for each in &mut loaded {
            let Some(row) = &each.row else { continue };
            let plugin = (self.current)(&row.plugin);
            let has = |why| matches!(&each.verified, Verified::Held(held) if held.contains(&why));
            let disarmed = matches!(each.verified, Verified::Disarmed(_));
            let off = |p: &Plugin| p.off || (p.down && row.runner == registry::Runner::Process);
            let off = plugin.as_ref().is_some_and(off) || self.accounts_off.contains(&row.account);
            if !disarmed && off && !has(KernelWhy::PluginOff) {
                (self.unsigned.entry(each.key.clone()).or_default()).insert(KernelWhy::PluginOff);
            }
            let fenced = self.approvals.get(&row.account) == Some(&true);
            if !disarmed && !row.by_hand && fenced && !has(KernelWhy::ApprovalsOn) {
                (self.unsigned.entry(each.key.clone()).or_default()).insert(KernelWhy::ApprovalsOn);
            }
            let mut more = (self.unsigned.get(&each.key)).cloned().unwrap_or_default();
            // Measured here too, so a plugin updated or uninstalled under a lock holds its rows.
            if plugin
                .is_none_or(|p| p.digest != row.plugin_digest || p.version != row.plugin_version)
            {
                more.insert(KernelWhy::PluginChanged);
            }
            if row.side == registry::Side::Live && self.plugin_live(&row.plugin) == Some(false) {
                more.insert(KernelWhy::LiveGrant);
            }
            if let Some((mac, why)) = self.measured.get(&each.key.seat())
                && *mac == row.mac
            {
                more.extend(why.iter().copied());
            }
            if row.gate.expires.is_some_and(|at| at <= (self.clock)()) {
                more.insert(KernelWhy::Expired);
            }
            each.verified = match std::mem::replace(&mut each.verified, Verified::Armed) {
                Verified::Armed if more.is_empty() => Verified::Armed,
                Verified::Armed => Verified::Held(more),
                Verified::Held(mut why) => {
                    why.extend(more);
                    Verified::Held(why)
                }
                disarmed @ Verified::Disarmed(_) => disarmed,
            };
        }
        let said = |loaded: &[Loaded]| -> Vec<_> {
            (loaded.iter())
                .map(|l| {
                    let mac = l.row.as_ref().map(|row| row.mac.clone());
                    (l.key.clone(), mac, l.verified.clone(), l.holds.clone())
                })
                .collect()
        };
        self.changed |= said(&loaded) != said(&self.loaded);
        let left: Vec<Loaded> = (self.loaded.iter())
            .filter(|was| !loaded.iter().any(|l| l.key == was.key))
            .cloned()
            .collect();
        for was in left {
            let seat = was.key.seat();
            let why = self.leave.remove(&seat);
            if let (Some(row), false) = (&was.row, matches!(was.verified, Verified::Disarmed(_))) {
                let root = self.lanes.seated().root.clone();
                let held = root.map(|root| root.held(&seat)).unwrap_or_default();
                // A disarm of yours or your agent's was told as its hold.
                if !(held.contains_key(&Holder::Person) || held.contains_key(&Holder::Agent)) {
                    let reason = why.unwrap_or_else(|| {
                        if (self.current)(&row.plugin).is_none() {
                            UNINSTALLED
                        } else {
                            REMOVED
                        }
                    });
                    self.leaving.push(Hold {
                        seat: seat.clone(),
                        account: row.account.clone(),
                        holder: StrategyHolder::Kernel,
                        reason: reason.to_string(),
                        conditions: Vec::new(),
                    });
                }
            }
            self.gone.insert(seat);
        }
        self.loaded = loaded;
        self.lanes.rows(self.lane_rows());
    }

    /// Each row the registry did not disarm, as a lane may act as it: its
    /// door row only where [`Self::armed`] gives one.
    fn lane_rows(&self) -> BTreeMap<String, lane::Row> {
        (self.loaded.iter())
            .filter(|loaded| !matches!(loaded.verified, Verified::Disarmed(_)))
            .filter_map(|loaded| {
                let (seat, row) = (loaded.key.seat(), loaded.row.as_ref()?);
                let lane = lane::Row {
                    runner: row.runner,
                    live: row.side == registry::Side::Live,
                    armed: self.armed(&seat),
                    held: kernel_words(loaded),
                    armed_as: door_row(&loaded.key, row),
                };
                Some((seat, lane))
            })
            .collect()
    }

    /// Whether a load changed anything since the last ask.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Loaded again after an arm, disarm, hold or resume, each of which
    /// needed the open vault. Under a locked one nothing reloads: a row
    /// verified before keeps trading through a lock (owner call 16).
    pub fn changed(&mut self, vault: Option<&UnlockedVault>) {
        if let Some(vault) = vault.filter(|vault| !vault.is_locked()) {
            self.load(Some(vault));
        }
    }

    /// The vault is open: each hold `held` shows on a row the index names that
    /// the index does not (one made while it was locked) is signed into it,
    /// then every row is verified again, the conditions it could not sign
    /// signed by that load. A
    /// Kernel hold is the kernel's own measure and is never signed; nor is a
    /// release, so a hold lifted while locked is held again from the index.
    pub fn unlocked(
        &mut self,
        vault: &UnlockedVault,
        held: &dyn Fn(&str) -> BTreeMap<Holder, String>,
    ) {
        if vault.is_locked() {
            return;
        }
        match Index::read(vault) {
            Ok(mut index) => {
                let mut signed = false;
                for key in index.rows.keys().cloned().collect::<Vec<_>>() {
                    let Some(seat) = key.strip_prefix("seat:") else {
                        continue;
                    };
                    for (holder, reason) in held(seat) {
                        let new = holder != Holder::Kernel
                            && !index.rows[&key].holds.contains_key(&holder);
                        signed |= new && index.hold(&key, holder, &reason);
                    }
                }
                if let Some(state_dir) = &self.state_dir {
                    signed |= index.prune(state_dir);
                }
                for key in &self.deleted {
                    signed |= index.rows.remove(&key.source()).is_some();
                }
                match signed.then(|| index.write(vault)) {
                    Some(Err(e)) => log::error!(
                        "strategies: holds made while the vault was locked are not signed ({})",
                        e.word()
                    ),
                    _ => self.deleted.clear(),
                }
            }
            Err(e) => log::error!("strategies: the index would not read ({})", e.word()),
        }
        self.load(Some(vault));
    }

    /// `key` resumed by `by`: your hold and your agent's lifted, your agent's
    /// alone where `by` is your agent, and the conditions a resume lifts (`crashed`, and
    /// `plugin_off` once its plugin is on), signed into the index under the
    /// open vault, then its row loaded again; the root lifts them, and its
    /// Kernel hold where no condition remains, at the next change put on it.
    /// Never a plugin's own hold, nor a condition only arming lifts. Your
    /// agent's resume of a by-hand row, or of one you hold, lifts nothing:
    /// measured as your approval's would be, it is [`arm::Refused::Asks`],
    /// and your approval, `over` what it was asked over ([`ResumeOver`]),
    /// lifts both.
    ///
    /// # Errors
    /// In order, nothing lifted: 404 `not_found` for no row under `key`, 404
    /// `account` for its account gone; for a row whose account is live or
    /// has approvals on, 403 `hand` but by hand (your agent's is measured
    /// on), then 409 `live_closed`; 409 `locked` or `unsealed` without the
    /// open vault (lifting is durable or not at all); 409 `consent` for your
    /// approval where what it was asked over moved; 409 `live_grant` for your
    /// agent's of a live row whose plugin is not opted in; else the vault's.
    pub fn resume(
        &mut self,
        vault: Option<&UnlockedVault>,
        key: &Key,
        by: registry::ArmBy,
        over: Option<ResumeOver>,
    ) -> Result<Resumed, arm::Refused> {
        let seat = key.seat();
        let none = || arm::Refused::NotFound(format!("no strategy {seat} is armed"));
        let row = (self.loaded.iter())
            .find(|l| l.key == *key && !matches!(l.verified, Verified::Disarmed(_)))
            .and_then(|l| l.row.clone())
            .ok_or_else(none)?;
        let open = vault.filter(|vault| !vault.is_locked());
        let account = (self.accounts(open).into_iter())
            .find(|account| account.id == row.account)
            .ok_or_else(|| {
                arm::Refused::Account(format!("no account {} is linked", row.account))
            })?;
        let agent = by == registry::ArmBy::Agent;
        let by_hand = row.side == registry::Side::Live || lines::by_hand(&account);
        if by_hand {
            if !(agent || by.is_hand()) {
                return Err(arm::Refused::Hand(format!(
                    "{} is live or its approvals are on: resume it by hand in Taji's own window",
                    account.id
                )));
            }
            let gate =
                (self.lanes.seated().told.as_ref()).map_or(taji_host::lane::live as _, |t| t.live);
            gate().map_err(|why| arm::Refused::LiveClosed(why.to_string()))?;
        }
        let state_dir = self.state_dir.clone().ok_or_else(none)?;
        let vault = open.ok_or_else(|| arm::Refused::Registry(registry::closed(&state_dir)))?;
        let mut index = Index::read(vault).map_err(arm::Refused::Registry)?;
        let entry = index.rows.get_mut(&key.source()).ok_or_else(none)?;
        // Held on the root too where the index never said it: made under a lock.
        let root = self.lanes.seated().root.clone();
        let on_root = root
            .as_ref()
            .map(|root| root.held(&seat))
            .unwrap_or_default();
        let reason = |holder| {
            (entry.holds.get(&holder))
                .or_else(|| on_root.get(&holder))
                .cloned()
        };
        let now = ResumeOver {
            armed_at: row.armed_at,
            person: reason(Holder::Person),
            agent: reason(Holder::Agent),
            conditions: (self.loaded.iter())
                .find(|l| l.key == *key)
                .map(conditions)
                .unwrap_or_default(),
        };
        if by == registry::ArmBy::Approved && over.as_ref() != Some(&now) {
            return Err(arm::Refused::Changed(arm::changed(key)));
        }
        if agent && (by_hand || now.person.is_some()) {
            if row.side == registry::Side::Live && self.plugin_live(&row.plugin) != Some(true) {
                return Err(arm::Refused::LiveGrant(arm::ungranted_words(&row.plugin)));
            }
            return Err(arm::Refused::Asks(Box::new(arm::Asking {
                stakes: crate::wire::strategies::stakes(false, key, row.side, &row.gate),
                key: key.clone(),
                why: arm::asked_why(&account, by_hand),
                account: account.id,
                preview: serde_json::Value::Null,
                body: serde_json::json!({ "over": now }),
            })));
        }
        let holders: &[Holder] = if agent {
            &[Holder::Agent]
        } else {
            &[Holder::Person, Holder::Agent]
        };
        let on = !self.accounts_off.contains(&row.account)
            && (self.current)(&row.plugin).is_some_and(|plugin| {
                !(plugin.off || (plugin.down && row.runner == registry::Runner::Process))
            });
        let resumable =
            |why: &KernelWhy| *why == KernelWhy::Crashed || (on && *why == KernelWhy::PluginOff);
        let mut released: BTreeSet<Holder> = (holders.iter().copied())
            .filter(|holder| entry.holds.remove(holder).is_some())
            .collect();
        let mut lifted: BTreeSet<KernelWhy> =
            entry.kernel.iter().copied().filter(resumable).collect();
        entry.kernel.retain(|why| !resumable(why));
        if !(released.is_empty() && lifted.is_empty()) {
            index.write(vault).map_err(arm::Refused::Registry)?;
        }
        if let Some(why) = self.unsigned.get_mut(key) {
            lifted.extend(why.iter().copied().filter(resumable));
            why.retain(|why| !resumable(why));
        }
        released.extend((holders.iter().copied()).filter(|h| on_root.contains_key(h)));
        self.releases
            .extend((holders.iter()).map(|holder| (seat.clone(), *holder)));
        self.load(Some(vault));
        let loaded = (self.loaded.iter()).find(|l| l.key == *key);
        let conditions = loaded.map(conditions).unwrap_or_default();
        if conditions.is_empty() {
            self.releases.push((seat.clone(), Holder::Kernel));
        }
        self.changed = true;
        let source = (loaded.and_then(|l| l.holds.get(&Holder::Source)))
            .or_else(|| on_root.get(&Holder::Source))
            .cloned();
        Ok(Resumed {
            key: key.source(),
            released: released.into_iter().collect(),
            lifted: lifted.into_iter().collect(),
            conditions: conditions.into_iter().collect(),
            source,
        })
    }

    /// The seats whose row left the registry since last taken: taken once.
    pub fn take_gone(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.gone)
    }

    /// The holds a resume lifted, for the root: taken once.
    pub fn take_releases(&mut self) -> Vec<(String, Holder)> {
        std::mem::take(&mut self.releases)
    }

    /// Whether a row of `account` holds `approvals_on` no open vault signed
    /// yet: turning its approvals off now, then a restart before an unlock,
    /// would forget it.
    #[must_use]
    pub fn unsigned_approvals_on(&self, account: &str) -> bool {
        (self.unsigned.iter())
            .filter(|(_, why)| why.contains(&KernelWhy::ApprovalsOn))
            .any(|(key, _)| {
                (self.loaded.iter()).any(|l| {
                    l.key == *key && l.row.as_ref().is_some_and(|row| row.account == account)
                })
            })
    }

    /// Every linked account as the lanes are told it, else as `vault`
    /// trusts its row.
    fn accounts(&self, vault: Option<&UnlockedVault>) -> Vec<taji_trading::Account> {
        let told = self.lanes.seated().told.clone();
        if let Some(told) = told {
            return (told.accounts)();
        }
        let Some(state_dir) = &self.state_dir else {
            return Vec::new();
        };
        let rows = taji_trading::accounts::read_all(state_dir);
        taji_trading::accounts::trusted(state_dir, vault, rows)
    }

    /// Its children started under `gate` from now on, from tasks on `tokio`.
    pub fn children_under(&mut self, gate: armed::Gate, tokio: tokio::runtime::Handle) {
        self.children.under(gate, tokio);
    }

    /// Each child built from now on told into its plugin's `health`.
    pub fn children_heard_by(&mut self, health: armed::Health) {
        self.children.heard_by(health);
    }

    /// Each row's armed child as its row stands now ([`armed::Children::sync`]),
    /// started where a root is `seated` once `after` has; each turn off of
    /// one told to `told`, read by [`Self::offs`].
    pub fn children(
        &mut self,
        seated: bool,
        after: Option<&armed::Step>,
        told: Option<&armed::Told>,
    ) {
        let Some(state_dir) = self.state_dir.clone() else {
            return;
        };
        let rows: Vec<_> = (self.loaded.iter())
            .filter(|loaded| !matches!(loaded.verified, Verified::Disarmed(_)))
            .filter_map(|loaded| Some((&loaded.key, loaded.row.as_ref()?)))
            .filter(|(_, row)| row.runner == registry::Runner::Child)
            .map(|(key, row)| (key.clone(), row.clone(), self.armed(&key.seat()).is_some()))
            .collect();
        (self.children).sync(&state_dir, rows, &self.lanes, seated, after, told);
    }

    /// Each child's turn off since the last read put on its row: a fifth
    /// exit `crashed`, signed under `vault` where it is open; a snapshot not
    /// as armed `ProgramChanged`; any other start that failed `Sandbox`.
    pub fn offs(&mut self, vault: Option<&UnlockedVault>) {
        for (seat, mac, off) in self.children.offs() {
            let key = (self.loaded.iter())
                .find(|l| l.key.seat() == seat && l.row.as_ref().is_some_and(|r| r.mac == mac))
                .map(|l| l.key.clone());
            let Some(key) = key else { continue };
            log::warn!("strategies: {seat}'s child is off: {off:?}");
            match off {
                Off::Exits(_) => self.crashed(vault, &key),
                Off::Changed(_) => self.measure(seat, mac, KernelWhy::ProgramChanged),
                Off::Unstarted(_) => self.measure(seat, mac, KernelWhy::Sandbox),
            }
        }
    }

    /// `key` held `crashed`: signed into the index where `vault` is open and
    /// loaded again, else held here until the next unlock signs it.
    fn crashed(&mut self, vault: Option<&UnlockedVault>, key: &Key) {
        (self.unsigned.entry(key.clone()).or_default()).insert(KernelWhy::Crashed);
        self.reload(vault);
    }

    /// The plugins moved (an install, an update, a disable, an uninstall, a
    /// process turned off): each row held to its plugin as it is now, under
    /// `vault` where it is open. A plugin disabled or not seated holds its
    /// rows `plugin_off`, one whose own process turned off its `process`
    /// rows; one updated `plugin_changed`. An uninstall disarmed its rows
    /// first ([`registry::disarm_plugin`]): each leaves, held `uninstalled`
    /// until it is out of force.
    pub fn plugins_moved(&mut self, vault: Option<&UnlockedVault>) {
        self.reload(vault);
    }

    /// The minute's sweep: each row past its expiry by the wall clock held
    /// `expired`, out of force, until it is armed again.
    pub fn swept(&mut self, vault: Option<&UnlockedVault>) {
        self.reload(vault);
    }

    /// Desk `desk` deleted: its rows disarmed and its strategies' files
    /// removed whole ([`registry::remove_desk`]), each row leaving held
    /// `desk_deleted` until it is out of force.
    pub fn desk_deleted(&mut self, vault: Option<&UnlockedVault>, desk: &str) {
        let Some(state_dir) = self.state_dir.clone() else {
            return;
        };
        for loaded in (self.loaded.iter()).filter(|l| l.key.desk() == desk) {
            self.leave.insert(loaded.key.seat(), DESK_DELETED);
        }
        let open = vault.filter(|vault| !vault.is_locked());
        if open.is_none() {
            let loaded = (self.loaded.iter()).map(|l| l.key.clone());
            let keys = loaded.chain(registry::keys_under(&state_dir, desk));
            self.deleted.extend(keys.filter(|key| key.desk() == desk));
        }
        if let Err(e) = registry::remove_desk(&state_dir, open, desk) {
            log::error!(
                "strategies: desk {desk}'s are not all removed ({})",
                e.word()
            );
        }
        self.reload(vault);
    }

    /// Its expiries read against `clock` from now on.
    #[cfg(test)]
    pub(crate) fn clocked(&mut self, clock: Clock) {
        self.clock = clock;
    }

    /// Each plugin told by `current` from now on.
    #[cfg(test)]
    pub(crate) fn current_by(&mut self, current: Current) {
        self.current = current;
    }

    /// The directory its rows are under.
    #[cfg(test)]
    pub(crate) fn state_dir(&self) -> Option<&Path> {
        self.state_dir.as_deref()
    }

    /// An account's approvals were switched: each row of an account whose
    /// approvals are now on, not armed by hand, held `approvals_on`, signed
    /// under `vault` where it is open, until it is armed on the by-hand sheet
    /// token; turning them off lifts nothing.
    pub fn approvals_moved(&mut self, vault: Option<&UnlockedVault>) {
        self.reload(vault);
    }

    /// `seat`'s row of MAC `mac` held on `why` until it is armed again.
    fn measure(&mut self, seat: String, mac: String, why: KernelWhy) {
        let entry = self.measured.entry(seat).or_default();
        if entry.0 != mac {
            *entry = (mac, BTreeSet::new());
        }
        entry.1.insert(why);
        self.settle(self.loaded.clone());
    }

    /// Every child stopped and its lane let go: done once each has ended.
    pub fn stop_children(&mut self) -> impl Future<Output = ()> + Send + use<> {
        self.children.stop(&self.lanes)
    }

    /// Each row verified `Armed` as a gate row on its account: a row with a
    /// Kernel condition or that failed its check is not in force, and nor is a
    /// live row, as no row on a live account is yet (O7).
    #[must_use]
    pub fn in_force(&self) -> Vec<SeatGate> {
        (self.armed_rows())
            .map(|(key, row)| SeatGate {
                source: OrderSource::Seat(key.seat()),
                account: row.account.clone(),
                gate: row.gate.clone(),
            })
            .collect()
    }

    /// `seat`'s row as the door takes it, where it is in force.
    #[must_use]
    pub fn armed(&self, seat: &str) -> Option<Armed> {
        let (key, row) = self.armed_rows().find(|(key, _)| key.seat() == seat)?;
        Some(door_row(key, row))
    }

    fn armed_rows(&self) -> impl Iterator<Item = (&Key, &registry::Row)> {
        (self.loaded.iter())
            .filter(|loaded| loaded.verified == Verified::Armed)
            .filter_map(|loaded| Some((&loaded.key, loaded.row.as_ref()?)))
            .filter(|(_, row)| row.side != registry::Side::Live)
    }

    /// `(seat, holder, reason)`: each row's holds in the index, with the
    /// source holds its lanes signed and released since this load over
    /// them, and for a row with a Kernel condition the Kernel hold, its
    /// words the first condition's: [`taji_trading::TradingConfig::signed_holds`].
    #[must_use]
    pub fn signed_holds(&self) -> Vec<(String, Holder, String)> {
        let signed = self.lanes.signed();
        let mut holds = Vec::new();
        for loaded in &self.loaded {
            let seat = loaded.key.seat();
            let source = signed.get(&seat);
            for (holder, reason) in &loaded.holds {
                if *holder != Holder::Source || source.is_none() {
                    holds.push((seat.clone(), *holder, reason.clone()));
                }
            }
            if let Some(Some(reason)) = source {
                holds.push((seat.clone(), Holder::Source, reason.clone()));
            }
            if let (false, Some(words)) = (
                loaded.holds.contains_key(&Holder::Kernel),
                kernel_words(loaded),
            ) {
                holds.push((seat, Holder::Kernel, words.to_string()));
            }
        }
        holds
    }

    /// Each row's Kernel conditions as told from now on: a build latches
    /// them with no event, as a hold already stated, not a new one.
    pub fn told_now(&mut self) {
        self.told = (self.loaded.iter())
            .map(|loaded| (loaded.key.seat(), conditions(loaded)))
            .filter(|(_, why)| !why.is_empty())
            .collect();
    }

    /// The holds this change may put on the root with an event: the Kernel
    /// hold of each row that left with no hold of yours or your agent's
    /// (`uninstalled`, `desk_deleted`, `removed`), each row's
    /// Kernel hold where it gained a condition since last told (a release and
    /// hold again for a condition lifted is no new hold), and each `Person`
    /// and `Agent` hold the index states, which the root tells only where it
    /// does not hold it yet. A row with no `row.json` names no account, and
    /// is held with no event.
    pub fn holds_to_tell(&mut self) -> Vec<Hold> {
        let mut holds = std::mem::take(&mut self.leaving);
        let mut told = BTreeMap::new();
        for loaded in &self.loaded {
            let seat = loaded.key.seat();
            let why = conditions(loaded);
            let gained = (self.told.get(&seat)).is_none_or(|was| !why.is_subset(was));
            let Some(row) = &loaded.row else {
                told.insert(seat, why);
                continue;
            };
            if let (true, Some(words)) = (gained, kernel_words(loaded)) {
                holds.push(Hold {
                    seat: seat.clone(),
                    account: row.account.clone(),
                    holder: StrategyHolder::Kernel,
                    reason: words.to_string(),
                    conditions: why.iter().copied().collect(),
                });
            }
            for (holder, reason) in &loaded.holds {
                let holder = match holder {
                    Holder::Person => StrategyHolder::Person,
                    Holder::Agent => StrategyHolder::Agent,
                    Holder::Source | Holder::Kernel => continue,
                };
                holds.push(Hold {
                    seat: seat.clone(),
                    account: row.account.clone(),
                    holder,
                    reason: reason.clone(),
                    conditions: Vec::new(),
                });
            }
            told.insert(seat, why);
        }
        told.retain(|_, why| !why.is_empty());
        self.told = told;
        holds
    }

    /// Every strategy as the wire lists it: each row this load read, held
    /// by the holds the registry states joined with those `root` holds, then
    /// each proposal awaiting an arm. A row reads `armed` only where its
    /// lane hands it to the door and the gate takes it ([`Self::in_force`],
    /// nothing holding it, and `kept_out` naming no reason the seated root
    /// leaves its gate row out); one past its expiry by the wall clock reads
    /// `expired`, as the gate refuses it before the minute's sweep holds it.
    #[must_use]
    pub fn listed(
        &self,
        root: Option<&taji_trading::TradingRoot>,
        kept_out: &dyn Fn(&SeatGate) -> Option<String>,
    ) -> Vec<crate::wire::strategies::Row> {
        use crate::wire::strategies::{Row, RowHolds, RowState};
        let accounts = self.accounts(None);
        let account = |id: &str| accounts.iter().find(|account| account.id == id);
        let signed = self.signed_holds();
        let now = (self.clock)();
        let mut rows = Vec::new();
        for loaded in &self.loaded {
            let Some(row) = &loaded.row else { continue };
            let seat = loaded.key.seat();
            let mut holds: BTreeMap<Holder, String> = (signed.iter())
                .filter(|(s, ..)| *s == seat)
                .map(|(_, holder, reason)| (*holder, reason.clone()))
                .collect();
            for (holder, reason) in root.map(|root| root.held(&seat)).unwrap_or_default() {
                holds.entry(holder).or_insert(reason);
            }
            let mut conditions = conditions(loaded);
            if row.gate.expires.is_some_and(|at| at <= now) && conditions.insert(KernelWhy::Expired)
            {
                holds.insert(Holder::Kernel, words(KernelWhy::Expired).into());
            }
            let gated = self.armed(&seat).map(|armed| SeatGate {
                source: OrderSource::Seat(armed.seat),
                account: armed.account,
                gate: armed.gate,
            });
            let out = match &gated {
                None => Some("live: no strategy armed live trades yet".to_string()),
                Some(gate) => kept_out(gate),
            };
            if let (Some(why), false) = (out, holds.contains_key(&Holder::Kernel)) {
                holds.insert(Holder::Kernel, why);
            }
            let state = if conditions.contains(&KernelWhy::Expired) {
                RowState::Expired
            } else if holds.is_empty() {
                RowState::Armed
            } else {
                RowState::Held
            };
            let reason = |holder| holds.get(&holder).cloned();
            rows.push(Row {
                key: loaded.key.source(),
                desk: loaded.key.desk().into(),
                plugin: loaded.key.plugin().into(),
                name: loaded.key.name().into(),
                account: row.account.clone(),
                side: row.side,
                runner: row.runner,
                state,
                holds: RowHolds {
                    person: reason(Holder::Person),
                    agent: reason(Holder::Agent),
                    source: reason(Holder::Source),
                    kernel: reason(Holder::Kernel),
                },
                conditions: conditions.into_iter().collect(),
                by_hand: row.side == registry::Side::Live
                    || account(&row.account).map_or(row.by_hand, lines::by_hand),
                caps: caps(&row.account, &row.gate),
                orders: lines::Orders {
                    classes: (row.orders.classes.iter())
                        .map(|class| class.wire().to_string())
                        .collect(),
                    kinds: row.orders.kinds.iter().copied().collect(),
                    reprice: row.orders.reprice,
                },
                capital_usd: row.capital_usd,
                expires: row.gate.expires,
                program_digest: row.program_digest.clone(),
                armed_at: Some(row.armed_at),
                plugin_live: self.plugin_live(&row.plugin),
            });
        }
        let keys = (self.state_dir.as_deref())
            .map(registry::keys)
            .unwrap_or_default();
        for key in keys {
            let dir = (self.state_dir.as_deref()).map(|state| key.dir(state));
            let Some(proposal) = dir.as_deref().and_then(lines::Proposal::read) else {
                continue;
            };
            // Its side is its account's: one no longer linked is never armed.
            let Some(on) = account(&proposal.account) else {
                continue;
            };
            rows.push(Row {
                key: key.source(),
                desk: key.desk().into(),
                plugin: key.plugin().into(),
                name: key.name().into(),
                account: proposal.account.clone(),
                side: registry_side(on),
                runner: proposal.runner,
                state: RowState::Proposed,
                holds: RowHolds::default(),
                conditions: Vec::new(),
                by_hand: lines::by_hand(on),
                caps: proposal.caps,
                orders: proposal.orders,
                capital_usd: proposal.capital_usd,
                expires: proposal.expires,
                program_digest: None,
                armed_at: None,
                plugin_live: self.plugin_live(key.plugin()),
            });
        }
        rows
    }

    /// Each row's seat with the Kernel hold its conditions call for, `None`
    /// where it has none.
    #[must_use]
    pub fn kernel(&self) -> Vec<(String, Option<&'static str>)> {
        (self.loaded.iter())
            .map(|loaded| (loaded.key.seat(), kernel_words(loaded)))
            .collect()
    }
}

/// The words a Kernel hold for `why` carries.
#[must_use]
pub const fn words(why: KernelWhy) -> &'static str {
    match why {
        KernelWhy::Crashed => "crashed: it exited five times in ten minutes",
        KernelWhy::PluginOff => "plugin_off: its plugin is off",
        KernelWhy::VaultLocked => "vault_locked: unlock Taji's vault to verify it",
        KernelWhy::Sandbox => "sandbox: its sandbox will not start",
        KernelWhy::Side => "side: its account is not on the side it was armed on",
        KernelWhy::ApprovalsOn => "approvals_on: its account's approvals are on",
        KernelWhy::ProgramChanged => "its program changed after you armed it",
        KernelWhy::PluginChanged => "plugin_changed: its plugin changed after you armed it",
        KernelWhy::Expired => "expired: it is past the expiry you armed it with",
        KernelWhy::Failed => FAILED,
        KernelWhy::LiveGrant => "live_grant: its plugin is not opted in to trade live",
    }
}

/// Whether `reason` is a Kernel hold this registry made, which it alone lifts.
#[must_use]
pub fn kernel_made(reason: &str) -> bool {
    [
        KernelWhy::Crashed,
        KernelWhy::PluginOff,
        KernelWhy::VaultLocked,
        KernelWhy::Sandbox,
        KernelWhy::Side,
        KernelWhy::ApprovalsOn,
        KernelWhy::ProgramChanged,
        KernelWhy::PluginChanged,
        KernelWhy::Expired,
        KernelWhy::Failed,
        KernelWhy::LiveGrant,
    ]
    .into_iter()
    .any(|why| words(why) == reason)
        || [DESK_DELETED, UNINSTALLED, REMOVED].contains(&reason)
}

/// `loaded`'s Kernel conditions: a row that failed its check is `Failed`.
fn conditions(loaded: &Loaded) -> BTreeSet<KernelWhy> {
    match &loaded.verified {
        Verified::Armed => BTreeSet::new(),
        Verified::Held(why) => why.clone(),
        Verified::Disarmed(_) => [KernelWhy::Failed].into(),
    }
}

/// What a hold of `hold`'s row left under its key, as its event names it:
/// its positions on the row's account, and each of its orders working at
/// the hold that its cancel did not end.
#[must_use]
pub fn held_event(hold: &Hold, held: &taji_trading::Held) -> crate::wire::events::StrategyHold {
    use crate::wire::events::{StrategyHold, StrategyPosition};
    use taji_trading::strategy::CancelOutcome;
    let ended = |id: &uuid::Uuid| {
        (held.cancelled.iter()).any(|(c, outcome)| {
            c == id
                && matches!(
                    outcome,
                    CancelOutcome::Canceled
                        | CancelOutcome::FilledInstead
                        | CancelOutcome::ExitsWithdrawn
                        | CancelOutcome::AlreadyTerminal(_)
                )
        })
    };
    StrategyHold {
        key: hold.seat.clone(),
        holder: hold.holder,
        conditions: hold.conditions.clone(),
        positions: (held.positions.iter())
            .filter(|(account, _)| *account == hold.account)
            .map(|(_, p)| StrategyPosition {
                symbol: p.instrument.id(),
                qty: p.qty.to_string(),
            })
            .collect(),
        working: (held.working.iter())
            .filter(|id| !ended(id))
            .map(ToString::to_string)
            .collect(),
    }
}

/// The Kernel hold `loaded`'s conditions call for: its first condition's
/// words, or a failed check's.
fn kernel_words(loaded: &Loaded) -> Option<&'static str> {
    match &loaded.verified {
        Verified::Armed => None,
        Verified::Held(why) => why.first().copied().map(words),
        Verified::Disarmed(_) => Some(words(KernelWhy::Failed)),
    }
}

/// What the kernel measures a proposal by, each read at the ask: an
/// installed plugin seated in `plugins` with its record's digest and
/// version (a bundled, dev or written one has no record, so proposes
/// nothing); a desk's name under `desks`; every account as [`trusted`]
/// under the session's vault; that vault.
///
/// [`trusted`]: taji_trading::accounts::trusted
#[must_use]
pub fn told(
    state_dir: &Path,
    plugins: std::sync::Weak<crate::plugin::Registry>,
    desks: Option<PathBuf>,
) -> lane::Told {
    let (state, accounts) = (state_dir.to_path_buf(), state_dir.to_path_buf());
    lane::Told {
        state_dir: state_dir.to_path_buf(),
        plugin: Arc::new(move |id| {
            let plugins = plugins.upgrade()?;
            let process = plugins.process(id)?;
            let manifest = (plugins.manifests().into_iter()).find(|m| m.id == id)?;
            let (digest, version, _, publisher) = crate::install::installed_package(&state, id)?;
            Some(lines::Proposer {
                id: id.into(),
                version,
                publisher,
                digest,
                orders: manifest.orders,
                reads: manifest.grants.reads,
                hosts: manifest.grants.net.hosts,
                code: process.code().to_path_buf(),
                data: state.join("plugins").join(id).join("data"),
            })
        }),
        desk: Arc::new(move |id| {
            let (_, meta, ..) = (crate::desks_dir::load(desks.as_deref()?).into_iter())
                .find(|(_, meta, ..)| meta.id.to_string() == id)?;
            Some(meta.name.unwrap_or_else(|| id.to_string()))
        }),
        accounts: Arc::new(move || {
            let vault = crate::entitlements::vault::session();
            let rows = taji_trading::accounts::read_all(&accounts);
            taji_trading::accounts::trusted(&accounts, vault.as_deref(), rows)
        }),
        vault: Arc::new(crate::entitlements::vault::session),
        live: taji_host::lane::live,
    }
}

/// Installed plugin `id` as `plugins.json` records it. A bundled, dev,
/// compiled-in or written plugin is told as nothing yet, so its rows hold
/// `plugin_changed` and are never armed.
pub(crate) fn installed(state_dir: &Path, id: &str) -> Option<Plugin> {
    let (digest, version, enabled, publisher) = crate::install::installed_package(state_dir, id)?;
    Some(Plugin {
        digest,
        version,
        publisher,
        off: !enabled,
        down: false,
    })
}

/// Each plugin as it runs now, for the kernel's rows: its installed record
/// ([`installed`]), off where `plugins` seats no process of it (disabled, or
/// a boot refused it), down where its process turned off.
#[must_use]
pub fn running(state_dir: &Path, plugins: std::sync::Weak<crate::plugin::Registry>) -> Current {
    let state = state_dir.to_path_buf();
    Arc::new(move |id| {
        let mut plugin = installed(&state, id)?;
        let process = plugins.upgrade().and_then(|plugins| plugins.process(id));
        plugin.off |= process.is_none();
        plugin.down = process.is_some_and(|process| process.status().is_err());
        Some(plugin)
    })
}

/// `key`'s `row` as the door takes it.
fn door_row(key: &Key, row: &registry::Row) -> Armed {
    Armed {
        seat: key.seat(),
        account: row.account.clone(),
        side: side(row.side),
        orders: Declared {
            classes: row.orders.classes.clone(),
            kinds: row.orders.kinds.clone(),
            reprice: row.orders.reprice,
        },
        gate: row.gate.clone(),
        reads: row.reads.clone(),
    }
}

/// The side a strategy on `account` is armed on.
fn registry_side(account: &taji_trading::Account) -> registry::Side {
    match Side::of(account.arm()) {
        Side::Paper => registry::Side::Paper,
        Side::Sim => registry::Side::Sim,
        Side::Live => registry::Side::Live,
    }
}

/// `gate`'s caps on `account`, as the proposal armed them.
fn caps(account: &str, gate: &taji_trading::strategy::SourceConfig) -> lines::Caps {
    let on = format!("{account}/");
    lines::Caps {
        notional_cap: gate.notional_cap,
        max_contracts: gate.max_contracts,
        max_future_contracts: gate.max_future_contracts,
        max_intents_per_minute: gate.max_intents_per_minute,
        max_ref_price_age_ms: gate.max_ref_price_age_ms,
        position_limits: (gate.position_limits.iter())
            .map(|(key, limit)| (key.strip_prefix(&on).unwrap_or(key).to_string(), *limit))
            .collect(),
    }
}

const fn side(side: registry::Side) -> Side {
    match side {
        registry::Side::Paper => Side::Paper,
        registry::Side::Sim => Side::Sim,
        registry::Side::Live => Side::Live,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::Position;
    use taji_brokerage::intent::Instrument;
    use taji_trading::strategy::CancelOutcome;

    use super::{Hold, held_event};
    use crate::strategies::registry::KernelWhy;
    use crate::wire::events::{StrategyHolder, StrategyPosition};

    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::{DESK_DELETED, UNINSTALLED, words};
    use crate::strategies::arm::tests::{Bench, armed_at, as_is, held_events, key, opened};
    use crate::strategies::halt::tests::{armed_process, bought, held, lane_asked, trading, view};
    use crate::strategies::registry::{Index, STATE};
    use crate::wire::tests::{AGENT, TOKEN};

    /// The `strategy_held` rows the kernel made: each one's words and conditions.
    fn kernel_told(bench: &Bench) -> Vec<(String, serde_json::Value)> {
        (held_events(bench).into_iter())
            .filter(|row| row["strategy"]["holder"] == "kernel")
            .map(|row| {
                let words = row["words"].as_str().unwrap_or_default().to_string();
                (words, row["strategy"].clone())
            })
            .collect()
    }

    /// `applied` waited out, where a change was put on the root.
    fn settled(bench: &Bench, applied: Option<impl std::future::Future<Output = ()>>) {
        if let Some(applied) = applied {
            bench.desk.rt.block_on(applied);
        }
    }

    /// The plugins moved, as the kernel's loop hears it.
    fn moved(bench: &mut Bench) {
        let applied = (bench.state).moved(Some(&bench.desk.vault), bench.desk.tokio());
        settled(bench, applied);
    }

    /// A bench whose rows are held to echo as `plugins.json` records it,
    /// recorded installed and enabled as the bench proposes it.
    fn recorded() -> Bench {
        let bench = Bench::with(as_is, |strategies| {
            let state = strategies.state_dir().expect("a state dir").to_path_buf();
            strategies.current_by(Arc::new(move |id| super::installed(&state, id)));
        });
        record_echo(bench.desk.path());
        bench
    }

    /// echo recorded in `state`'s `plugins.json`, installed and enabled at
    /// the digest and version the bench proposes it at.
    fn record_echo(state: &std::path::Path) {
        let echo = crate::trading::automated::plugin();
        let record = crate::install::Record {
            version: echo.version,
            publisher: "test".into(),
            sha256: echo.digest,
            lines: Vec::new(),
            enabled: true,
            written: None,
            bundled: false,
        };
        let records = std::collections::BTreeMap::from([("echo", record)]);
        let bytes = serde_json::to_vec(&records).expect("records");
        std::fs::write(state.join("plugins.json"), bytes).expect("plugins.json");
    }

    /// What [`bought`] left once its row was stopped: `stop` working, `resting`
    /// cancelled, one SPY held; and the row's next decision refused as `refused`.
    fn stopped(bench: &Bench, stop: uuid::Uuid, resting: uuid::Uuid, refused: (u16, &str)) {
        let now = view(bench);
        assert_eq!(now.open_orders, [stop]);
        let state = (now.orders.get(&resting)).map(|o| format!("{:?}", o.lifecycle.state));
        assert_eq!(state.as_deref(), Some("Canceled"));
        let spy = (now.positions.iter()).find(|p| p.instrument.id() == "SPY");
        assert_eq!(spy.map(|p| p.qty), Some(rust_decimal::Decimal::ONE));
        let intent = taji_types::ids::mint("intent");
        let decide = json!({"id": "again", "intents": [intent], "decision": "buy", "detail": {}});
        let again = lane_asked(bench, "decide", "buyer", decide);
        let refusal = again.expect_err("refused at the lane");
        assert_eq!((refusal.status, refusal.error.as_str()), refused);
    }

    /// The one hold the kernel told: its words, and what it read under the
    /// key (`stop` still working, one SPY).
    fn told_once(bench: &Bench, stop: uuid::Uuid) -> String {
        let told = kernel_told(bench);
        let [(words, strategy)] = told.as_slice() else {
            panic!("one kernel hold told: {told:?}")
        };
        assert_eq!(strategy["key"], "desk/echo/buyer");
        assert_eq!(
            strategy["positions"],
            json!([{"symbol": "SPY", "qty": "1"}])
        );
        assert_eq!(strategy["working"], json!([stop.to_string()]));
        words.clone()
    }

    /// The kernel tells the lanes the host's own lane gate: only a test opens it.
    #[test]
    fn the_production_told_reads_the_hosts_lane_gate() {
        let dir = tempfile::tempdir().expect("a state dir");
        let told = super::told(dir.path(), std::sync::Weak::new(), None);
        let host: fn() -> Result<(), &'static str> = taji_host::lane::live;
        assert!(std::ptr::fn_addr_eq(told.live, host));
    }

    /// Decision 12: disabling a plugin through `plugins/disable`'s own call
    /// holds its row `plugin_off`, signed into the index: its entry resting
    /// is cancelled, the stop over its position works on, its place is
    /// refused, and the hold is told once.
    #[test]
    fn disabling_a_plugin_holds_its_rows() {
        let mut bench = recorded();
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");
        let installed = crate::install::Installed::idle(bench.desk.path());
        (bench.desk.rt.block_on(installed.disable("echo"))).expect("disabled");
        moved(&mut bench);

        assert!(!bench.in_force("buyer"));
        assert_eq!(
            bench.conditions("buyer"),
            Some(words(super::KernelWhy::PluginOff))
        );
        let index = Index::read(&bench.desk.vault).expect("the index");
        let signed = &index.rows[&key("buyer").source()].kernel;
        assert_eq!(signed, &[super::KernelWhy::PluginOff].into());
        assert!(held(&bench, "buyer").contains_key(&taji_trading::strategy::Holder::Kernel));
        stopped(&bench, stop, resting, (409, "held"));
        let told = told_once(&bench, stop);
        assert_eq!(told, words(super::KernelWhy::PluginOff));
    }

    /// Decision 12: uninstalling a plugin through `plugins/uninstall`'s own
    /// call disarms its rows as a disarm does: out of the vault's index,
    /// `row.json` and the snapshot gone (`state/` kept), its entries
    /// cancelled and its exits left, no hold left once it is out of force,
    /// and its lane reaches it no more. Told once, `uninstalled`.
    #[test]
    fn uninstalling_a_plugin_disarms_its_rows() {
        let _one = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut bench = recorded();
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");
        let dir = key("buyer").dir(bench.desk.path());
        std::fs::create_dir_all(dir.join(STATE)).expect("its state");
        std::fs::write(dir.join(STATE).join("kept"), "").expect("a state file");
        let installed = crate::install::Installed::idle(bench.desk.path());
        crate::entitlements::vault::seat_unlocked(bench.desk.path(), opened(&bench.desk));
        let uninstalled = bench.desk.rt.block_on(installed.uninstall("echo"));
        crate::entitlements::vault::lock_session();
        uninstalled.expect("uninstalled");
        moved(&mut bench);

        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(!index.rows.contains_key(&key("buyer").source()));
        assert!(!armed_at(&bench, "buyer"));
        assert!(!dir.join("snapshot").exists());
        assert!(dir.join(STATE).join("kept").is_file(), "its state stays");
        assert!(!bench.in_force("buyer"));
        assert_eq!(held(&bench, "buyer"), Default::default());
        stopped(&bench, stop, resting, (403, "lane"));
        assert_eq!(told_once(&bench, stop), UNINSTALLED);
    }

    /// Under a locked vault an uninstall of a plugin with an armed row is
    /// 409 `vault` and changes nothing: the index could not lose its key.
    #[test]
    fn an_uninstall_under_a_locked_vault_disarms_nothing() {
        let _one = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::entitlements::vault::lock_session();
        let mut bench = recorded();
        armed_process(&mut bench, "buyer");
        let installed = crate::install::Installed::idle(bench.desk.path());
        let refused = bench.desk.rt.block_on(installed.uninstall("echo"));
        let refused = refused.expect_err("refused");
        let body: serde_json::Value = serde_json::from_slice(&refused.body).expect("JSON");
        assert_eq!((refused.status, &body["error"]), (409, &json!("vault")));
        assert!(armed_at(&bench, "buyer"));
        assert!(bench.desk.path().join("plugins.json").is_file());
        moved(&mut bench);
        assert!(bench.in_force("buyer"));
    }

    /// Decision 12, R13: a desk delete disarms its rows and removes their
    /// files whole, `state/` and a proposal included: its entries cancelled,
    /// its exits left, told once `desk_deleted`. A desk made again with the
    /// same id and a proposal of the same name arms nothing by itself, nor
    /// does the old row's file put back.
    #[test]
    fn a_desk_delete_disarms_and_removes_state() {
        let mut bench = Bench::new(as_is);
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");
        bench.propose("other", "process", "");
        let dir = key("buyer").dir(bench.desk.path());
        std::fs::create_dir_all(dir.join(STATE)).expect("its state");
        std::fs::write(dir.join(STATE).join("kept"), "").expect("a state file");
        let row = std::fs::read(dir.join("row.json")).expect("its row");

        let applied = (bench.state).desk_gone(Some(&bench.desk.vault), "desk", bench.desk.tokio());
        settled(&bench, applied);

        assert!(!bench.desk.path().join("automations").join("desk").exists());
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows.is_empty(), "{index:?}");
        assert!(!bench.in_force("buyer"));
        assert_eq!(held(&bench, "buyer"), Default::default());
        stopped(&bench, stop, resting, (403, "lane"));
        assert_eq!(told_once(&bench, stop), DESK_DELETED);

        bench.propose("buyer", "process", "");
        bench.loaded();
        assert!(!armed_at(&bench, "buyer"));
        assert!(!bench.in_force("buyer"));
        std::fs::write(dir.join("row.json"), row).expect("put back");
        bench.loaded();
        assert!(!bench.in_force("buyer"), "a row put back arms nothing");
    }

    /// A desk deleted under a locked vault: its row is out of force at once,
    /// and the unlock takes its key out of the vault's index.
    #[test]
    fn a_desk_deleted_under_a_locked_vault_leaves_the_index_at_the_unlock() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        let applied = (bench.state).desk_gone(Some(&locked), "desk", bench.desk.tokio());
        settled(&bench, applied);
        assert!(!bench.in_force("buyer"));
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows.contains_key(&key("buyer").source()), "not yet");

        let path = bench.desk.path().to_path_buf();
        let applied = (bench.state).opened(&path, opened(&bench.desk), bench.desk.tokio());
        settled(&bench, applied);
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows.is_empty(), "{index:?}");
    }

    /// A desk deleted under a locked vault, its row's files put back before
    /// the unlock: the row stays out of force, and the unlock takes its key
    /// out of the index, file or none, so nothing arms.
    #[test]
    fn a_desk_deleted_while_locked_arms_nothing_put_back_before_the_unlock() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        let dir = key("buyer").dir(bench.desk.path());
        let row = std::fs::read(dir.join("row.json")).expect("its row");
        let snapshot: Vec<_> = (std::fs::read_dir(dir.join(super::registry::SNAPSHOT))
            .expect("its snapshot"))
        .map(|e| e.expect("a file").path())
        .map(|path| {
            (
                path.file_name().expect("named").to_owned(),
                std::fs::read(&path).expect("read"),
            )
        })
        .collect();
        assert!(!snapshot.is_empty());
        let locked = opened(&bench.desk);
        locked.lock();
        let applied = (bench.state).desk_gone(Some(&locked), "desk", bench.desk.tokio());
        settled(&bench, applied);
        std::fs::create_dir_all(dir.join(super::registry::SNAPSHOT)).expect("put back");
        for (name, bytes) in snapshot {
            std::fs::write(dir.join(super::registry::SNAPSHOT).join(name), bytes)
                .expect("put back");
        }
        std::fs::write(dir.join("row.json"), row).expect("put back");
        let applied = (bench.state).moved(Some(&locked), bench.desk.tokio());
        settled(&bench, applied);
        assert!(!bench.in_force("buyer"));

        let path = bench.desk.path().to_path_buf();
        let applied = (bench.state).opened(&path, opened(&bench.desk), bench.desk.tokio());
        settled(&bench, applied);
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows.is_empty(), "{index:?}");
        assert!(!bench.in_force("buyer"));
        bench.loaded();
        assert!(!bench.in_force("buyer"));
    }

    /// Decision 12, owner call 18: a wake past a row's expiry, before 2b's
    /// own timer (asleep on the wall clock) reads it, is swept: the row is
    /// held `expired` and out of force, its entry resting is cancelled, the
    /// stop over its position works on, its place is refused, the hold is
    /// told once, and no resume lifts it.
    #[test]
    fn an_expired_rows_entry_is_cancelled_within_a_minute_of_a_wake() {
        let clock = Arc::new(Mutex::new(taji_types::clock::now()));
        let read = clock.clone();
        let mut bench = Bench::with(as_is, move |strategies| {
            strategies.clocked(Arc::new(move || *read.lock().expect("the clock")));
        });
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");
        *clock.lock().expect("the clock") += jiff::SignedDuration::from_hours(25);
        let applied = (bench.state).swept(Some(&bench.desk.vault), bench.desk.tokio());
        settled(&bench, applied);

        assert!(!bench.in_force("buyer"));
        let expired = words(super::KernelWhy::Expired);
        assert_eq!(bench.conditions("buyer"), Some(expired));
        stopped(&bench, stop, resting, (409, "held"));
        assert_eq!(told_once(&bench, stop), expired);
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            (&resumed["conditions"], &resumed["state"]),
            (&json!(["expired"]), &json!("held"))
        );
    }

    /// Decision 11: a plugin whose own process turned off holds its
    /// `process` rows `plugin_off`, and its armed child's row trades on; a
    /// resume lifts it only once its process runs again.
    #[test]
    fn a_plugins_process_off_holds_its_process_rows_alone() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        assert_eq!(bench.arm(TOKEN, "seller", &digest).0, 200);
        bench.moved(|now| now.echo.down = true);
        moved(&mut bench);
        assert!(!bench.in_force("buyer"));
        assert_eq!(
            bench.conditions("buyer"),
            Some(words(super::KernelWhy::PluginOff))
        );
        assert!(bench.in_force("seller"));

        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["conditions"], json!(["plugin_off"]));
        bench.moved(|now| now.echo.down = false);
        moved(&mut bench);
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            (&resumed["lifted"], &resumed["state"]),
            (&json!(["plugin_off"]), &json!("armed"))
        );
        let facts = lane_asked(&bench, "facts", "buyer", json!({}));
        assert!(facts.is_ok(), "{facts:?}");
    }

    /// A plugin recorded installed and enabled that no process of the
    /// registry runs (a boot refused it) is off: its rows hold `plugin_off`.
    #[test]
    fn a_recorded_plugin_that_does_not_run_is_off() {
        let state = tempfile::tempdir().expect("a state dir");
        record_echo(state.path());
        let registry = Arc::new(crate::plugin::Registry::default());
        let current = super::running(state.path(), Arc::downgrade(&registry));
        let now = current("echo").expect("recorded");
        assert!(now.off && !now.down, "{now:?}");
        assert_eq!(
            super::installed(state.path(), "echo").map(|p| p.off),
            Some(false)
        );
    }

    /// Every strategy the kernel lists, as the wire serves it.
    fn listed(bench: &Bench) -> Vec<serde_json::Value> {
        let rows = serde_json::to_value(bench.state.strategies_listed()).expect("JSON");
        rows.as_array().expect("a list").clone()
    }

    /// `name`'s listed row, its proposal where `proposed`.
    fn listed_row(bench: &Bench, name: &str, proposed: bool) -> serde_json::Value {
        let rows = listed(bench);
        let found = (rows.iter())
            .find(|row| row["name"] == name && (row["state"] == "proposed") == proposed);
        found
            .cloned()
            .unwrap_or_else(|| panic!("{name} listed: {rows:?}"))
    }

    /// Whether `name`'s lane refuses its sends as held: a `place` its door
    /// would otherwise answer (here, its body refused) is refused before it.
    fn lane_holds(bench: &Bench, name: &str) -> bool {
        match lane_asked(bench, "place", name, json!({})) {
            Err(refusal) => refusal.status == 409 && refusal.error == "held",
            Ok(_) => false,
        }
    }

    /// Each listed row its plugin's own process trades reads `armed` where
    /// its lane takes its sends, and `held` or `expired` where it refuses them.
    fn agrees_with_the_lane(bench: &Bench) {
        for row in listed(bench) {
            if row["state"] == "proposed" || row["runner"] != "process" {
                continue;
            }
            let name = row["name"].as_str().expect("a name");
            assert_eq!(row["state"] != "armed", lane_holds(bench, name), "{row}");
        }
    }

    /// Each holder's hold reads under its holder with its reason, yours and
    /// your agent's and the plugin's own, on every listing; a row nothing
    /// holds reads `armed` with none; each agrees with what its lane does.
    #[test]
    fn a_held_row_lists_each_holder_and_its_reason() {
        let mut bench = Bench::new(as_is);
        for name in ["buyer", "halted", "watched", "own"] {
            armed_process(&mut bench, name);
        }
        assert_eq!(bench.asked(TOKEN, "halted", "halt").0, 200);
        let (status, _) = bench.act(AGENT, "watched", "halt", json!({"reason": "too fast"}));
        assert_eq!(status, 200);
        lane_asked(&bench, "hold", "own", json!({"reason": "its own"})).expect("held");

        let holds = |bench: &Bench, name| listed_row(bench, name, false)["holds"].clone();
        let none = json!({"person": null, "agent": null, "source": null, "kernel": null});
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "armed");
        assert_eq!(holds(&bench, "buyer"), none);
        assert_eq!(listed_row(&bench, "halted", false)["state"], "held");
        assert_eq!(holds(&bench, "halted")["person"], "halted by you");
        assert_eq!(holds(&bench, "watched")["agent"], "too fast");
        assert_eq!(holds(&bench, "own")["source"], "its own");
        for name in ["halted", "watched", "own"] {
            assert_eq!(listed_row(&bench, name, false)["conditions"], json!([]));
        }
        agrees_with_the_lane(&bench);
        // Once the registry loads again, the same.
        bench.loaded();
        assert_eq!(holds(&bench, "own")["source"], "its own");
        agrees_with_the_lane(&bench);
    }

    /// No listing says `armed` for a row its lane refuses: a plugin whose
    /// process turned off holds its rows `plugin_off`, signed where the vault
    /// is open and kept unsigned under a locked one, and its account's
    /// approvals turned on hold them `approvals_on`.
    #[test]
    fn a_row_the_kernel_holds_never_reads_armed() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.echo.down = true);
        let applied = (bench.state).moved(Some(&locked), bench.desk.tokio());
        settled(&bench, applied);
        let row = listed_row(&bench, "buyer", false);
        assert_eq!(
            (&row["state"], &row["conditions"], &row["holds"]["kernel"]),
            (
                &json!("held"),
                &json!(["plugin_off"]),
                &json!(words(super::KernelWhy::PluginOff))
            )
        );
        agrees_with_the_lane(&bench);
        moved(&mut bench);
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "held");
        agrees_with_the_lane(&bench);

        bench.moved(|now| now.echo.down = false);
        moved(&mut bench);
        assert_eq!(bench.asked(TOKEN, "buyer", "resume").0, 200);
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "armed");
        agrees_with_the_lane(&bench);
        let vault = opened(&bench.desk);
        crate::strategies::arm::tests::switch(&mut bench, true, Some(&vault));
        let row = listed_row(&bench, "buyer", false);
        assert_eq!(
            (&row["state"], &row["conditions"], &row["by_hand"]),
            (&json!("held"), &json!(["approvals_on"]), &json!(true))
        );
        agrees_with_the_lane(&bench);
    }

    /// Rows loaded under a locked vault read held `vault_locked`, as their
    /// lanes hold them, and arm nothing until the unlock verifies them.
    #[test]
    fn a_row_under_a_locked_vault_reads_held_vault_locked() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        let current: super::Current =
            Arc::new(|id| (id == "echo").then(crate::trading::automated::plugin));
        let strategies = super::Strategies::over(bench.desk.path(), Some(&locked), current);
        let rows = strategies.listed(None, &|_| None);
        let [row] = rows.as_slice() else {
            panic!("one row: {rows:?}")
        };
        assert_eq!(row.state, crate::wire::strategies::RowState::Held);
        assert_eq!(row.conditions, [super::KernelWhy::VaultLocked]);
        let lane = &strategies.lane_rows()[&key("buyer").seat()];
        assert!(lane.armed.is_none());
        assert_eq!(lane.held, Some(words(super::KernelWhy::VaultLocked)));
    }

    /// A brokerage this launch left out, its plugin recorded turned off,
    /// holds the rows on its accounts `plugin_off`, as a disable holds a
    /// plugin's own; the record alone, read by no launch, holds none.
    #[test]
    fn a_brokerage_left_out_holds_the_rows_on_its_accounts() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        let account = listed_row(&bench, "buyer", false)["account"].clone();
        let path = (bench.desk.path().join("accounts"))
            .join(format!("{}.json", account.as_str().expect("a handle")));
        let mut row: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("its account")).expect("a row");
        row["brokerage"] = json!("brokery");
        std::fs::write(&path, row.to_string()).expect("written");
        let conditions = |bench: &Bench| {
            let current: super::Current =
                Arc::new(|id| (id == "echo").then(crate::trading::automated::plugin));
            let strategies =
                super::Strategies::over(bench.desk.path(), Some(&bench.desk.vault), current);
            let rows = strategies.listed(None, &|_| None);
            let [row] = rows.as_slice() else {
                panic!("one row: {rows:?}")
            };
            row.conditions.contains(&super::KernelWhy::PluginOff)
        };
        assert!(!conditions(&bench), "its brokerage is on");
        let off = json!({"brokery": {"version": "", "publisher": "Taji", "sha256": "", "lines": [], "enabled": false, "written": null, "bundled": true}});
        std::fs::write(bench.desk.path().join("plugins.json"), off.to_string()).expect("recorded");
        assert!(conditions(&bench), "its brokerage left out");
    }

    /// A row past its expiry reads `expired` from the instant the wall clock
    /// passes it, as the gate refuses it, and once swept still: a resume
    /// leaves it so.
    #[test]
    fn an_expired_row_reads_expired() {
        let clock = Arc::new(Mutex::new(taji_types::clock::now()));
        let read = clock.clone();
        let mut bench = Bench::with(as_is, move |strategies| {
            strategies.clocked(Arc::new(move || *read.lock().expect("the clock")));
        });
        armed_process(&mut bench, "buyer");
        let expires = listed_row(&bench, "buyer", false)["expires"].clone();
        assert!(expires.is_string(), "{expires}");
        *clock.lock().expect("the clock") += jiff::SignedDuration::from_hours(25);
        let row = listed_row(&bench, "buyer", false);
        assert_eq!(
            (&row["state"], &row["conditions"]),
            (&json!("expired"), &json!(["expired"]))
        );
        let applied = (bench.state).swept(Some(&bench.desk.vault), bench.desk.tokio());
        settled(&bench, applied);
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "expired");
        agrees_with_the_lane(&bench);
        assert_eq!(bench.asked(TOKEN, "buyer", "resume").0, 200);
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "expired");
    }

    /// A proposal awaiting its arm is listed `proposed`, beside its key's
    /// armed row where it has one; a disarmed row is listed no more.
    #[test]
    fn a_proposal_awaits_its_arm_and_a_disarmed_row_is_gone() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        bench.propose("buyer", "process", "again");
        bench.propose("seller", "child", "");
        let row = listed_row(&bench, "seller", true);
        assert_eq!(
            (&row["runner"], &row["armed_at"], &row["program_digest"]),
            (&json!("child"), &json!(null), &json!(null))
        );
        assert_eq!(row["capital_usd"], "500");
        assert_eq!(
            listed_row(&bench, "buyer", true)["key"],
            "seat:desk/echo/buyer"
        );
        assert_eq!(listed_row(&bench, "buyer", false)["state"], "armed");

        assert_eq!(bench.asked(TOKEN, "buyer", "disarm").0, 200);
        let names: Vec<_> = (listed(&bench).into_iter())
            .map(|row| (row["name"].clone(), row["state"].clone()))
            .collect();
        assert_eq!(
            names,
            [
                (json!("buyer"), json!("proposed")),
                (json!("seller"), json!("proposed"))
            ]
        );
    }

    /// Each change of what the list reads is told, so the wire frames it: a
    /// proposal, an arm put on the root, a plugin's hold and release, a halt.
    #[test]
    fn each_change_of_the_list_is_framed() {
        let mut bench = Bench::new(as_is);
        let told = Arc::new(Mutex::new(0_u32));
        let count = told.clone();
        (bench.lanes).framed_by(Arc::new(move || *count.lock().expect("a count") += 1));
        let times = || *told.lock().expect("a count");
        bench.propose("buyer", "process", "");
        assert_eq!(times(), 1, "the proposal");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest).0, 200);
        assert_eq!(times(), 2, "the arm, once on the root");
        lane_asked(&bench, "hold", "buyer", json!({"reason": "its own"})).expect("held");
        lane_asked(&bench, "release", "buyer", json!({})).expect("released");
        assert_eq!(times(), 4, "the hold and the release");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert_eq!(times(), 5, "the halt");
    }

    /// `link`'s `allocated_usd` is the capital of the rows whose orders the
    /// gate takes now, in force and unheld; each row its account lists is the
    /// listing's own, and it names nothing beyond its key's parts, its
    /// account's handle, and what it was armed with.
    #[test]
    fn allocated_usd_is_what_the_gate_takes_orders_for() {
        let mut bench = Bench::new(as_is);
        for name in ["buyer", "seller", "halted"] {
            armed_process(&mut bench, name);
        }
        bench.propose("asked", "process", "");
        assert_eq!(bench.asked(TOKEN, "halted", "halt").0, 200);
        let path = bench.desk.path().to_path_buf();
        let link = crate::entitlements::link::linked_at(
            &path,
            &taji_trading::accounts::read_all(&path),
            &taji_trading::hub::Vendors::default(),
            || bench.state.strategies_listed(),
            &std::collections::BTreeMap::new(),
            &std::collections::BTreeMap::new(),
            &std::collections::BTreeMap::new(),
        );
        let gated = (["buyer", "seller", "halted"].into_iter())
            .filter(|name| bench.in_force(name) && held(&bench, name).is_empty())
            .count();
        assert_eq!(gated, 2);
        let account = &link["accounts"][0];
        assert_eq!(account["allocated_usd"], json!((500 * gated).to_string()));
        assert_eq!(account["strategies"], json!(listed(&bench)));
        let mut members: Vec<&str> = (account["strategies"][0].as_object().expect("a row").keys())
            .map(String::as_str)
            .collect();
        members.sort_unstable();
        assert_eq!(
            members,
            [
                "account",
                "armed_at",
                "by_hand",
                "capital_usd",
                "caps",
                "conditions",
                "desk",
                "expires",
                "holds",
                "key",
                "name",
                "orders",
                "plugin",
                "plugin_live",
                "program_digest",
                "runner",
                "side",
                "state",
            ]
        );
        assert_eq!(account["strategies"][0]["account"], account["id"]);
    }

    /// An order the hold cancelled is no longer working; one it left, or
    /// whose cancel the venue refused or did not confirm, still is. Only the
    /// row's own account's positions are named.
    #[test]
    fn a_hold_events_working_orders_are_those_its_cancels_did_not_end() {
        let ids: Vec<uuid::Uuid> = (0..4).map(|_| taji_types::ids::mint("intent")).collect();
        let position = |symbol: &str| Position {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            qty: Decimal::new(-3, 0),
            basis: Some(Decimal::ONE_HUNDRED),
            mark: None,
        };
        let held = taji_trading::Held {
            positions: vec![
                ("taji_sim".into(), position("SPY")),
                ("other".into(), position("QQQ")),
            ],
            working: ids.clone(),
            cancelled: vec![
                (ids[0], CancelOutcome::Canceled),
                (
                    ids[1],
                    CancelOutcome::Refused {
                        reason: "429".into(),
                    },
                ),
                (
                    ids[2],
                    CancelOutcome::Unresolved {
                        reason: "no answer".into(),
                    },
                ),
            ],
            left: vec![(
                ids[3],
                "an exit pair over its position, not an entry".into(),
            )],
        };
        let hold = Hold {
            seat: "desk/echo/buyer".into(),
            account: "taji_sim".into(),
            holder: StrategyHolder::Kernel,
            reason: "crashed: it exited five times in ten minutes".into(),
            conditions: vec![KernelWhy::Crashed],
        };
        let event = held_event(&hold, &held);
        assert_eq!(
            event.positions,
            [StrategyPosition {
                symbol: "SPY".into(),
                qty: "-3".into()
            }]
        );
        let still: Vec<String> = ids[1..].iter().map(ToString::to_string).collect();
        assert_eq!(event.working, still);
        assert_eq!(event.conditions, [KernelWhy::Crashed]);
    }
}
