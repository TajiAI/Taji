//! Every order Taji works itself, on every account, for every source: the legs
//! and stops no venue holds. ONE per process ([`crate::TradingRoot::exits`]).
//!
//! Whether a print or a quote reached a level is `taji_brokerage::supervisor`,
//! pure. What is here is the rest: one live-only hub stream per (feed symbol,
//! product) however many accounts, owners and levels read it, a market exit
//! placed through [`TradingRoot::place_as`] as `Exit(owner)` (the gate, the
//! journal and the FSM see it as any order), `<state dir>/exits.json` so a
//! relaunch re-holds what is owed, and a frame on `trading/exits` for every
//! outcome. Nothing here reads a desk, a pane or the window. While a level, an
//! activation or a spread tranche is watched the kernel holds one assertion
//! against idle sleep ([`Awake`]), window or none.
//!
//! A level is judged on each update of its feed as it arrives ([`feed_of`]):
//! its `on`'s symbol and judge (a plan tranche's stop on another symbol), else
//! its own position's prints, but an option's quotes, the side that crosses
//! it last (a stop below on the ask, a level above on the bid); the price its
//! judge reads ([`supervisor::price_of`]) through [`seen_print`].
//!
//! A spread's exits are judged on its net instead ([`Exits::supervise`]):
//! from its entry's first fill, on each row of its `spread:` quotes stream
//! ([`spread_key`]), `fill::judge(SpreadStop)` over its net bar, and a trip
//! places the reversed spread at its natural through `place_as`. A leg not
//! live disconnects the stream: no net, nothing judged, the gap framed once
//! its rows return. Its tranches' states are kept beside the levels, so
//! a relaunch re-holds a spread still supervised or whose close still rests,
//! its legs and exits read off the order in the read model.
//!
//! That close is watched until the venue's orders say it is over
//! ([`Exits::watch_close`]), by a relaunch too, and no other is sent before. A row
//! past its tranche's stop that its price no longer crosses cancels it, once;
//! a take's is not chased. Expired, or cancelled so, what it left unfilled is
//! supervised again; ended by anybody else, or lost, its tranche is suspended.
//!
//! The rules every close keeps:
//! - Sized at the trip, one function for every `Exit` close
//!   ([`Exits::room`]): the position on the closing side, no more than a
//!   venue listing read after the book's last fill there holds, less what
//!   every order of the book and every order the venue works outside Taji
//!   still trades on that side, less every exit decided here the book does
//!   not hold yet, on a book refolded then, under one lock; nothing while a
//!   break is open on the symbol. An equity's or an option's close says it
//!   closes (`effect: close`). Nothing left: nothing sent,
//!   framed why; where only an open break, the listing or an order
//!   reconcile lost leaves nothing, the level is suspended naming it
//!   instead, the position may still be there. A
//!   spread's legs are each sized so; legs that no longer form the combo
//!   send nothing and fail the tranche.
//! - Bound to the position it was held over ([`Bound`]), a mark that never
//!   moves: one binding per account and symbol, made by an arm even when the
//!   venue holds every pair, and kept, with its owner, by an edit whoever
//!   makes it ([`Bind::Keep`]); an edit with none, or over an ended one, is
//!   refused. A flat or reversing step after it, ours or the venue's, or a
//!   venue listing flat after a pass after it, ends that position; its levels,
//!   its binding and its spread's supervision are released, `released: flat`,
//!   and never fire on a position opened after. Released on its next print or
//!   quote row, or, where no fill ended it (the venue's word adopted: a
//!   symbol change, an option's adjustment) or a spread's legs are flat, on
//!   the change of its account's book ([`Exits::on_book`]), so a symbol that
//!   never prints again holds nothing. A relaunch holding levels or
//!   bindings reads the venue at once.
//! - Never fired on a cross while Taji was closed ([`seen`]): watching
//!   a level restarts at a launch and its read back's landing. A print stamped
//!   before that which reached the level suspends it, as does the first print
//!   after it beyond the level; a print stamped before the hold is not the
//!   level's, both read on this computer's clock ([`Behind`]). While the read
//!   back is out, nothing fires and a cross suspends. A root built in place of
//!   another in a running Taji ([`Watch`]) restarts nothing that one watched,
//!   and reads back only what it could not.
//!   A suspension is framed `flagged` once, kept in `exits.json`, carried by
//!   every hold of that tranche's leg, and lifts only by the edit that moves
//!   it ([`Exits::lift`]). A spread's first net after a relaunch or its read
//!   back that is past an exit suspends that tranche until its position ends.
//! - Suspended, never rescaled, across a corporate action: the first update
//!   of a New York day that judges anything held on an equity (an option's,
//!   its underlying) reads that equity's corporate actions first
//!   ([`Exits::screen`]), and a split, reverse split or symbol change ex that
//!   day suspends every level, activation and spread tranche held on it
//!   before the day, framed `flagged`. Where no provider answers within
//!   [`ACTIONS_WAIT`], that is framed once, they stay live, and their rows
//!   say so (`ExitRow::actions_unchecked`) until a read answers: that one,
//!   late, or one an update asks [`ACTIONS_AGAIN`] after it failed. A day's
//!   reads hold its updates no longer than [`ACTIONS_WAIT`] in all. A short or
//!   an excess reconcile adopts that no fill Taji saw explains suspends the
//!   account's levels and activations held on that symbol before it
//!   ([`Exits::unseen`]).
//! - Judged inside its position's own session only (an equity's or option's
//!   regular hours, a future's Globex day): a print outside it is neither judged nor
//!   flagged, and the first one inside it past the level fires.
//! - Fired on the first live print through a level while Taji runs, however
//!   far past: a feed's lapse, or its prints lost behind (`Update::Lost`),
//!   restarts nothing; the gap's 1m bars are read once on the next row and a
//!   cross only they show is noted, never fired. No close waiting on its
//!   answer holds up its feed.
//!   While the account's close is out ([`Clearances::close`]) nothing fires;
//!   once it ends, the next print through does.
//! - A close that never reached the venue (refused here, a halt, a 429, not
//!   sent) holds its tranche again, live: said once per reason, asked again
//!   by a print in a later second, and once the reason repeats no sooner than
//!   [`ASK_AGAIN`].
//! - A close the venue refuses, no order made, holds its tranche again; a
//!   level whose own close, or its position's, was refused before is
//!   suspended instead, the venue's reason its words, and a spread's tranche
//!   fails. That count is this run's, never saved: a relaunch allows one more.
//! - A close whose outcome is unknown, its answer lost, keeps its tranche out
//!   and fires nothing more of its account's on the symbol until the venue's
//!   orders say ([`settled`]): filled, it is done; lost or ended unfilled,
//!   its tranche is held again as a refused close's is. Meanwhile
//!   `exits.json` holds that tranche, its level suspended, so a relaunch
//!   holds it so.
//! - Judged on a live feed only: every stream is opened live-only, never on
//!   a plugin's process, and a hold with none is refused; a delayed tick
//!   lapses its stream, nothing judged until a live source answers its
//!   reopen. A level saved with none is held at boot lapsed, framed once. A tick level whose quotes carry no last is
//!   framed once, and arming a new one is refused.
//! - Fired once: the decision is written to `exits.json` before its submit and
//!   cleared on the answer, a spread's in the save that marks its tranche; one
//!   found at boot is noticed `unresolved`, never sent again, and a level's
//!   tranche, kept beside it, is held again suspended.
//! - Never dropped silently: an entry of `exits.json` that does not read is
//!   noticed at boot, and a save of it that fails is framed once and tried
//!   again until one is written.
//! - What boot says (an unresolved exit, an unbound account's level, a
//!   dropped entry, an expired activation, a spread not in the book; a plan,
//!   staged draft or account file that does not read) is the exits read's
//!   `notices`, kept for the run: no client has joined to hear a frame of it.
//!
//! An arm or a move of an `on` stop reads the feed's live price first
//! ([`Exits::current`]) and is refused when the level is already past it or
//! there is none.
//!
//! An order whose `activate` price rule no venue of its account holds, or
//! whose rule names a `judge`, is held here too ([`Exits::activate`]), judged
//! as a level is: on its rule symbol's live-only stream per its judge (when it
//! names none, as a level's own: a print, an option's crossing quote side),
//! only inside the order instrument's own session, by
//! [`seen`]. Its hold reads the live price first and is refused when the rule
//! already passes or there is none. The first update from its hold on that
//! passes places it once, the rule cleared, under its own id; a relaunch's
//! first update past it suspends it instead, framed `flagged`, kept in
//! `exits.json` and never sent until a cancel or its time in force ends it;
//! a gap's 1m bars that pass it are noted, never fired. One wake ends it at
//! its time in force. It fires only while Taji runs. A close of its symbol
//! withdraws it as an order at the venue ([`Exits::withdraw_activations`]). One
//! that ended unsent is kept in `exits.json` for [`ENDED_KEPT`], so its id still
//! answers.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use stadium::actor::{CancelOutcome, SubmitOutcome, order_legs};
use stadium::event::{EventKind, TerminalSource, TerminalState};
use stadium::halt::HaltController;
use stadium::journal::Journal;
use stadium::lifecycle::OrderState;
use stadium::projection::source_key;
use taji_brokerage::capabilities::held_rule;
use taji_brokerage::fill::{self, Model, Verdict};
use taji_brokerage::intent::{
    self, NetPrice, OrderIntent, OrderKind, OrderSource, PositionIntentEffect, Predicate,
    PriceRule, Side, Tif, Tranche,
};
use taji_brokerage::order::Leg;
use taji_brokerage::reference::Caev;
use taji_brokerage::spread::NetQuote;
use taji_brokerage::supervisor::{
    self, Judge, On, QuoteSide, SupervisedLevel, TriggerDirection, reached, trips,
};
use taji_brokerage::trips::Step;
use taji_brokerage::{
    DataProduct, EquitySession, Policy, ProviderId, StreamAsk, Subject, Update, VenueReads,
};
use taji_types::{Adjustment, Timeframe};
use tokio::sync::{broadcast, watch};
use tokio::task::AbortHandle;
use uuid::Uuid;

use crate::awake::Awake;
use crate::clearance::{Clearance, Clearances};
use crate::commands::{HumanOrder, Track};
use crate::error::TradingError;
use crate::hub::{Feed, Hub, reference};
use crate::journal::NotifyingJournal;
use crate::model::ModelEvent;
use crate::read_model::{AccountView, OrderView, ReadModel, listed_id};
use crate::root::TradingRoot;

const NODE: &str = "trading/exits";
/// What the assertion against sleep says holds it ([`Awake`]).
const WHY: &str = "Taji holds an exit";
/// The wait before a reopen after a refused one, or after a lapse with
/// nothing delivered since its open, doubling to [`MAX_WAIT`].
const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait before a reopen (an exit never waits long for its
/// feed).
const MAX_WAIT: Duration = Duration::from_secs(5);
/// A spread tranche's note, and every frame's lead, once its position is gone.
const RELEASED: &str = "released: flat";
/// The least seconds between two asks of a close, or of a cancel, that the
/// same reason keeps from the venue: each ask of a close is a journal row.
const ASK_AGAIN: i64 = 5;
/// The reason Taji's cancel of a spread's close is journaled for, by which a
/// relaunch tells it from anybody else's.
const OUTRUN: &str = "its stop is past and its price no longer crosses";
/// How a release frame says a position ended, unless no fill ended it.
const FLAT: &str = "is flat or was closed since";

/// How long a relaunch's read back ([`Exits::read_back`]) waits for the
/// venue's first listing, in steps.
const LISTING_WAITS: u32 = 120;
const LISTING_WAIT: Duration = Duration::from_millis(250);

/// `(account, owner key)`: one owner's levels in one account.
type Key = (String, String);

/// `(account, symbol)`: the position one binding is held over.
type Item = (String, String);

/// `(feed symbol, product)`: one live-only hub stream levels are judged on.
pub(crate) type StreamKey = (Subject, DataProduct);

/// How long `current` waits on a probe for a live price, and how long a tick
/// reader's quote stream may quote with no print before it is framed.
const PROBE_WAIT: Duration = Duration::from_secs(3);
/// The longest corporate-actions reads hold a day's updates or a reconcile
/// pass: a stop at the open never waits on a slow provider.
pub(crate) const ACTIONS_WAIT: Duration = Duration::from_secs(2);

/// How long a failed save of `exits.json` waits to be tried again.
const SAVE_AGAIN: Duration = Duration::from_secs(5);
/// How long after a corporate-actions read that failed an update asks again,
/// in seconds of the feed's time.
const ACTIONS_AGAIN: i64 = 60;
/// The longest a live print is on its way, in seconds: what is more of its
/// lateness is this computer's clock ([`Behind`]).
const ON_ITS_WAY: i64 = 2;
/// How old the registry's last update may be for `current` to price off it.
const FRESH_S: i64 = 10;

/// One registry stream ([`Exits::streams`]).
struct Stream {
    task: AbortHandle,
    /// The last update's own, not `Feed::provider` (stale after a reroute).
    provider: Option<ProviderId>,
    state: StreamState,
    /// The last quote and the last print, each with the UTC second it
    /// arrived: `current` prices them with the asking judge. Both, since a
    /// provider sends an index's print and quote as a pair. Cleared by a lapse.
    last: Vec<(Update, i64)>,
    /// The UTC second it first lapsed and why, taken by the first update
    /// after its reopen, which reads the gap ([`Exits::note_gap`]).
    lapsed_at: Option<(i64, String)>,
    /// A print came since it opened or last lapsed.
    printed: bool,
    /// When its first quote since it opened or last lapsed came.
    quoted: Option<tokio::time::Instant>,
    /// Its quotes were framed carrying no last price.
    said_unpriced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StreamState {
    Opening,
    Live,
    Lapsed(String),
}

/// The position a [`Exits::hold`] binds its levels to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bind {
    /// The position held now, for this owner: a plan armed, a new bracket.
    Fresh(OrderSource),
    /// The one the account's binding on the symbol is held over, under that
    /// binding's owner, whoever edits: a price move or a size edit.
    Keep,
}

/// What an exit Taji mints is sent for: a held level on a symbol, or a
/// supervised spread's tranche, by the spread's entry id.
#[derive(Debug, Clone, Copy)]
pub enum MintedFor<'a> {
    Level(&'a str),
    Spread(Uuid),
}

/// Told each exit's id as it is minted, before its place ([`Exits::on_minted`]).
pub type Minted = dyn Fn(MintedFor<'_>, Uuid) + Send + Sync;

/// Every order Taji works itself, on every account, for every source: brackets'
/// legs and stops no venue holds. ONE per process; one hub stream per symbol
/// and product its levels, activations and spreads' legs read, however many
/// accounts and owners hold them.
pub struct Exits {
    held: Mutex<BTreeMap<String, Held>>,
    /// The accounts the root bound.
    accounts: BTreeSet<String>,
    /// Set by the root once it is shared; an exit places through it.
    root: OnceLock<Weak<TradingRoot>>,
    /// What boot found on disk and could not resume, read for the run.
    notices: Mutex<Vec<String>>,
    /// Each account's own net, which bounds every exit.
    read_model: Arc<ReadModel>,
    hub: Arc<Hub>,
    /// What a stream task's panic halts.
    halt: Arc<HaltController<NotifyingJournal>>,
    path: PathBuf,
    events: broadcast::Sender<ModelEvent>,
    runtime: tokio::runtime::Handle,
    me: Weak<Exits>,
    /// Each supervised spread, by the entry's id.
    spreads: Mutex<HashMap<Uuid, Spread>>,
    /// `exits.json`'s spreads of an account this root did not bind, written
    /// back unworked.
    kept: Map<String, Value>,
    /// Each chase crossing a spread, by the order's intent id: its legs,
    /// whose `spread:` stream it reads.
    crossing: Mutex<HashMap<Uuid, Vec<intent::Leg>>>,
    /// Each close and each order going out, on every account.
    clearances: Clearances,
    /// Each activation that passed, from its pass until its place answers.
    firing: Mutex<HashMap<Uuid, (OrderIntent, Firing)>>,
    /// Each activation that ended with no order the read model holds
    /// (released, expired, refused before the venue), saved for
    /// [`ENDED_KEPT`], so `orders/<id>` still answers and a claim of its id
    /// is `Known`.
    ended: Mutex<HashMap<Uuid, Ended>>,
    /// Set by [`Self::quiesce`]: nothing is judged, placed or written again.
    quiet: std::sync::atomic::AtomicBool,
    /// The last save failed: [`Self::save_again`] is at it.
    unsaved: std::sync::atomic::AtomicBool,
    /// Where these leave what they watch to the exits built in their place.
    watch: Watch,
    /// Each exit decided and not yet answered, by the id it is sent under.
    fired: Mutex<BTreeMap<Uuid, Latch>>,
    /// Each position an arm bound, with or without levels Taji holds, and
    /// its owner: what a [`Bind::Keep`] keeps; gone once released flat.
    bindings: Mutex<BTreeMap<Item, (Bound, OrderSource)>>,
    /// Each account's position steps over the outside fills read once at
    /// boot back to its earliest binding ([`Self::read_back`]), apart from
    /// the book. `None`: a [`Watch`] brought the account, and no read of it.
    back: Mutex<BTreeMap<String, Option<Vec<Step>>>>,
    /// The accounts whose read back is out: none of their bindings is judged.
    reading: Mutex<BTreeSet<String>>,
    /// Held while a close is sized and latched: two trips never size off the
    /// same shares.
    sizing: tokio::sync::Mutex<()>,
    /// Who is told each account's exits as they are minted; a dropped one is
    /// told nothing.
    minted: Mutex<BTreeMap<String, Vec<Weak<Minted>>>>,
    /// Each equity's New York day its corporate actions were last asked for
    /// and how that stands ([`Self::screen`]).
    screened: Mutex<BTreeMap<Subject, (jiff::civil::Date, Screen)>>,
    /// Each equity whose last corporate-actions read got no answer, with its
    /// notice: what its `trading/exits` rows carry until a read answers.
    unchecked: Mutex<BTreeMap<Subject, String>>,
    /// One live-only stream per (feed symbol, product) a level, an
    /// activation or a spread's leg reads; locked after `held` and
    /// `spreads`, never across an await.
    streams: Mutex<BTreeMap<StreamKey, Stream>>,
    /// Wakes the one task that ends activations at their time in force
    /// ([`Self::spawn_wake`]).
    wake: Arc<tokio::sync::Notify>,
    /// The assertion that keeps this computer from idle sleep while anything
    /// is held ([`Self::keep_awake`]); locked last.
    awake: Mutex<Awake>,
    /// A test's gate between an activation's pass and its place.
    #[cfg(test)]
    fire_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// A test's gate between a level's latch and its submit.
    #[cfg(test)]
    pub(crate) exit_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// A test's gate between a spread close's answer and its tranche's save.
    #[cfg(test)]
    close_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// A test's gate before a day's corporate-actions read: a hung provider.
    #[cfg(test)]
    actions_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// A test's panic in each stream task on its next update.
    #[cfg(test)]
    panics: std::sync::atomic::AtomicBool,
}

/// The position an owner's levels on a symbol are held over: the second its
/// first level there was held, and how many flat or reversing steps the book
/// showed in that second then. A step after it, one more in it, or a venue
/// listing flat after a pass after it, ends that position ([`Exits::ended`]);
/// what is read later about before it never does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Bound {
    since: i64,
    seen: usize,
}

/// What a running Taji's exits watch, passed from each root to the one built
/// in its place, whose [`Exits::boot`] watches it on: Taji never closed between
/// the two. Empty at a launch.
#[derive(Clone, Default)]
pub struct Watch(Arc<Mutex<Watched>>);

/// What one [`Exits`] left in a [`Watch`] as it ended, beside its last save.
#[derive(Default)]
struct Watched {
    /// Each account it judged, with its [`Exits::back`]. One it did not bind,
    /// or whose read back was still out, was not watched.
    back: BTreeMap<String, Option<Vec<Step>>>,
    held: BTreeMap<String, Held>,
    spreads: HashMap<Uuid, Spread>,
}

impl Watch {
    /// Whether both are one run's.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn take(&self) -> Watched {
        std::mem::take(&mut *self.lock())
    }

    fn leave(&self, watched: Watched) {
        *self.lock() = watched;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Watched> {
        (self.0.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Watched {
    /// The level `key` held on `symbol` as `h`, where it was watched.
    fn level(&self, symbol: &str, key: &Key, h: &HeldLevel) -> Option<&HeldLevel> {
        self.back.get(&key.0)?;
        let (_, levels, _) = self.held.get(symbol)?.owners.get(key)?;
        levels.iter().find(|was| was.level == h.level)
    }

    /// `a` where it was watched.
    fn activation(&self, a: &Activation) -> Option<&Activation> {
        self.back.get(&a.intent.account)?;
        let symbol = a.intent.kind.instrument().id();
        (self.held.get(&symbol)?.activations).get(&a.intent.intent_id)
    }

    /// Whether no net of `account`'s spread `id` was judged since watching
    /// began ([`Spread::first`]).
    fn first(&self, account: &str, id: Uuid) -> bool {
        !self.back.contains_key(account) || self.spreads.get(&id).is_none_or(|was| was.first)
    }
}

/// How an equity's corporate actions of one day stand ([`Exits::screen`]).
enum Screen {
    /// A read is out: closed once it answered, or held an update for as long
    /// as it may.
    Out(watch::Receiver<()>),
    /// The read the update stamped `asked` began failed; the day's reads may
    /// hold an update `left` more.
    Unanswered {
        asked: i64,
        left: Duration,
    },
    Checked,
}

/// How far a feed's stamps run behind this computer's clock, shown by the
/// prints one hold hears: a hold is stamped on that clock, its prints by the
/// feed, and on a fast one every print would read as from before the hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Behind {
    #[default]
    Unread,
    /// One print came this late, taken then (ns). It alone shows nothing: a
    /// feed's first may be an old one sent again.
    Once { late: i64, taken: i64 },
    /// In seconds, and kept: the clock the hold was stamped on.
    Shown(i64),
}

impl Behind {
    /// `update` read, and the seconds that bring its stamp onto this
    /// computer's clock. Shown by a print as late as one taken a second or
    /// more before it, to the second: old prints sent again come in one burst,
    /// or each less late than the last. What a live print is late on its way
    /// ([`ON_ITS_WAY`]) is not counted, so none from before the hold reads as
    /// after it.
    fn read(&mut self, update: &Update) -> i64 {
        const SECOND: i64 = 1_000_000_000;
        let (stamped, taken) = match update {
            Update::Trade(t) => (t.ts_event, t.ts_init),
            Update::Quote(q) => (q.ts_event, q.ts_init),
            _ => return 0,
        };
        // One the feed does not stamp is on this computer's clock already.
        let Some(late) = stamped.map(|at| taken - at) else {
            return 0;
        };
        match *self {
            Self::Shown(_) => {}
            // Later than the last: an old one again.
            Self::Once { late: was, .. } if late - was >= SECOND => {}
            Self::Once {
                late: was,
                taken: at,
            } if was - late < SECOND => {
                if taken - at >= SECOND {
                    *self = Self::Shown((late.min(was) / SECOND - ON_ITS_WAY).max(0));
                }
            }
            Self::Unread | Self::Once { .. } => *self = Self::Once { late, taken },
        }
        match self {
            Self::Shown(behind) => *behind,
            Self::Unread | Self::Once { .. } => 0,
        }
    }
}

/// An exit decided and not yet answered, written before its submit: a crash
/// between the two is noticed `unresolved` at relaunch, never sent again.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Latch {
    account: String,
    /// What fired, as its frames name it.
    what: String,
    /// `(symbol, side, qty)` per leg it closes: in flight until the book
    /// holds its order.
    legs: Vec<(String, Side, Decimal)>,
    /// The spread tranche it closes.
    spread: Option<(Uuid, usize)>,
    /// The held tranche it closes, which `exits.json` holds suspended until
    /// the answer ([`Exits::save`]): a crash in between holds it so.
    #[serde(skip)]
    tranche: Option<Unconfirmed>,
}

/// What a close on one side of one symbol may still send ([`Exits::room`]).
pub(crate) struct Room {
    held: Decimal,
    /// What the book alone holds, which the venue's word may lower.
    book: Decimal,
    working: Decimal,
    flight: Decimal,
    /// The open break on the symbol, which leaves nothing held.
    broken: Option<Uuid>,
    /// The orders working on that side and what each has left there: ours by
    /// id, the venue's by its own.
    pub(crate) orders: Vec<(String, Decimal)>,
}

impl Room {
    pub(crate) fn free(&self) -> Decimal {
        (self.held - self.working - self.flight).max(Decimal::ZERO)
    }

    pub(crate) fn held(&self) -> Decimal {
        self.held
    }

    /// The room beside the orders `counted` alone, and every exit in flight;
    /// `None` where there is neither.
    pub(crate) fn beside(mut self, counted: impl Fn(&str) -> bool) -> Option<Self> {
        self.orders.retain(|(id, _)| counted(id));
        self.working = self.orders.iter().map(|(_, qty)| *qty).sum();
        (self.working + self.flight > Decimal::ZERO).then_some(self)
    }

    /// Why nothing is free where the book alone would leave some: the venue
    /// is in doubt, not the position gone.
    fn doubt(&self) -> Option<String> {
        if !self.free().is_zero() || self.book <= self.working + self.flight {
            return None;
        }
        Some(match self.broken {
            Some(id) => format!("break {id} is open"),
            None => format!("the venue lists {} held, the book {}", self.held, self.book),
        })
    }
}

impl std::fmt::Display for Room {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(id) = self.broken {
            return write!(f, "break {id} is open");
        }
        write!(
            f,
            "held {}, working {}, in flight {}",
            self.held, self.working, self.flight
        )
    }
}

/// A level tripped, its latch written under `id`, held over `bound`; `held`
/// its tranche's levels as they were held, for a refused close to restore.
struct Tripped {
    id: Uuid,
    account: String,
    owner: OrderSource,
    level: SupervisedLevel,
    bound: Bound,
    held: Vec<HeldLevel>,
    /// The exit's reference price and its instant.
    ref_price: Decimal,
    asof: jiff::Timestamp,
    /// The print or quote that tripped it.
    print: Print,
    /// Its owner's trips' leave to go out, given at the trip.
    cleared: Arc<Clearance>,
}

/// What tripped a level: its feed's price, that update's instant, and when it
/// arrived.
struct Print {
    price: Decimal,
    at: i64,
    arrived: std::time::Instant,
}

/// Where a passed activation is between its pass and the venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Firing {
    Pending,
    /// A cancel released it before its submit: it sends nothing.
    Released,
    /// Past the last check: a cancel now goes to the venue.
    Sent,
}

/// One exit tranche of a spread as `orders/<id>` shows it: `take` and `stop`
/// in the entry's word, `net` the spread's quote last judged, `sent` the
/// reversed spread's intent id.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct SpreadTranche {
    /// Its index among the spread's tranches.
    pub tranche: usize,
    /// The combos it exits.
    pub qty: Decimal,
    /// The take net price; `null` on a runner.
    pub take: Option<Decimal>,
    /// The stop net price.
    pub stop: Decimal,
    pub state: TrancheState,
    /// The spread's quote last judged; `null` before one.
    pub net: Option<NetQuote>,
    /// The intent id of the reversed spread it sent; `null` until it sends.
    #[schemars(with = "Option<String>")]
    pub sent: Option<Uuid>,
    /// Why it was suspended, failed or ended, or why no quote judged it; `null` otherwise.
    pub note: Option<String>,
}

/// Where an exit tranche of a spread stands.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TrancheState {
    Supervised,
    /// Its net was past an exit when Taji began watching again, or a leg's
    /// equity has a split, reverse split or symbol change ex today (`note`
    /// says which): never judged again, held until its position ends.
    Suspended,
    Sent,
    Failed,
    Ended,
}

impl TrancheState {
    /// Still Taji's: supervised, or suspended until its position ends.
    fn held(self) -> bool {
        matches!(self, Self::Supervised | Self::Suspended)
    }
}

/// One spread's exit tranches, whose they are, and what they are judged on:
/// its `spread:` quotes stream, each row ([`Exits::spread_update`]).
#[derive(Clone)]
struct Spread {
    account: String,
    owner: OrderSource,
    rows: Vec<SpreadTranche>,
    legs: Vec<intent::Leg>,
    net: NetPrice,
    exits: Vec<Tranche>,
    /// Watching began again (a boot, or its account's read back landing)
    /// and no net is judged since: a net past an exit suspends its tranche.
    first: bool,
    /// The tranches whose close is decided and not yet saved sent or failed:
    /// no other update trips them meanwhile.
    closing: BTreeSet<usize>,
    /// What this run knows of each tranche's closes, by its index.
    closes: BTreeMap<usize, Closes>,
}

/// What this run knows of one spread tranche's closes.
#[derive(Debug, Clone, Default)]
struct Closes {
    /// Its last close may still fill: watched ([`Exits::watch_close`]).
    out: Option<Cancel>,
    /// The combos that close filled that are off its row's `qty` already.
    counted: Decimal,
    /// The venue refused one: refusing another fails the tranche.
    refused: bool,
    /// As [`HeldLevel::unsent`].
    unsent: Option<(String, i64)>,
}

impl Closes {
    /// What `close`, `row`'s last, filled, off its `qty`: told of late too.
    fn count(&mut self, row: &mut SpreadTranche, close: &OrderView) {
        let filled = combos_filled(close);
        row.qty -= filled - std::mem::replace(&mut self.counted, filled);
    }
}

/// Who asked a spread tranche's close cancelled, this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cancel {
    Unasked,
    /// Taji, and the venue has it or may: never asked twice.
    Asked,
    /// Taji, on the row stamped this second, and the venue did not take it:
    /// asked again by one [`ASK_AGAIN`] later.
    Untaken(i64),
    /// Somebody else.
    Theirs,
}

/// What a spread tranche's close, once answered or over, leaves of it.
enum Left {
    /// It may still fill, unconfirmed for this reason or acked.
    Out(Option<String>),
    Filled,
    /// Over with this many combos filled: the rest is supervised again.
    Again(&'static str, Decimal),
    /// Nothing reached the venue.
    Unsent(String),
    /// The venue refused it.
    Refused(String),
    /// Not Taji's to send again.
    Suspended(String),
    Failed(String),
}

impl Spread {
    /// Its exits off `kind`'s, `None` for any other kind.
    fn of(
        account: &str,
        owner: OrderSource,
        kind: &OrderKind,
        rows: Vec<SpreadTranche>,
        first: bool,
    ) -> Option<Self> {
        let OrderKind::Spread {
            legs, net, exits, ..
        } = kind
        else {
            return None;
        };
        Some(Self {
            account: account.to_string(),
            owner,
            rows,
            legs: legs.clone(),
            net: net.clone(),
            exits: exits.clone(),
            first,
            closing: BTreeSet::new(),
            closes: BTreeMap::new(),
        })
    }

    /// Whether `tranche`'s close may still fill.
    fn out(&self, tranche: usize) -> bool {
        (self.closes.get(&tranche)).is_some_and(|c| c.out.is_some())
    }

    /// Whether a tranche is still Taji's: held, or its close out.
    fn worked(&self) -> bool {
        (self.rows.iter()).any(|r| r.state.held() || self.out(r.tranche))
    }

    /// Its `spread:` quotes stream while a tranche is still Taji's.
    fn keys(&self) -> impl Iterator<Item = StreamKey> {
        self.worked().then(|| spread_key(&self.legs)).into_iter()
    }
}

/// An order held until its one price rule passes, as composed; watched as a
/// [`HeldLevel`] is ([`seen`]).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Activation {
    intent: OrderIntent,
    track: Track,
    /// When it was held: its time in force runs from here.
    held_utc: i64,
    /// The first second watched: when it was held, or when a relaunch held
    /// it again.
    #[serde(skip)]
    from_utc: i64,
    /// Why it is not judged: crossed while Taji was closed, or a corporate
    /// action ([`Exits::screen`], [`Exits::unseen`]). Saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suspended: Option<String>,
    /// The first update judged since a boot is not yet seen.
    #[serde(skip)]
    first: bool,
    /// As [`HeldLevel::behind`].
    #[serde(skip)]
    behind: Behind,
}

/// An activation that ended with no order the read model holds, as
/// `exits.json` keeps it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Ended {
    intent: OrderIntent,
    state: ActivationState,
    why: String,
    ended_utc: i64,
}

/// How long an ended activation is kept: the longest an order lives.
const ENDED_KEPT: i64 = 90 * 86_400;

/// One level held, and how Taji watches it ([`seen_print`]).
#[derive(Debug, Clone)]
struct HeldLevel {
    level: SupervisedLevel,
    /// UTC second first held at this price: no print before it is this level's.
    at: i64,
    /// UTC second Taji last began watching it: `at`, raised by a launch or a
    /// read back landing.
    from: i64,
    /// How far its feed's stamps run behind the clock `at` and `from` are on.
    behind: Behind,
    /// Watching restarted at `from` and no print since is judged yet.
    first: bool,
    /// Why it is not judged: a cross while Taji was closed, the venue
    /// refusing its close twice, or a corporate action ([`Exits::screen`],
    /// [`Exits::unseen`]).
    suspended: Option<String>,
    /// The venue refused a close of it, or of its account's position, once:
    /// a refusal of its own close next suspends it ([`Exits::send_level`]).
    refused: bool,
    /// Why its last close never reached the venue, and the last second no
    /// reach stamped by fires ([`turned_away`]); a send clears it.
    unsent: Option<(String, i64)>,
}

/// What one print is to one held level.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Skip,
    Suspend,
    Fire,
}

/// Why a cross before watching restarted suspends a level.
const CLOSED: &str = "Taji was closed";

#[derive(Clone, Default)]
struct Held {
    /// Each owner's levels and the position they are held over.
    owners: BTreeMap<Key, (OrderSource, Vec<HeldLevel>, Bound)>,
    /// Each exit sent here whose outcome is unknown, by its id: none of its
    /// account's levels here fires meanwhile.
    out: BTreeMap<Uuid, Unconfirmed>,
    /// The orders in this symbol held until their rule passes, by intent id.
    activations: BTreeMap<Uuid, Activation>,
}

/// A tranche whose close is decided and not known done, as `exits.json`
/// holds it meanwhile: its level suspended, so a relaunch holds it so
/// ([`Exits::save`]).
#[derive(Debug, Clone)]
struct Unconfirmed {
    account: String,
    owner: OrderSource,
    bound: Bound,
    levels: Vec<HeldLevel>,
}

impl Unconfirmed {
    /// `held`, the tranche `level`'s close `id` closes, `level` suspended.
    fn of(
        id: Uuid,
        account: &str,
        owner: &OrderSource,
        bound: Bound,
        held: Vec<HeldLevel>,
        level: &SupervisedLevel,
    ) -> Self {
        let why = format!("its close {id} was not confirmed when Taji closed; move or close it");
        Self {
            account: account.to_string(),
            owner: owner.clone(),
            bound,
            levels: suspended_at(held, level, &why),
        }
    }
}

impl Exits {
    /// Reads `<state_dir>/exits.json`, re-holds every level in it, and opens
    /// one feed per symbol; re-holds every spread with a tranche still
    /// supervised whose order the read model holds. A level or spread of an
    /// account this root did not bind stays on disk, unworked, noticed once
    /// per account; a feed that will not open is framed and retried; an entry
    /// that does not read is noticed and not held. What `watch` holds is
    /// watched on, all else from now.
    pub(crate) fn boot(
        accounts: BTreeSet<String>,
        read_model: Arc<ReadModel>,
        hub: Arc<Hub>,
        halt: Arc<HaltController<NotifyingJournal>>,
        state_dir: &Path,
        watch: Watch,
    ) -> Arc<Self> {
        let watched = watch.take();
        let path = state_dir.join("exits.json");
        let mut dropped = Vec::new();
        let mut saved = match std::fs::read(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Value::Null,
            read => read
                .map_err(|err| err.to_string())
                .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|err| err.to_string()))
                .unwrap_or_else(|err| {
                    dropped.push(format!("the whole file ({err})"));
                    Value::Null
                }),
        };
        let saved_spreads = saved
            .as_object_mut()
            .and_then(|file| file.remove("spreads"))
            .unwrap_or_default();
        let saved_activations = saved
            .as_object_mut()
            .and_then(|file| file.remove("activations"))
            .unwrap_or_default();
        let now = taji_types::clock::now().as_second();
        let mut ended = HashMap::new();
        let saved_ended = saved
            .as_object_mut()
            .and_then(|file| file.remove("ended"))
            .unwrap_or_default();
        for (id, saved) in saved_ended.as_object().into_iter().flatten() {
            match serde_json::from_value::<Ended>(saved.clone()) {
                Ok(end) if now - end.ended_utc > ENDED_KEPT => {}
                Ok(end) => {
                    ended.insert(end.intent.intent_id, end);
                }
                Err(_) => dropped.push(format!("ended activation {id}")),
            }
        }
        let unresolved: BTreeMap<Uuid, Latch> = saved
            .as_object_mut()
            .and_then(|file| file.remove("fired"))
            .map(|fired| {
                serde_json::from_value(fired).unwrap_or_else(|_| {
                    dropped.push("the exits decided and not yet answered".into());
                    BTreeMap::new()
                })
            })
            .unwrap_or_default();
        let mut bindings = BTreeMap::new();
        let saved_bindings = saved
            .as_object_mut()
            .and_then(|file| file.remove("bindings"))
            .unwrap_or_default();
        for (key, entry) in saved_bindings.as_object().into_iter().flatten() {
            let read = key.split_once('|').and_then(|(account, symbol)| {
                let bound = Bound {
                    since: entry["since"].as_i64()?,
                    seen: usize::try_from(entry["seen"].as_u64()?).ok()?,
                };
                let owner = entry["owner"].as_str().and_then(owner_of)?;
                Some(((account.to_string(), symbol.to_string()), (bound, owner)))
            });
            match read {
                Some((item, binding)) => {
                    bindings.insert(item, binding);
                }
                None => dropped.push(format!("binding {key}")),
            }
        }
        let mut unbound = BTreeSet::new();
        let mut expired_at_boot = Vec::new();
        let mut kept = Map::new();
        let mut found = Vec::new();
        for (key, entry) in saved_spreads.as_object().into_iter().flatten() {
            let Some((account, id)) = key.split_once('|') else {
                dropped.push(format!("spread {key}"));
                continue;
            };
            if !accounts.contains(account) {
                unbound.insert(account.to_string());
                kept.insert(key.clone(), entry.clone());
                continue;
            }
            match (
                id.parse::<Uuid>(),
                entry["owner"].as_str().and_then(owner_of),
            ) {
                (Ok(id), Some(owner)) => {
                    found.push((account.to_string(), id, owner, &entry["tranches"]));
                }
                _ => dropped.push(format!("spread {key}")),
            }
        }
        let exits = Arc::new_cyclic(|me| Self {
            held: Mutex::default(),
            accounts,
            root: OnceLock::new(),
            notices: Mutex::default(),
            read_model,
            crossing: Mutex::default(),
            hub,
            halt,
            path,
            events: broadcast::channel(64).0,
            runtime: tokio::runtime::Handle::current(),
            me: me.clone(),
            spreads: Mutex::default(),
            kept,
            clearances: Clearances::default(),
            firing: Mutex::default(),
            ended: Mutex::new(ended),
            quiet: std::sync::atomic::AtomicBool::new(false),
            unsaved: std::sync::atomic::AtomicBool::new(false),
            watch,
            // Kept until boot serves it as a notice, counted in flight meanwhile.
            fired: Mutex::new(unresolved.clone()),
            bindings: Mutex::new(bindings),
            back: Mutex::new(watched.back.clone()),
            reading: Mutex::default(),
            sizing: tokio::sync::Mutex::new(()),
            minted: Mutex::default(),
            screened: Mutex::default(),
            unchecked: Mutex::default(),
            streams: Mutex::default(),
            awake: Mutex::new(if cfg!(test) {
                Awake::none(WHY, "-i")
            } else {
                Awake::new(WHY, "-i")
            }),
            wake: Arc::default(),
            #[cfg(test)]
            fire_gate: Mutex::default(),
            #[cfg(test)]
            exit_gate: Mutex::default(),
            #[cfg(test)]
            close_gate: Mutex::default(),
            #[cfg(test)]
            actions_gate: Mutex::default(),
            #[cfg(test)]
            panics: std::sync::atomic::AtomicBool::new(false),
        });
        let (mut held_again, mut gone) = (0, Vec::new());
        let aside: Option<PathBuf>;
        {
            let mut held = exits.lock();
            for (symbol, owners) in saved.as_object().into_iter().flatten() {
                let Some(owners) = owners.as_object() else {
                    dropped.push(format!("held exits on {symbol}"));
                    continue;
                };
                for (key, entry) in owners {
                    let read = key.split_once('|').and_then(|(account, owner)| {
                        Some((
                            account,
                            owner,
                            owner_of(owner)?,
                            levels_of(&entry["levels"], now)?,
                            Bound {
                                since: entry["since"].as_i64()?,
                                seen: usize::try_from(entry["seen"].as_u64()?).ok()?,
                            },
                        ))
                    });
                    let Some((account, owner, source, levels, bound)) = read else {
                        dropped.push(format!("held exits {key} on {symbol}"));
                        continue;
                    };
                    if levels.is_empty() {
                        continue;
                    }
                    if !exits.accounts.contains(account) {
                        unbound.insert(account.to_string());
                    }
                    let key = (account.to_string(), owner.to_string());
                    let levels = (levels.into_iter())
                        .map(|h| match watched.level(symbol, &key, &h) {
                            Some(was) => HeldLevel {
                                suspended: h.suspended,
                                ..was.clone()
                            },
                            None => h,
                        })
                        .collect();
                    (held.entry(symbol.clone()).or_default().owners)
                        .insert(key, (source, levels, bound));
                }
            }
            for (id, saved) in saved_activations.as_object().into_iter().flatten() {
                let read = serde_json::from_value::<Activation>(saved.clone())
                    .ok()
                    .filter(|a| activation_key(a).is_some());
                let Some(mut activation) = read else {
                    dropped.push(format!("held activation {id}"));
                    continue;
                };
                if expired(&activation, now) {
                    expired_at_boot.push(activation.intent);
                    continue;
                }
                match watched.activation(&activation) {
                    Some(was) => {
                        (activation.from_utc, activation.first) = (was.from_utc, was.first);
                        activation.behind = was.behind;
                    }
                    None => (activation.from_utc, activation.first) = (now, true),
                }
                if !exits.accounts.contains(&activation.intent.account) {
                    unbound.insert(activation.intent.account.clone());
                }
                held.entry(activation.intent.kind.instrument().id().to_string())
                    .or_default()
                    .activations
                    .insert(activation.intent.intent_id, activation);
            }
            let mut spreads = exits.spreads();
            for (account, id, owner, tranches) in found {
                let Some(view) = exits.read_model.order(&account, id) else {
                    gone.push(id);
                    continue;
                };
                let Some(mut rows) =
                    unsupervised(&view.intent.kind).and_then(|rows| restored(rows, tranches))
                else {
                    dropped.push(format!("spread {account}|{id}"));
                    continue;
                };
                // A close decided before the crash is never decided again.
                for (latch_id, latch) in &unresolved {
                    if let Some(row) = latch
                        .spread
                        .filter(|(spread, _)| *spread == id)
                        .and_then(|(_, tranche)| rows.get_mut(tranche))
                    {
                        row.state = TrancheState::Failed;
                        row.note = Some(unresolved_frame(*latch_id, latch));
                    }
                }
                let first = watched.first(&account, id);
                let Some(mut spread) = Spread::of(&account, owner, &view.intent.kind, rows, first)
                else {
                    continue;
                };
                for row in &mut spread.rows {
                    let close = (row.sent).and_then(|id| exits.read_model.order(&account, id));
                    let Some(close) = close else { continue };
                    let closes = spread.closes.entry(row.tranche).or_default();
                    if row.state != TrancheState::Sent {
                        closes.count(row, &close);
                    } else if Closing::of(Some(&close)) != Closing::Filled {
                        // Watched on from [`Self::bind`].
                        closes.out = Some(Cancel::Unasked);
                    }
                }
                if spread.worked() {
                    spreads.insert(id, spread);
                    held_again += 1;
                }
            }
            for key in exits.read_keys(&held, &spreads) {
                exits
                    .stream_on(&key, true)
                    .expect("a boot's refused stream retries");
            }
            // The file as read outlives the save that drops what did not read.
            let stamp = taji_types::clock::now().as_millisecond();
            aside = (!dropped.is_empty())
                .then(|| {
                    exits
                        .path
                        .with_file_name(format!("exits.json.unread-{stamp}"))
                })
                .filter(|aside| std::fs::rename(&exits.path, aside).is_ok());
            for intent in &expired_at_boot {
                exits.end_activation(intent.clone(), ActivationState::Expired, expiry(intent));
            }
            exits.save(&held, &spreads);
        }
        let mut notices: Vec<String> = expired_at_boot.iter().map(expired_frame).collect();
        notices.extend(
            unresolved
                .iter()
                .map(|(id, latch)| unresolved_frame(*id, latch)),
        );
        notices.extend(
            dropped.into_iter().map(|what| {
                format!("dropped at boot: {what} in exits.json does not read; not held")
            }),
        );
        notices
            .extend(aside.map(|aside| {
                format!("exits.json did not read whole; kept as {}", aside.display())
            }));
        notices.extend(unbound.into_iter().map(|account| {
            format!("held exits on {account} are not worked: the account is not bound")
        }));
        notices.extend(
            gone.into_iter()
                .map(|id| format!("spread {id} not in the book")),
        );
        notices.extend(crate::accounts::unread(state_dir).into_iter().map(|file| {
            format!(
                "the account in {} is left out: the file does not read, and is left as it was",
                file.display()
            )
        }));
        for notice in notices {
            exits.notice(notice);
        }
        // Served now, so no longer in flight.
        for id in unresolved.keys() {
            exits.unlatch(*id);
        }
        if held_again > 0 {
            // A tick later, so the subscribers the boot hands the frame to hear it.
            let me = exits.me.clone();
            exits.runtime.spawn(async move {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if let Some(exits) = me.upgrade() {
                    exits.changed();
                }
            });
        }
        exits.spawn_wake();
        exits
    }

    /// One task for every activation's time in force: asleep until the
    /// earliest ends ([`Self::expire`]), or until an activation is held.
    fn spawn_wake(&self) {
        let (me, wake) = (self.me.clone(), self.wake.clone());
        self.runtime.spawn(async move {
            let mut due = None;
            loop {
                // Upgraded only between waits: a strong `Exits` held across
                // one would keep its `Drop` from ever running.
                let next = {
                    let Some(exits) = me.upgrade() else {
                        return;
                    };
                    if let Some(end) = due.take() {
                        exits.expire(end);
                    }
                    exits.next_expiry()
                };
                let woken = wake.notified();
                match next {
                    Some(end) => {
                        let left = end - taji_types::clock::now().as_second();
                        let wait = Duration::from_secs(u64::try_from(left).unwrap_or_default());
                        tokio::select! {
                            () = woken => {}
                            () = tokio::time::sleep(wait) => due = Some(end),
                        }
                    }
                    None => woken.await,
                }
            }
        });
    }

    /// When the earliest held activation's time in force ends.
    fn next_expiry(&self) -> Option<i64> {
        if self.quiet() {
            return None;
        }
        (self.lock().values())
            .flat_map(|entry| entry.activations.values())
            .filter_map(|a| expires_utc(&a.intent.kind, a.held_utc))
            .min()
    }

    /// Ends unsent each activation whose time in force ended by `end`, or by
    /// now if later: framed `expired`, its stream dropped once nothing reads it.
    fn expire(&self, end: i64) {
        if self.quiet() {
            return;
        }
        let now = end.max(taji_types::clock::now().as_second());
        let ended = {
            let mut held = self.lock();
            let mut ended = Vec::new();
            for entry in held.values_mut() {
                entry.activations.retain(|_, a| {
                    let gone = expired(a, now);
                    if gone {
                        ended.push(a.intent.clone());
                    }
                    !gone
                });
            }
            if ended.is_empty() {
                return;
            }
            held.retain(|_, entry| !entry.is_empty());
            for intent in &ended {
                self.end_activation(intent.clone(), ActivationState::Expired, expiry(intent));
            }
            self.save(&held, &self.spreads());
            ended
        };
        for intent in ended {
            self.failed(&expired_frame(&intent));
        }
    }

    /// A change of `account`'s book: each position of it that ended on a
    /// step no fill made, the venue's word adopted (a symbol change, an
    /// option's adjustment), releases what was held over it, framed so,
    /// never waiting on a print its symbol may not carry again; and each
    /// spread of it past judging ends ([`Self::spread_over`]), never waiting
    /// on a row of its quotes. Nothing while its read back is out.
    pub(crate) fn on_book(&self, account: &str) {
        if self.quiet() || !self.accounts.contains(account) || self.reading_back(account) {
            return;
        }
        let adopted: Vec<(String, Key, OrderSource, Bound, Step)> = {
            let held = self.lock();
            let ended = self.read_model.with(account, |view| {
                let mut ended = Vec::new();
                for (symbol, entry) in held.iter() {
                    for (key, (owner, _, bound)) in &entry.owners {
                        if key.0 == account
                            && let Some(step) = ended_by(&view.steps, symbol, *bound)
                            && step.execution_id.is_none()
                        {
                            ended.push((
                                symbol.clone(),
                                key.clone(),
                                owner.clone(),
                                *bound,
                                step.clone(),
                            ));
                        }
                    }
                }
                ended
            });
            ended.unwrap_or_default()
        };
        let mut released = false;
        for (symbol, key, owner, bound, step) in adopted {
            let levels = self.release_bound(&symbol, &key, bound);
            if !levels.is_empty() {
                let why = format!(
                    "went {} to {} at {} with no fill Taji saw",
                    step.before,
                    step.after,
                    utc(step.at)
                );
                self.failed(&released_frame(account, &owner, &symbol, &levels, &why));
                released = true;
            }
        }
        let spreads: Vec<(Uuid, Spread)> = (self.spreads().iter())
            .filter(|(_, s)| s.account == account && s.rows.iter().any(|r| r.state.held()))
            .map(|(id, s)| (*id, s.clone()))
            .collect();
        for (id, s) in spreads {
            self.spread_over(id, &s);
        }
        if released {
            self.changed();
        }
    }

    /// The root an exit places through, once it is shared: each spread's
    /// close a boot found resting is watched from here.
    pub(crate) fn bind(&self, root: Weak<TradingRoot>) {
        let _ = self.root.set(root);
        let out: Vec<(Uuid, usize)> = (self.spreads().iter())
            .flat_map(|(id, s)| s.closes.keys().map(|tranche| (*id, *tranche)))
            .collect();
        for (id, tranche) in out {
            self.watch_close(id, tranche);
        }
    }

    /// The bound accounts with a level or a supervised spread held.
    pub(crate) fn held_accounts(&self) -> BTreeSet<String> {
        let mut accounts: BTreeSet<String> = (self.lock().values())
            .flat_map(|entry| entry.owners.keys().map(|(account, _)| account.clone()))
            .collect();
        accounts.extend(self.spreads().values().map(|s| s.account.clone()));
        accounts.extend(self.bindings().keys().map(|(account, _)| account.clone()));
        accounts.retain(|account| self.accounts.contains(account));
        accounts
    }

    /// Stop judging for good, as a drop would: every stream aborted, nothing
    /// judged, no exit placed and `exits.json` never written again, so the
    /// next root's [`Self::boot`] reads the last save whole, one that failed
    /// tried once more, and what was watched beside it ([`Watch`]).
    pub(crate) fn quiesce(&self) {
        if self.unsaved.load(std::sync::atomic::Ordering::SeqCst) {
            self.save(&self.lock(), &self.spreads());
        }
        self.leave();
        for stream in self.streams().values() {
            stream.task.abort();
        }
        self.awake.lock().expect("never poisoned").set(false);
    }

    /// Quiet from here on, what was watched until now left in its [`Watch`]:
    /// under `held`'s lock, so it is what the last save wrote.
    fn leave(&self) {
        let held = self.lock();
        if self.quiet.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let reading = self.reading();
        let back = self.back();
        let left = Watched {
            back: (self.accounts.iter())
                .filter(|account| !reading.contains(*account))
                .map(|account| (account.clone(), back.get(account).cloned().flatten()))
                .collect(),
            held: held.clone(),
            spreads: self.spreads().clone(),
        };
        self.watch.leave(left);
    }

    /// Where these leave what they watch.
    pub(crate) fn watch(&self) -> &Watch {
        &self.watch
    }

    pub(crate) fn quiet(&self) -> bool {
        self.quiet.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Tell `hook` each exit minted on `account` from now on, while it lives.
    pub fn on_minted(&self, account: &str, hook: &Arc<Minted>) {
        let mut minted = (self.minted.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let hooks = minted.entry(account.to_string()).or_default();
        hooks.retain(|hook| hook.strong_count() > 0);
        hooks.push(Arc::downgrade(hook));
    }

    /// `id`, minted on `account` for `what`, told before it is placed.
    fn minted(&self, account: &str, what: MintedFor<'_>, id: Uuid) {
        let hooks: Vec<Arc<Minted>> = (self.minted.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .map(|hooks| hooks.iter().filter_map(Weak::upgrade).collect())
            .unwrap_or_default();
        for hook in hooks {
            hook(what, id);
        }
    }

    /// Replace what is held on `symbol` in `account` (a rebuild, never a
    /// merge). `bind` names the position the levels are held over ([`Bound`])
    /// and their owner: a [`Bind::Fresh`] hold binds them to the one held now,
    /// even with no levels (an arm whose every pair the venue holds); a
    /// [`Bind::Keep`] keeps the account's binding there, its owner and how
    /// each level left where it was is watched, and is refused with
    /// `released: flat; arm again`, nothing changed, where no binding is held
    /// or its position has ended, unless it holds no level. So an edit never
    /// carries levels onto a position opened since. Either way a tranche's
    /// leg the owner held suspended stays suspended ([`Self::lift`]); while
    /// the account's close is out ([`Self::closing`]), a level at the price,
    /// leg and direction of any it held there keeps that one's suspension and
    /// when it was held.
    /// Opens each level's live stream ([`feed_of`]) none holds yet:
    /// `Err(TradingError::NoSource(why))` when the hub opens none, nothing held.
    pub fn hold(
        &self,
        account: &str,
        symbol: &str,
        levels: Vec<SupervisedLevel>,
        bind: Bind,
    ) -> Result<(), TradingError> {
        let now = taji_types::clock::now().as_second();
        let seen = self
            .read_model
            .with(account, |view| {
                ends(&view.steps, symbol).filter(|s| s.at == now).count()
            })
            .unwrap_or_default();
        let item = (account.to_string(), symbol.to_string());
        {
            let mut held = self.lock();
            let (bound, owner, kept) = match bind {
                // Dropping every level carries nothing onto a new position.
                Bind::Keep => match self.kept(&held, account, symbol) {
                    Ok((bound, owner)) => (bound, owner, true),
                    Err(_) if levels.is_empty() => return Ok(()),
                    Err(err) => return Err(err),
                },
                Bind::Fresh(owner) => (Bound { since: now, seen }, owner, false),
            };
            let key = (account.to_string(), source_key(&owner));
            if levels.is_empty() {
                if let Some(entry) = held.get_mut(symbol) {
                    entry.owners.remove(&key);
                }
                end_if_empty(&mut held, symbol);
            } else {
                held.entry(symbol.to_string()).or_default();
                let opened = keys_of(symbol, &levels)
                    .and_then(|keys| keys.iter().try_for_each(|key| self.stream_on(key, false)));
                if let Err(err) = opened {
                    end_if_empty(&mut held, symbol);
                    self.prune_streams(&held, &self.spreads());
                    return Err(err);
                }
                let entry = held.get_mut(symbol).expect("inserted above");
                let before = (entry.owners.get(&key)).map_or(&[][..], |(_, held, _)| held);
                // While the account's close is out, a re-arm may renumber its
                // tranches: a level's suspension and when it was held follow
                // its price, whichever of the account's holds it was in.
                let parked = self.closing(entry, account, symbol);
                let carried: Vec<&HeldLevel> = (entry.owners.iter())
                    .filter(|(k, _)| **k == key || (parked && k.0 == account))
                    .flat_map(|(_, (_, held, _))| held)
                    .collect();
                let levels: Vec<HeldLevel> = levels
                    .into_iter()
                    .map(|level| {
                        let same = |h: &HeldLevel| {
                            if parked {
                                (h.level.leg, h.level.level, h.level.direction)
                                    == (level.leg, level.level, level.direction)
                            } else {
                                h.level.tranche_id == level.tranche_id && h.level.leg == level.leg
                            }
                        };
                        let suspended = (carried.iter())
                            .filter(|h| same(h))
                            .find_map(|h| h.suspended.clone());
                        let still = before.iter().find(|h| {
                            kept && h.level.tranche_id == level.tranche_id
                                && h.level.leg == level.leg
                                && h.level.level == level.level
                                && h.level.direction == level.direction
                        });
                        let carry = parked.then(|| carried.iter().copied().find(|h| same(h)));
                        let (at, from, behind, first, refused) = (still.or(carry.flatten()))
                            .map_or((now, now, Behind::Unread, false, false), |h| {
                                (h.at, h.from, h.behind, h.first, h.refused)
                            });
                        HeldLevel {
                            level,
                            at,
                            from,
                            behind,
                            first,
                            suspended,
                            refused,
                            unsent: None,
                        }
                    })
                    .collect();
                entry.owners.insert(key, (owner.clone(), levels, bound));
            }
            self.bindings().insert(item, (bound, owner));
            self.save(&held, &self.spreads());
        }
        self.changed();
        Ok(())
    }

    /// Whether an edit may keep `account`'s binding on `symbol`
    /// ([`Bind::Keep`]): `Err` `released: flat; arm again` where none is held
    /// or the position it was held over has ended.
    pub(crate) fn keeps(&self, account: &str, symbol: &str) -> Result<(), TradingError> {
        self.kept(&self.lock(), account, symbol).map(|_| ())
    }

    /// [`Self::keeps`] under `held`'s lock: the binding kept; an ended one is
    /// dropped.
    fn kept(
        &self,
        held: &BTreeMap<String, Held>,
        account: &str,
        symbol: &str,
    ) -> Result<(Bound, OrderSource), TradingError> {
        let item = (account.to_string(), symbol.to_string());
        let kept = self.bindings().get(&item).cloned();
        let refused = || TradingError::Refused(format!("{RELEASED}; arm again"));
        let (bound, owner) = kept.ok_or_else(refused)?;
        if self.read_model.with(account, |view| {
            !self.same_position(account, view, symbol, bound)
        }) == Some(true)
        {
            self.bindings().remove(&item);
            self.save(held, &self.spreads());
            return Err(refused());
        }
        Ok((bound, owner))
    }

    /// Drops `account`'s binding on `symbol` where it is still `bound`.
    fn unbind(&self, account: &str, symbol: &str, bound: Bound) -> bool {
        let mut bindings = self.bindings();
        let item = (account.to_string(), symbol.to_string());
        let ended = bindings.get(&item).is_some_and(|(have, _)| *have == bound);
        if ended {
            bindings.remove(&item);
        }
        ended
    }

    /// Hold `intent` until its one price rule ([`held_rule`]) passes on a
    /// live update of the rule symbol's stream its judge reads ([`held_on`]),
    /// stamped from now on inside the order instrument's session, then place
    /// it through [`TradingRoot::place_as`] under its own id, the rule
    /// cleared, tracked as `track`; its time in force ends it unsent
    /// ([`Self::expire`]). The rule's live price is read first
    /// ([`Self::current`], outside every lock): `Err(TradingError::NoSource)`
    /// with none, `Err(TradingError::Refused)` where it already passes, as
    /// when the hub refuses the stream; nothing held.
    pub(crate) async fn activate(
        &self,
        intent: OrderIntent,
        track: Track,
    ) -> Result<(), TradingError> {
        let Some(rule) = held_rule(&intent.kind).cloned() else {
            return Err(TradingError::Config(
                "Taji holds one price rule with no trigger".into(),
            ));
        };
        let on = held_on(&rule).ok_or_else(|| not_a_symbol(&rule.symbol))?;
        let (price, _) = self.current(&on).await?;
        if passes(&rule, price) {
            return Err(TradingError::Refused(format!(
                "{} {} is {price}, already past the rule {} {}; nothing held",
                rule.symbol,
                judge_word(on.judge),
                op_word(rule.predicate),
                rule.price
            )));
        }
        let key = stream_key(&on.symbol, on.judge);
        let now = self.hub.wall();
        {
            let mut held = self.lock();
            self.stream_on(&key, false)?;
            let symbol = intent.kind.instrument().id().to_string();
            let activation = Activation {
                intent,
                track,
                held_utc: now,
                from_utc: now,
                suspended: None,
                first: false,
                behind: Behind::Unread,
            };
            (held.entry(symbol).or_default().activations)
                .insert(activation.intent.intent_id, activation);
            self.save(&held, &self.spreads());
        }
        self.wake.notify_one();
        self.changed();
        Ok(())
    }

    /// Releases `id` where it is an activation of `account` held, or passed
    /// and not yet sent: `None` when it is neither, `Err` when `source` is a
    /// seat that does not own it.
    pub(crate) fn release_activation(
        &self,
        source: &OrderSource,
        account: &str,
        id: Uuid,
    ) -> Option<Result<(), TradingError>> {
        let owns = |owner: &OrderSource| match source {
            OrderSource::Seat(seat) if owner != source => {
                Err(TradingError::Config(format!("{id} is not {seat}'s")))
            }
            _ => Ok(()),
        };
        {
            let mut held = self.lock();
            let found = held.iter().find_map(|(symbol, entry)| {
                entry
                    .activations
                    .get(&id)
                    .filter(|a| a.intent.account == account)
                    .map(|a| (symbol.clone(), a.intent.clone()))
            });
            if let Some((symbol, intent)) = found {
                if let Err(err) = owns(&intent.source) {
                    return Some(Err(err));
                }
                if let Some(entry) = held.get_mut(&symbol) {
                    entry.activations.remove(&id);
                }
                end_if_empty(&mut held, &symbol);
                self.end_activation(
                    intent,
                    ActivationState::Cancelled,
                    "released before it fired".into(),
                );
                self.save(&held, &self.spreads());
            } else {
                let mut firing = self.firing();
                let (intent, state) = firing.get_mut(&id).filter(|(intent, state)| {
                    intent.account == account && *state != Firing::Sent
                })?;
                if let Err(err) = owns(&intent.source) {
                    return Some(Err(err));
                }
                *state = Firing::Released;
            }
        }
        self.changed();
        Some(Ok(()))
    }

    /// Whether `id`'s place goes on: `false` for an activation a cancel
    /// released after it passed. Past this answer a cancel goes to the venue.
    pub(crate) fn sends(&self, id: Uuid) -> bool {
        match self.firing().get_mut(&id) {
            Some((_, Firing::Released)) => false,
            Some((_, state)) => {
                *state = Firing::Sent;
                true
            }
            None => true,
        }
    }

    /// Whether Taji holds `id` on `account` until its rule passes.
    pub fn holds_activation(&self, account: &str, id: Uuid) -> bool {
        self.lock().values().any(|entry| {
            entry
                .activations
                .get(&id)
                .is_some_and(|a| a.intent.account == account)
        })
    }

    /// The activation under `id` on any account, while Taji holds it, sends
    /// it, or after it ended with no order the read model holds.
    pub(crate) fn activation(&self, id: Uuid) -> Option<OrderIntent> {
        let held = (self.lock().values())
            .find_map(|entry| entry.activations.get(&id).map(|a| a.intent.clone()));
        held.or_else(|| self.firing().get(&id).map(|(intent, _)| intent.clone()))
            .or_else(|| {
                (self.ended.lock())
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&id)
                    .map(|end| end.intent.clone())
            })
    }

    /// The ids Taji holds on `account` until their rules pass.
    pub fn activation_ids(&self, account: &str) -> Vec<Uuid> {
        self.lock()
            .values()
            .flat_map(|entry| entry.activations.values())
            .filter(|a| a.intent.account == account)
            .map(|a| a.intent.intent_id)
            .collect()
    }

    /// The `orders` rows of what Taji holds on `account`.
    pub fn activation_rows(&self, account: &str) -> Vec<HeldOrder> {
        self.lock()
            .values()
            .flat_map(|entry| entry.activations.values())
            .filter(|a| a.intent.account == account)
            .map(|a| held_order(&a.intent, ActivationState::Held, None, a.suspended.as_ref()))
            .collect()
    }

    /// `id`'s `orders` row while Taji holds it, sends it, or after it ended
    /// with no order the read model holds.
    pub fn activation_row(&self, account: &str, id: Uuid) -> Option<HeldOrder> {
        let ours = |intent: &OrderIntent| intent.account == account;
        if let Some(a) = self.lock().values().find_map(|entry| {
            entry
                .activations
                .get(&id)
                .filter(|a| ours(&a.intent))
                .cloned()
        }) {
            return Some(held_order(
                &a.intent,
                ActivationState::Held,
                None,
                a.suspended.as_ref(),
            ));
        }
        if let Some((intent, _)) = self.firing().get(&id).filter(|(intent, _)| ours(intent)) {
            return Some(held_order(intent, ActivationState::Sending, None, None));
        }
        self.ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id)
            .filter(|end| ours(&end.intent))
            .map(|end| held_order(&end.intent, end.state, Some(&end.why), None))
    }

    /// Records `intent` ended now; the caller saves.
    fn end_activation(&self, intent: OrderIntent, state: ActivationState, why: String) {
        let ended_utc = taji_types::clock::now().as_second();
        self.ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                intent.intent_id,
                Ended {
                    intent,
                    state,
                    why,
                    ended_utc,
                },
            );
    }

    fn firing(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, (OrderIntent, Firing)>> {
        self.firing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `(symbol, account)` for every close out ([`Self::closing`]).
    #[cfg(test)]
    pub(crate) fn parked(&self) -> Vec<(String, String)> {
        (self.lock().iter())
            .flat_map(|(symbol, entry)| {
                (entry.out.values()).map(|o| (symbol.clone(), o.account.clone()))
            })
            .chain(self.clearances.closes())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Backdates `id`'s hold to `utc`, as if placed then.
    #[cfg(test)]
    pub(crate) fn held_at(&self, id: Uuid, utc: i64) {
        let mut held = self.lock();
        for entry in held.values_mut() {
            if let Some(a) = entry.activations.get_mut(&id) {
                a.held_utc = utc;
                a.from_utc = utc;
            }
        }
        self.save(&held, &self.spreads());
        self.wake.notify_one();
    }

    /// Whether [`Self::hold`] could hold `levels` on `symbol`: each level's
    /// live stream ([`feed_of`]); asked before any venue call so a refusal
    /// leaves the venue untouched. The probes' `Feed`s drop at once (the hold
    /// reopens).
    pub fn feed_check(&self, symbol: &str, levels: &[SupervisedLevel]) -> Result<(), TradingError> {
        for key in keys_of(symbol, levels)? {
            self.open_stream(&key)?;
        }
        Ok(())
    }

    /// Drops what `owner` holds on `symbol` in `account`, and the binding
    /// there where it is `owner`'s.
    pub fn release(&self, account: &str, owner: &OrderSource, symbol: &str) {
        {
            let mut held = self.lock();
            let levels = (held.get_mut(symbol))
                .and_then(|entry| (entry.owners).remove(&(account.to_string(), source_key(owner))))
                .is_some();
            let item = (account.to_string(), symbol.to_string());
            let bound = {
                let mut bindings = self.bindings();
                let theirs = bindings.get(&item).is_some_and(|(_, by)| by == owner);
                theirs && bindings.remove(&item).is_some()
            };
            if !levels && !bound {
                return;
            }
            end_if_empty(&mut held, symbol);
            self.save(&held, &self.spreads());
        }
        self.changed();
    }

    pub fn held(&self, account: &str, symbol: &str) -> Vec<(OrderSource, Vec<SupervisedLevel>)> {
        self.lock()
            .get(symbol)
            .map(|entry| {
                entry
                    .owners
                    .iter()
                    .filter(|((held_by, _), _)| held_by == account)
                    .map(|(_, (owner, levels, _))| {
                        (
                            owner.clone(),
                            levels.iter().map(|h| h.level.clone()).collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The stop levels Taji holds itself over `account`'s `symbol`, every
    /// owner's, as `(level, qty)`: a suspended one, which nothing sends, left
    /// out.
    pub fn stops(&self, account: &str, symbol: &str) -> Vec<(Decimal, Decimal)> {
        self.lock()
            .get(symbol)
            .map(|entry| {
                entry
                    .owners
                    .iter()
                    .filter(|((held_by, _), _)| held_by == account)
                    .flat_map(|(_, (_, levels, _))| levels)
                    .filter(|h| matches!(h.level.leg, Leg::Stop) && h.suspended.is_none())
                    .map(|h| (h.level.level, h.level.qty))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The `trading/exits` node: one row per symbol, every account in it.
    pub fn node(&self) -> Value {
        let held = self.lock();
        let streams = self.streams();
        let unchecked = self.unchecked();
        let rows: Vec<ExitRow> = held
            .iter()
            .map(|(symbol, entry)| ExitRow {
                symbol: symbol.clone(),
                actions_unchecked: {
                    let equities: BTreeSet<Subject> = held_items(symbol, entry)
                        .filter_map(|i| equity_of(&i))
                        .collect();
                    let words: Vec<&str> = (equities.iter())
                        .filter_map(|e| unchecked.get(e))
                        .map(String::as_str)
                        .collect();
                    (!words.is_empty()).then(|| words.join("; "))
                },
                owners: entry
                    .owners
                    .iter()
                    .map(|((account, owner), (_, levels, _))| ExitOwner {
                        account: account.clone(),
                        owner: owner.clone(),
                        legs: levels
                            .iter()
                            .map(|h| ExitLeg {
                                level: ExitLevel::from(&h.level),
                                suspended: h.suspended.clone(),
                                feed: feed_of(symbol, &h.level).and_then(|(item, judge)| {
                                    let key = stream_key(&item, judge);
                                    Some(streams.get(&key)?.feed(judge, key.1))
                                }),
                            })
                            .collect(),
                    })
                    .collect(),
                activations: entry
                    .activations
                    .values()
                    .map(|a| ExitActivation {
                        order: held_order(
                            &a.intent,
                            ActivationState::Held,
                            None,
                            a.suspended.as_ref(),
                        ),
                        feed: held_rule(&a.intent.kind).and_then(held_on).and_then(|on| {
                            let key = stream_key(&on.symbol, on.judge);
                            Some(streams.get(&key)?.feed(on.judge, key.1))
                        }),
                    })
                    .collect(),
            })
            .collect();
        json!(HeldExits {
            rows,
            notices: self.notices(),
        })
    }

    /// What boot found on disk and could not resume, for the run.
    fn notices(&self) -> Vec<String> {
        (self.notices.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Keep `line` among [`Self::notices`].
    pub(crate) fn notice(&self, line: String) {
        log::warn!("boot: {line}");
        (self.notices.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line);
    }

    /// Frames on `trading/exits`.
    pub fn subscribe(&self) -> broadcast::Receiver<ModelEvent> {
        self.events.subscribe()
    }

    /// Each trip's latch, written beside the held set it left, under its
    /// lock, before any submit: a crash between the two never sends it again.
    fn latch_trips(&self, symbol: &str, trips: &[Tripped]) {
        let mut fired = self.fired();
        for t in trips {
            let held = t.held.clone();
            let latch = trip_latch(t.id, &t.account, &t.owner, symbol, &t.level, t.bound, held);
            fired.insert(t.id, latch);
        }
    }

    /// Each account's latched trips' closes, then its passed activations, one
    /// after another in a task of the account's own: the feed judges its next
    /// update while they wait on their answers, and a release that ends this
    /// feed, aborting its task, never drops a send between its latch and its
    /// answer. Answers the tasks; only a test awaits them.
    fn send_trips(
        &self,
        symbol: &str,
        tripped: Vec<Tripped>,
        passed: Vec<(Activation, Clearance)>,
    ) -> Vec<tokio::task::JoinHandle<()>> {
        let Some(me) = self.me.upgrade() else {
            return Vec::new();
        };
        type Sends = (Vec<Tripped>, Vec<(Activation, Clearance)>);
        let mut accounts: BTreeMap<String, Sends> = BTreeMap::new();
        for t in tripped {
            accounts.entry(t.account.clone()).or_default().0.push(t);
        }
        for (a, cleared) in passed {
            (accounts.entry(a.intent.account.clone()).or_default().1).push((a, cleared));
        }
        let symbol = symbol.to_string();
        (accounts.into_values())
            .map(|(trips, passed)| {
                // Each binding's trips this update: a release frames them all once.
                let mut bindings: BTreeMap<(Key, Bound), Vec<SupervisedLevel>> = BTreeMap::new();
                for t in &trips {
                    let key = (t.account.clone(), source_key(&t.owner));
                    bindings
                        .entry((key, t.bound))
                        .or_default()
                        .push(t.level.clone());
                }
                let (me, symbol) = (me.clone(), symbol.clone());
                self.runtime.spawn(async move {
                    for trip in trips {
                        me.send_level(trip, &symbol, &mut bindings).await;
                    }
                    // After the account's exits, so none of its stops waits on an activation's place.
                    for (activation, cleared) in passed {
                        me.fire(activation, cleared).await;
                    }
                })
            })
            .collect()
    }

    /// One update of `key`'s registry stream: recorded, its day's corporate
    /// actions read first for what it judges ([`Self::screen`]), then every
    /// level reading it judged by [`seen_print`] on the price its judge reads,
    /// each held position's owners released flat first, then every spread it
    /// quotes ([`Self::spread_update`]). The first update after a reopen
    /// reads the gap ([`Self::note_gap`]) and frames it once for each such
    /// spread; a tick level's quotes that carried no print for
    /// [`PROBE_WAIT`] are framed once. Answers the tasks its closes and
    /// activations are sent in ([`Self::send_trips`]), which the stream's
    /// task never awaits and a test does ([`Self::judged`]).
    pub(crate) async fn on_tick(
        &self,
        key: &StreamKey,
        update: Update,
    ) -> Vec<tokio::task::JoinHandle<()>> {
        if self.quiet() {
            return Vec::new();
        }
        let arrived = std::time::Instant::now();
        let now = taji_types::clock::now().as_second();
        let (symbols, ticked) = {
            let held = self.lock();
            let mut symbols = Vec::new();
            let mut ticked = false;
            for (symbol, entry) in held.iter() {
                let judges: Vec<Judge> = (entry.owners.values())
                    .flat_map(|(_, levels, _)| levels)
                    .filter_map(|h| feed_of(symbol, &h.level))
                    .filter(|(item, judge)| stream_key(item, *judge) == *key)
                    .map(|(_, judge)| judge)
                    .collect();
                let activated: Vec<Judge> = (entry.activations.values())
                    .filter(|a| activation_key(a).as_ref() == Some(key))
                    .filter_map(|a| Some(held_on(held_rule(&a.intent.kind)?)?.judge))
                    .collect();
                ticked |= activated.contains(&Judge::Tick) || judges.contains(&Judge::Tick);
                let activated = !activated.is_empty();
                if activated || !judges.is_empty() {
                    symbols.push(symbol.clone());
                }
            }
            (symbols, ticked)
        };
        let spreads: Vec<(Uuid, String)> = (self.spreads().iter())
            .filter(|(_, s)| s.keys().any(|k| k == *key))
            .map(|(id, s)| (*id, s.account.clone()))
            .collect();
        let (gap, unpriced) = {
            let mut streams = self.streams();
            match streams.get_mut(key) {
                None => (None, None),
                Some(stream) => {
                    stream.provider = match &update {
                        Update::Quote(q) => Some(q.provider),
                        Update::Trade(t) => Some(t.provider),
                        _ => stream.provider,
                    };
                    stream.state = StreamState::Live;
                    let kind = std::mem::discriminant(&update);
                    stream
                        .last
                        .retain(|(last, _)| std::mem::discriminant(last) != kind);
                    stream.last.push((update.clone(), now));
                    let mut unpriced = false;
                    match &update {
                        Update::Trade(_) => stream.printed = true,
                        _ => {
                            let since =
                                *stream.quoted.get_or_insert_with(tokio::time::Instant::now);
                            unpriced = key.1 == DataProduct::Quotes
                                && ticked
                                && !stream.printed
                                && !stream.said_unpriced
                                && since.elapsed() >= PROBE_WAIT;
                            stream.said_unpriced |= unpriced;
                        }
                    }
                    (
                        stream.lapsed_at.take().zip(stream.provider),
                        unpriced.then_some(stream.provider),
                    )
                }
            }
        };
        if let Some(provider) = unpriced {
            self.failed(&unpriced_words(&key.0, provider));
        }
        if let Some(((from, why), _)) = &gap {
            for (id, account) in &spreads {
                self.failed(&format!(
                    "spread {id} on {account}: not judged from {} to {}: {why}; a cross in it is not read back",
                    utc(*from),
                    utc(now)
                ));
            }
        }
        if let (Some(((from, _), provider)), Some(me), false) =
            (gap, self.me.upgrade(), symbols.is_empty())
        {
            let key = key.clone();
            // Its own task: live prints never wait on the vendor.
            self.runtime
                .spawn(async move { me.note_gap(&key, provider, from).await });
        }
        if let Some(at) = stamp(&update) {
            self.screen(&symbols, &spreads, at).await;
        }
        let mut sends = Vec::new();
        for symbol in symbols {
            sends.extend(self.on_print(&symbol, key, &update, arrived).await);
        }
        for (id, _) in spreads {
            sends.extend(self.spread_update(id, arrived));
        }
        sends
    }

    /// [`Self::on_tick`], then every task it sent in answered.
    #[cfg(test)]
    pub(crate) async fn judged(&self, key: &StreamKey, update: Update) {
        for send in self.on_tick(key, update).await {
            send.await.expect("the send ran");
        }
    }

    /// [`Self::on_tick`] for what is held on `symbol`: the levels held over
    /// its position, and the activations whose rule it is. A print stamped
    /// outside the symbol's own session is neither judged nor flagged.
    async fn on_print(
        &self,
        symbol: &str,
        key: &StreamKey,
        update: &Update,
        arrived: std::time::Instant,
    ) -> Vec<tokio::task::JoinHandle<()>> {
        let closed = self.closed_owners(symbol).await;
        let (mut released, mut flags) = (Vec::new(), Vec::new());
        let (tripped, passed) = {
            let mut held = self.lock();
            let Some(entry) = held.get_mut(symbol) else {
                return Vec::new();
            };
            entry.owners.retain(|key, (owner, levels, bound)| {
                let gone = closed.contains(&(key.clone(), *bound));
                if gone {
                    let levels: Vec<_> = levels.iter().map(|h| h.level.clone()).collect();
                    released.push(released_frame(&key.0, owner, symbol, &levels, FLAT));
                    self.unbind(&key.0, symbol, *bound);
                }
                !gone
            });
            let closing: BTreeSet<String> = (entry.owners.keys())
                .map(|(account, _)| account.clone())
                .filter(|account| self.closing(entry, account, symbol))
                .collect();
            let class = taji_brokerage::InstrumentClass::of_symbol(symbol);
            let mut out = Vec::new();
            for (owned, (owner, levels, bound)) in entry.owners.iter_mut() {
                let account = &owned.0;
                // Unworked until its account binds, never dropped; its close
                // out, nothing fires, and once it ends the next print through does.
                if !self.accounts.contains(account) || closing.contains(account) {
                    continue;
                }
                let watching = !self.reading_back(account);
                let mut reached = Vec::new();
                for held in levels.iter_mut() {
                    if held.suspended.is_none()
                        && let Some(why) = self.unseen(account, symbol, held.at)
                    {
                        flags.push(flagged_frame(account, owner, symbol, &held.level, &why));
                        held.suspended = Some(why);
                    }
                    let Some((_, judge)) = feed_of(symbol, &held.level)
                        .filter(|(item, judge)| stream_key(item, *judge) == *key)
                    else {
                        continue;
                    };
                    let Some((price, at)) = supervisor::price_of(judge, update) else {
                        continue;
                    };
                    let session = EquitySession::default_for(class, Timeframe::OneMinute);
                    if crate::hub::chart_session(symbol, class, session, at).is_none() {
                        continue;
                    }
                    let behind = held.behind.read(update);
                    match seen_print(held, price, at, behind, watching) {
                        Seen::Skip => {}
                        Seen::Suspend => {
                            let reason = crossed(&held.level, at, CLOSED);
                            flags.push(flagged_frame(account, owner, symbol, &held.level, &reason));
                            held.suspended = Some(reason);
                        }
                        Seen::Fire => reached.push((held.level.clone(), price, at)),
                    }
                }
                // One exit per tranche: a tranche's legs are an OCO, so the
                // one that fires takes its siblings with it.
                let mut fired = BTreeSet::new();
                reached.retain(|(l, ..)| fired.insert(l.tranche_id.clone()));
                if reached.is_empty() {
                    continue;
                }
                // A close that began since the check above keeps them held.
                let on = vec![symbol.to_string()];
                let Ok(cleared) = self.clearances.in_stead(account, on) else {
                    continue;
                };
                let cleared = Arc::new(cleared);
                let (gone, kept) = std::mem::take(levels)
                    .into_iter()
                    .partition::<Vec<_>, _>(|h| fired.contains(&h.level.tranche_id));
                *levels = kept;
                let mark = (self.read_model.book(account).into_iter())
                    .find(|row| row.symbol() == symbol)
                    .and_then(|row| row.mark)
                    .filter(|mark| *mark > Decimal::ZERO);
                out.extend(reached.into_iter().map(|(level, price, at)| {
                    Tripped {
                        id: taji_types::ids::mint("tripped"),
                        account: account.clone(),
                        owner: owner.clone(),
                        held: (gone.iter())
                            .filter(|h| h.level.tranche_id == level.tranche_id)
                            .cloned()
                            .collect(),
                        level,
                        bound: *bound,
                        ref_price: mark.unwrap_or(price),
                        asof: jiff::Timestamp::from_second(at)
                            .unwrap_or_else(|_| taji_types::clock::now()),
                        print: Print { price, at, arrived },
                        cleared: cleared.clone(),
                    }
                }));
            }
            entry.owners.retain(|_, (_, levels, _)| !levels.is_empty());
            self.latch_trips(symbol, &out);
            // A passed activation leaves the held set BEFORE its submit, so
            // no outcome can re-fire it; never judged before boot binds it.
            let mut passed = Vec::new();
            let now = taji_types::clock::now().as_second();
            let mut firing = self.firing();
            entry.activations.retain(|id, a| {
                let Some((rule, on)) = held_rule(&a.intent.kind)
                    .and_then(|rule| Some((rule.clone(), held_on(rule)?)))
                    .filter(|(_, on)| stream_key(&on.symbol, on.judge) == *key)
                else {
                    return true;
                };
                let Some((price, at)) = supervisor::price_of(on.judge, update) else {
                    return true;
                };
                let session = EquitySession::default_for(class, Timeframe::OneMinute);
                if crate::hub::chart_session(symbol, class, session, at).is_none()
                    || self.root.get().is_none()
                    || expired(a, now)
                    || !self.accounts.contains(&a.intent.account)
                {
                    return true;
                }
                let watching = !self.reading_back(&a.intent.account);
                if a.suspended.is_none()
                    && let Some(why) = self.unseen(&a.intent.account, symbol, a.held_utc)
                {
                    flags.push(activation_flag(*id, &a.intent.account, &why));
                    a.suspended = Some(why);
                }
                let suspended = a.suspended.is_some();
                let reached = passes(&rule, price);
                // A close of what it trades out, it neither fires nor is
                // flagged: the close withdraws it, or the next print through
                // after does.
                let mut cleared = None;
                if reached {
                    let on = order_legs(&a.intent.kind);
                    let on = on.into_iter().map(|(on, _)| on.id()).collect();
                    match self.clearances.in_stead(&a.intent.account, on) {
                        Ok(given) => cleared = Some(given),
                        Err(_) => return true,
                    }
                }
                match seen(
                    reached,
                    a.held_utc,
                    a.from_utc,
                    &mut a.first,
                    suspended,
                    at + a.behind.read(update),
                    watching,
                ) {
                    Seen::Skip => true,
                    Seen::Suspend => {
                        let why = format!(
                            "{} crossed {} {} at {} while {CLOSED}",
                            rule.symbol,
                            op_word(rule.predicate),
                            rule.price,
                            utc(at)
                        );
                        flags.push(activation_flag(*id, &a.intent.account, &why));
                        a.suspended = Some(why);
                        true
                    }
                    Seen::Fire => {
                        firing.insert(*id, (a.intent.clone(), Firing::Pending));
                        passed.extend(cleared.map(|cleared| (a.clone(), cleared)));
                        false
                    }
                }
            });
            drop(firing);
            if !out.is_empty() || !passed.is_empty() || !released.is_empty() || !flags.is_empty() {
                self.save(&held, &self.spreads());
            }
            (out, passed)
        };
        for frame in released.into_iter().chain(flags) {
            self.failed(&frame);
        }
        let sends = self.send_trips(symbol, tripped, passed);
        // A close out here is held again into an entry made anew ([`Self::restore`]).
        end_if_empty(&mut self.lock(), symbol);
        sends
    }

    /// Why what `account` held on `symbol` at `since` is suspended: a short
    /// or an excess reconcile adopted after it that no fill Taji saw explains.
    fn unseen(&self, account: &str, symbol: &str, since: i64) -> Option<String> {
        let adopted = self.read_model.with(account, |view| {
            let a = view.unseen_change(symbol, since)?;
            Some(format!(
                "{symbol} went {} to {} at {} with no fill Taji saw; move or close it",
                a.expected, a.actual, a.ts
            ))
        });
        adopted.flatten()
    }

    /// Before the first update of a New York day judges what is held on an
    /// equity (an option's, its underlying), that equity's corporate actions
    /// are read ([`Self::ask_actions`]): a split, a reverse split or a symbol
    /// change ex that day suspends what was held on it before the day
    /// ([`Self::suspend_over`]), never rescaled. Where no provider answers
    /// within [`ACTIONS_WAIT`] it is framed once and what is held stays live
    /// until one does.
    async fn screen(&self, symbols: &[String], spreads: &[(Uuid, String)], at: i64) {
        let Ok(day) = jiff::Timestamp::from_second(at)
            .and_then(|t| t.in_tz("America/New_York"))
            .and_then(|t| t.start_of_day())
        else {
            return;
        };
        let out: Vec<_> = (self.equities(symbols, spreads).into_iter())
            .filter_map(|equity| self.ask_actions(equity, &day, at))
            .collect();
        for mut read in out {
            // Closed, never sent on: `Err` is the read answered or waited out.
            let _ = read.changed().await;
        }
    }

    /// The read of `equity`'s corporate actions on `day` an update stamped
    /// `at` waits on, begun in a task of its own where none is out: `None`
    /// once one answered, and for [`ACTIONS_AGAIN`] after one failed. The
    /// day's reads hold its updates [`ACTIONS_WAIT`] in all; one still out
    /// then goes on, its answer taken when it comes.
    fn ask_actions(
        &self,
        equity: Subject,
        day: &jiff::ZonedDateTime,
        at: i64,
    ) -> Option<watch::Receiver<()>> {
        let (on, since) = (day.date(), day.timestamp().as_second());
        let mut screened = self.screened();
        let today = (screened.get(&equity)).and_then(|(of, stands)| (*of == on).then_some(stands));
        let (first, left) = match today {
            None => (true, ACTIONS_WAIT),
            Some(Screen::Checked) => return None,
            Some(Screen::Out(read)) => return Some(read.clone()),
            Some(Screen::Unanswered { asked, .. }) if at - asked < ACTIONS_AGAIN => return None,
            Some(Screen::Unanswered { left, .. }) => (false, *left),
        };
        let (holding, read) = watch::channel(());
        screened.insert(equity.clone(), (on, Screen::Out(read.clone())));
        drop(screened);
        #[cfg(test)]
        let gate = (self.actions_gate.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let (me, hub) = (self.me.clone(), self.hub.clone());
        self.runtime.spawn(async move {
            let until = tokio::time::Instant::now() + left;
            let asked = async {
                #[cfg(test)]
                if let Some(gate) = gate {
                    let _ = gate.acquire().await;
                }
                let now = taji_types::clock::now().as_second();
                reference::actions_since(&hub, &equity, at, now).await
            };
            let mut asked = std::pin::pin!(std::panic::AssertUnwindSafe(asked).catch_unwind());
            let mut holding = Some(holding);
            let mut say = first;
            let answer = match tokio::time::timeout_at(until, &mut asked).await {
                Ok(answer) => answer,
                Err(_) => {
                    if let Some(exits) = me.upgrade() {
                        let why = format!("no answer in {}s", ACTIONS_WAIT.as_secs());
                        exits.unanswered(&equity, on, &why, std::mem::take(&mut say));
                    }
                    holding = None;
                    asked.await
                }
            };
            let Some(exits) = me.upgrade().filter(|exits| !exits.quiet()) else {
                return;
            };
            let stands = match answer.unwrap_or_else(|_| Err("it panicked".into())) {
                Ok(actions) => {
                    exits.unchecked().remove(&equity);
                    let moved = (actions.iter())
                        .filter(|(_, ex)| ex.is_some_and(|ex| ex.to_string() == on.to_string()))
                        .find_map(|(caev, _)| moves_levels(*caev));
                    if let Some(word) = moved {
                        let why = format!("{} {word} ex {on}; move or close it", equity.key());
                        exits.suspend_over(&equity, since, &why);
                    }
                    Screen::Checked
                }
                Err(why) => {
                    exits.unanswered(&equity, on, &why, say);
                    let left = until.saturating_duration_since(tokio::time::Instant::now());
                    Screen::Unanswered { asked: at, left }
                }
            };
            // A day begun since has its own.
            if let Some(today) = (exits.screened().get_mut(&equity)).filter(|(of, _)| *of == on) {
                today.1 = stands;
            }
            drop(holding);
        });
        Some(read)
    }

    /// `equity`'s corporate actions ex `on` were not read, for `why`: its rows
    /// say so, and a frame where `say`.
    fn unanswered(&self, equity: &Subject, on: jiff::civil::Date, why: &str, say: bool) {
        let notice = format!(
            "{}: corporate actions ex {on} not checked: {why}; what Taji holds on it stays live",
            equity.key()
        );
        self.unchecked().insert(equity.clone(), notice.clone());
        if say {
            self.failed(&notice);
        }
    }

    /// The equities [`Self::screen`] reads for `symbols`' held entries and
    /// `spreads`: each position's, its levels' `on` symbols', its
    /// activations' rule symbols' and each spread leg's.
    fn equities(&self, symbols: &[String], spreads: &[(Uuid, String)]) -> BTreeSet<Subject> {
        let held = self.lock();
        let mut items: Vec<Subject> = Vec::new();
        for symbol in symbols {
            if let Some(entry) = held.get(symbol) {
                items.extend(held_items(symbol, entry));
            }
        }
        let held = self.spreads();
        items.extend(
            (spreads.iter())
                .filter_map(|(id, _)| held.get(id))
                .flat_map(|s| s.legs.iter())
                .map(|leg| Subject::Instrument(leg.instrument.clone())),
        );
        items.iter().filter_map(equity_of).collect()
    }

    /// Suspends for `why` every level, activation and spread tranche held on
    /// `equity` before `since` (an option's through its underlying), each
    /// framed `flagged` once and saved.
    fn suspend_over(&self, equity: &Subject, since: i64, why: &str) {
        let on = |item: Option<Subject>| item.and_then(|i| equity_of(&i)).as_ref() == Some(equity);
        let mut flags = Vec::new();
        {
            let mut held = self.lock();
            let mut spreads = self.spreads();
            for (symbol, entry) in held.iter_mut() {
                let own = on(crate::hub::untyped_item(symbol));
                for ((account, _), (owner, levels, _)) in &mut entry.owners {
                    for h in levels.iter_mut().filter(|h| {
                        h.suspended.is_none()
                            && h.at < since
                            && (own || on(h.level.on.as_ref().map(|o| o.symbol.clone())))
                    }) {
                        flags.push(flagged_frame(account, owner, symbol, &h.level, why));
                        h.suspended = Some(why.to_string());
                    }
                }
                for (id, a) in &mut entry.activations {
                    let rule = held_rule(&a.intent.kind).and_then(held_on);
                    if a.suspended.is_none()
                        && a.held_utc < since
                        && (own || on(rule.map(|r| r.symbol)))
                    {
                        flags.push(activation_flag(*id, &a.intent.account, why));
                        a.suspended = Some(why.to_string());
                    }
                }
            }
            for (id, s) in spreads.iter_mut() {
                if !(s.legs.iter()).any(|l| on(Some(Subject::Instrument(l.instrument.clone())))) {
                    continue;
                }
                for row in (s.rows.iter_mut()).filter(|r| r.state == TrancheState::Supervised) {
                    flags.push(format!(
                        "flagged: spread {id} tranche {} on {} {why}; not sent: close it",
                        row.tranche, s.account
                    ));
                    row.state = TrancheState::Suspended;
                    row.note = Some(why.to_string());
                }
            }
            if !flags.is_empty() {
                self.save(&held, &spreads);
            }
        }
        for frame in flags {
            self.failed(&frame);
        }
    }

    /// The owners on `symbol` whose position is no longer the one their
    /// levels were held over, each with that binding: suspected off the
    /// folded book, confirmed on one refolded now, so a fold that lags a fill
    /// never releases a level.
    async fn closed_owners(&self, symbol: &str) -> BTreeSet<(Key, Bound)> {
        let suspects: Vec<(Key, Bound)> = {
            let held = self.lock();
            let Some(entry) = held.get(symbol) else {
                return BTreeSet::new();
            };
            entry
                .owners
                .iter()
                .filter(|(key, (.., bound))| {
                    self.accounts.contains(&key.0)
                        && !self.reading_back(&key.0)
                        && self.read_model.with(&key.0, |view| {
                            self.same_position(&key.0, view, symbol, *bound)
                        }) == Some(false)
                })
                .map(|(key, (.., bound))| (key.clone(), *bound))
                .collect()
        };
        let mut closed = BTreeSet::new();
        for (key, bound) in suspects {
            if let Some(view) = self.read_model.refolded(&key.0).await
                && !self.same_position(&key.0, &view, symbol, bound)
            {
                closed.insert((key, bound));
            }
        }
        closed
    }

    /// Whether `view`'s account still holds the position `bound` names in
    /// `symbol`, the venue's listing beside the book.
    fn same_position(&self, account: &str, view: &AccountView, symbol: &str, bound: Bound) -> bool {
        let net = (view.positions.iter())
            .find(|p| p.instrument.id() == symbol)
            .map_or(Decimal::ZERO, |p| p.qty);
        !net.is_zero() && !self.ended(account, view, symbol, bound)
    }

    /// Whether `account`'s position in `symbol` held at `bound` has ended
    /// ([`Bound`]).
    fn ended(&self, account: &str, view: &AccountView, symbol: &str, bound: Bound) -> bool {
        let listed = self.read_model.venue_held().ended_after(account, symbol);
        let back = self.back();
        let back = (back.get(account)).map_or(&[][..], |steps| steps.as_deref().unwrap_or(&[]));
        ends(&view.steps, symbol).any(|s| s.at > bound.since)
            || ends(back, symbol).any(|s| s.at > bound.since)
            || ends(&view.steps, symbol)
                .filter(|s| s.at == bound.since)
                .count()
                > bound.seen
            || listed.is_some_and(|after| after.as_second() > bound.since)
    }

    /// Sends a tripped level's market exit as its owner's under its latched
    /// id: sized at the trip by [`Self::room`] on a book refolded then, the
    /// latch rewritten at that size before the submit and cleared on the
    /// answer. Nothing is sent when the position is not the one it was held
    /// over, or nothing is left to close. A close that never reached the
    /// venue is held again, live.
    /// A position found ended releases the owner's whole binding with one
    /// frame, `bindings` naming the binding's trips this update.
    async fn send_level(
        &self,
        trip: Tripped,
        symbol: &str,
        bindings: &mut BTreeMap<(Key, Bound), Vec<SupervisedLevel>>,
    ) {
        let Tripped {
            id,
            account,
            owner,
            mut level,
            bound,
            held,
            ref_price: close,
            asof,
            print,
            cleared,
        } = trip;
        let what = level_latch(&account, &owner, symbol, &level).what;
        let sized = {
            let _one = self.sizing.lock().await;
            match self.read_model.refolded(&account).await {
                None => Err(Some(format!("{what} did not fire: {account} has no book"))),
                Some(view) if !self.same_position(&account, &view, symbol, bound) => {
                    let key = (account.clone(), source_key(&owner));
                    // Framed by the binding's first trip this update, else not again.
                    Err(bindings.remove(&(key.clone(), bound)).map(|mut levels| {
                        levels.extend(self.release_bound(symbol, &key, bound));
                        released_frame(&account, &owner, symbol, &levels, FLAT)
                    }))
                }
                Some(view) => {
                    let room = self.room(&account, &view, id, symbol, level.side);
                    level.qty = level.qty.min(room.free());
                    let lost: Vec<(Uuid, Decimal)> = (view.orders.values())
                        .filter(|order| order.lifecycle.state == OrderState::Unknown)
                        .map(|order| {
                            (
                                order.intent.intent_id,
                                working(order, &view, symbol, level.side),
                            )
                        })
                        .filter(|(_, qty)| !qty.is_zero())
                        .collect();
                    let unlost = Room {
                        working: room.working - lost.iter().map(|(_, qty)| *qty).sum::<Decimal>(),
                        orders: Vec::new(),
                        ..room
                    };
                    let doubt = unlost.doubt().or_else(|| {
                        let ids: Vec<String> = lost.iter().map(|(id, _)| id.to_string()).collect();
                        (!unlost.free().is_zero()).then(|| {
                            format!("close {} was lost and may still fill", ids.join(", "))
                        })
                    });
                    if level.qty.is_zero()
                        && let Some(why) = doubt
                    {
                        self.suspend(&account, &owner, symbol, &level, bound, held.clone(), &why);
                        Err(None)
                    } else if level.qty.is_zero() {
                        Err(Some(format!("{what}: nothing sent: {room}")))
                    } else {
                        let latch =
                            trip_latch(id, &account, &owner, symbol, &level, bound, held.clone());
                        self.latch(id, latch);
                        Ok(())
                    }
                }
            }
        };
        if let Err(why) = sized {
            self.unlatch(id);
            if let Some(why) = why {
                self.failed(&why);
            }
            return;
        }
        #[cfg(test)]
        let gate = self
            .exit_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        #[cfg(test)]
        if let Some(gate) = gate {
            let _ = gate.acquire().await;
        }
        let root = self.root.get().and_then(Weak::upgrade);
        // `Err((why, refused))`: `refused` by the venue, else nothing reached it.
        let placed = match (root, exit_order(&account, symbol, &level, close, asof)) {
            (None, _) => Err(("the root is gone".to_string(), false)),
            (_, Err(refused)) => Err((refused.to_string(), false)),
            (Some(root), Ok(order)) => {
                let source = OrderSource::Exit(Box::new(owner.clone()));
                self.minted(&account, MintedFor::Level(symbol), id);
                if let Some((item, judge)) = feed_of(symbol, &level) {
                    log::info!(
                        "exits: {what} tripped on {item} {} {} at {}; submitted {} ms after the update arrived",
                        judge_word(judge),
                        print.price,
                        utc(print.at),
                        print.arrived.elapsed().as_millis()
                    );
                }
                match (root.place_as(source, id, order, Track::Terminal, &cleared)).await {
                    Ok(placed) => match placed.outcome {
                        SubmitOutcome::Accepted { .. } => Ok(()),
                        SubmitOutcome::Rejected(why) => Err((why.to_string(), false)),
                        SubmitOutcome::WireRejected { reason: why, .. } => {
                            Err((why.to_string(), true))
                        }
                    },
                    Err(err) => {
                        let view = self.read_model.refolded(&account).await;
                        match Closing::of(view.as_ref().and_then(|v| v.orders.get(&id))) {
                            Closing::Unsent => Err((err.to_string(), false)),
                            Closing::Filled => Ok(()),
                            Closing::Ended(word) => {
                                Err((format!("its close {id} ended {word}"), true))
                            }
                            Closing::Lost => Err((format!("its close {id} ended lost"), true)),
                            Closing::Out => {
                                self.unconfirmed(id, &account, owner, symbol, level, bound, held);
                                self.unlatch(id);
                                return;
                            }
                        }
                    }
                }
            }
        };
        match placed {
            Ok(()) => {
                self.unlatch(id);
                self.changed();
            }
            // Held again before the latch clears: the latch keeps its feed open.
            Err((why, true)) => {
                self.refused(&account, &owner, symbol, &level, bound, held, &why);
                self.unlatch(id);
            }
            // Nothing reached the venue: held again, so a later print asks
            // again; a reason already said is not said again.
            Err((outcome, false)) => {
                let mut held = held;
                let mut said = false;
                for h in &mut held {
                    if (&h.level.tranche_id, h.level.leg) == (&level.tranche_id, level.leg) {
                        said = turned_away(&mut h.unsent, &outcome, print.at);
                    }
                }
                let restored = self.restore(&account, &owner, symbol, bound, held);
                self.unlatch(id);
                // A level gone with its position is said even if its reason was.
                if !said || !restored {
                    self.failed(&if restored {
                        format!("{what} did not fire: {outcome}; still watching")
                    } else {
                        format!("{what} did not fire: {outcome}")
                    });
                }
                if restored {
                    self.changed();
                }
            }
        }
    }

    /// `level`'s close went out as `id` and the venue's answer was lost: its
    /// tranche stays out and none of `account`'s levels on `symbol` fires
    /// until the venue's orders say ([`settled`]); lost or ended unfilled,
    /// the tranche is held again as a refused close's is ([`Self::refused`]).
    /// Meanwhile `exits.json` holds it, `level` suspended: a relaunch before
    /// they say never leaves the position with no level.
    #[allow(clippy::too_many_arguments)]
    fn unconfirmed(
        &self,
        id: Uuid,
        account: &str,
        owner: OrderSource,
        symbol: &str,
        level: SupervisedLevel,
        bound: Bound,
        held: Vec<HeldLevel>,
    ) {
        let what = level_latch(account, &owner, symbol, &level).what;
        {
            let mut guard = self.lock();
            let out = Unconfirmed::of(id, account, &owner, bound, held.clone(), &level);
            guard
                .entry(symbol.to_string())
                .or_default()
                .out
                .insert(id, out);
            self.save(&guard, &self.spreads());
        }
        self.failed(&format!(
            "{what}: its close {id} is not confirmed; nothing more fires on {symbol} for {account} until the venue's orders say"
        ));
        let (Some(me), Some(root)) = (self.me.upgrade(), self.root.get().and_then(Weak::upgrade))
        else {
            return;
        };
        let (account, symbol) = (account.to_string(), symbol.to_string());
        self.runtime.spawn(async move {
            let closing = settled(&root, &account, id).await;
            // The journal closed first: `exits.json` keeps the tranche.
            if closing == Closing::Out {
                return;
            }
            // Filled, the tranche is closed.
            let word = match closing {
                Closing::Ended(word) => Some(word),
                Closing::Lost => Some("lost"),
                Closing::Unsent | Closing::Filled | Closing::Out => None,
            };
            if let Some(word) = word {
                let why = format!("its close {id} ended {word}");
                me.refused(&account, &owner, &symbol, &level, bound, held, &why);
            }
            {
                let mut held = me.lock();
                if let Some(entry) = held.get_mut(&symbol) {
                    entry.out.remove(&id);
                }
                me.save(&held, &me.spreads());
                end_if_empty(&mut held, &symbol);
            }
            me.changed();
        });
    }

    /// The venue refused `level`'s close and no order exists: its tranche is
    /// held again as it was, watched on, the first time; the second, `level`
    /// is suspended with the venue's reason. Nothing is held again where its
    /// binding was released or replaced meanwhile.
    #[allow(clippy::too_many_arguments)]
    fn refused(
        &self,
        account: &str,
        owner: &OrderSource,
        symbol: &str,
        level: &SupervisedLevel,
        bound: Bound,
        mut again: Vec<HeldLevel>,
        why: &str,
    ) {
        let what = level_latch(account, owner, symbol, level).what;
        let same =
            |h: &HeldLevel| h.level.tranche_id == level.tranche_id && h.level.leg == level.leg;
        let twice = again.iter().any(|h| same(h) && h.refused);
        let reason = format!("the venue refused the close twice: {why}; move or close it");
        for h in &mut again {
            (h.refused, h.unsent) = (true, None);
            if twice && same(h) {
                h.suspended = Some(reason.clone());
            }
        }
        let restored = self.restore(account, owner, symbol, bound, again);
        self.failed(&match (restored, twice) {
            (false, _) => format!("{what} did not fire: {why}"),
            (true, false) => format!("{what} did not fire: {why}; still watching"),
            (true, true) => format!("flagged: {what} {reason}"),
        });
        if restored {
            self.changed();
        }
    }

    /// `level` tripped with nothing to send but for `why`, which may yet
    /// leave some (an open break, a listing below the book, an order
    /// reconcile lost that the venue may still fill): its tranche is held
    /// again, `level` suspended naming it, as a second refusal's is
    /// ([`Self::refused`]).
    #[allow(clippy::too_many_arguments)]
    fn suspend(
        &self,
        account: &str,
        owner: &OrderSource,
        symbol: &str,
        level: &SupervisedLevel,
        bound: Bound,
        again: Vec<HeldLevel>,
        why: &str,
    ) {
        let what = level_latch(account, owner, symbol, level).what;
        let reason = format!("{why}; move or close it");
        let again = suspended_at(again, level, &reason);
        if self.restore(account, owner, symbol, bound, again) {
            self.failed(&format!("flagged: {what} {reason}"));
            self.changed();
        } else {
            self.failed(&format!("{what} did not fire: {reason}"));
        }
    }

    /// `again` held on `symbol` for `owner` once more ([`held_again`]),
    /// unless its binding was released or replaced meanwhile: whether it was.
    fn restore(
        &self,
        account: &str,
        owner: &OrderSource,
        symbol: &str,
        bound: Bound,
        again: Vec<HeldLevel>,
    ) -> bool {
        let mut held = self.lock();
        let ours = self.binds(account, symbol, bound, owner);
        let entry = held.entry(symbol.to_string()).or_default();
        let restored = held_again(&mut entry.owners, account, owner, bound, ours, again);
        if restored {
            self.save(&held, &self.spreads());
        } else {
            end_if_empty(&mut held, symbol);
        }
        restored
    }

    /// Whether `account`'s position in `symbol` is still bound as `bound`, for `owner`.
    fn binds(&self, account: &str, symbol: &str, bound: Bound, owner: &OrderSource) -> bool {
        let item = (account.to_string(), symbol.to_string());
        self.bindings().get(&item) == Some(&(bound, owner.clone()))
    }

    /// The levels `key` still holds on `symbol` under `bound`, released with
    /// the binding.
    fn release_bound(&self, symbol: &str, key: &Key, bound: Bound) -> Vec<SupervisedLevel> {
        let mut held = self.lock();
        let unbound = self.unbind(&key.0, symbol, bound);
        let levels = match held.get_mut(symbol) {
            Some(entry) if entry.owners.get(key).is_some_and(|(.., b)| *b == bound) => {
                entry.owners.remove(key).map(|(_, levels, _)| levels)
            }
            _ => None,
        };
        end_if_empty(&mut held, symbol);
        if unbound || levels.is_some() {
            self.save(&held, &self.spreads());
        }
        levels.into_iter().flatten().map(|h| h.level).collect()
    }

    /// Places a passed activation as composed, its rule cleared, under its
    /// own id, unless a cancel released it first; a refusal is framed and
    /// nothing is held again.
    async fn fire(&self, activation: Activation, cleared: Clearance) {
        #[cfg(test)]
        let gate = self
            .fire_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        #[cfg(test)]
        if let Some(gate) = gate {
            let _ = gate.acquire().await;
        }
        let Activation { intent, track, .. } = activation;
        let (id, account) = (intent.intent_id, intent.account.clone());
        if self.quiet() {
            self.failed(&format!(
                "held activation {id} on {account} was not sent: its root is being replaced"
            ));
            return;
        }
        let placed = match self.root.get().and_then(Weak::upgrade) {
            None => Err(TradingError::Config("the root is gone".into())),
            Some(root) => {
                let order = HumanOrder {
                    account: intent.account.clone(),
                    kind: unconditioned(intent.kind.clone()),
                    ref_price: intent.ref_price,
                    ref_price_asof: intent.ref_price_asof,
                    hedge_ref: intent.hedge_ref.clone(),
                };
                root.place_as(intent.source.clone(), id, order, track, &cleared)
                    .await
            }
        };
        let released = self
            .firing()
            .remove(&id)
            .is_some_and(|(_, state)| state == Firing::Released);
        let outcome = match placed {
            _ if released => {
                self.end_activation(
                    intent,
                    ActivationState::Cancelled,
                    "released before it was sent".into(),
                );
                self.save(&self.lock(), &self.spreads());
                self.changed();
                return;
            }
            Ok(placed) if matches!(placed.outcome, SubmitOutcome::Accepted { .. }) => {
                self.changed();
                return;
            }
            // The venue may hold it: reconcile reads it, never re-sent.
            Err(TradingError::AmbiguousSubmit { detail, .. }) => {
                self.failed(&format!(
                    "held activation {id} on {account} was sent, unconfirmed: {detail}"
                ));
                return;
            }
            Ok(placed) => format!("{:?}", placed.outcome),
            Err(err) => err.to_string(),
        };
        self.failed(&format!(
            "held activation {id} on {account} did not fire: {outcome}"
        ));
        self.end_activation(intent, ActivationState::Rejected, outcome);
        self.save(&self.lock(), &self.spreads());
    }

    /// What a close on `side` may still send of `symbol` on `account`: the
    /// book's own position on the other side, no more than the venue's last
    /// listing holds there where that listing was read after the book's last
    /// fill on `symbol`, less what every order of the book and every order
    /// the venue works outside Taji still trades on `side`, less every exit
    /// decided here whose order `view` does not hold yet but `except`, the
    /// one being sized. Nothing while a break is open on `symbol`. The one
    /// sizing every `Exit` close takes, under [`Self::sizing`].
    pub(crate) fn room(
        &self,
        account: &str,
        view: &AccountView,
        except: Uuid,
        symbol: &str,
        side: Side,
    ) -> Room {
        let on_side = |net: Decimal| match side {
            Side::Sell => net,
            Side::Buy => -net,
        };
        let net = view
            .positions
            .iter()
            .find(|p| p.instrument.id() == symbol)
            .map_or(Decimal::ZERO, |p| p.qty);
        let filled = (view.steps.iter())
            .filter(|s| s.instrument.id() == symbol)
            .map(|s| s.at)
            .max();
        let venue = self.read_model.venue_held();
        // Its time read before its positions: a pass seated between the two
        // only makes the listing look older than it is.
        let after_fill = (venue.as_of(account))
            .is_some_and(|at| filled.is_none_or(|filled| at.as_second() > filled));
        let listed = (venue.seated(account))
            .filter(|_| after_fill)
            .map(|listed| {
                (listed.iter())
                    .find(|p| listed_id(&p.instrument_id) == symbol)
                    .map_or(Decimal::ZERO, |p| p.side_quantity)
            });
        let broken = (view.breaks.iter())
            .find(|b| listed_id(&b.instrument) == symbol)
            .map(|b| b.break_id);
        let held = match (broken, listed) {
            (Some(_), _) => Decimal::ZERO,
            (None, Some(listed)) => on_side(net).min(on_side(listed)),
            (None, None) => on_side(net),
        };
        let ours = (view.orders.values())
            .filter(|order| !order.lifecycle.is_terminal())
            .map(|order| {
                let id = order.intent.intent_id.to_string();
                (id, working(order, view, symbol, side))
            });
        let theirs = (self.read_model.venue_held().orders(account).into_iter()).map(|order| {
            (
                order.order_id.clone(),
                outside_working(&order, symbol, side),
            )
        });
        let by_order: Vec<(String, Decimal)> = ours
            .chain(theirs)
            .filter(|(_, qty)| !qty.is_zero())
            .collect();
        let flight = self
            .fired()
            .iter()
            .filter(|(id, l)| **id != except && l.account == account)
            .filter(|(id, _)| !view.orders.contains_key(id))
            .flat_map(|(_, l)| &l.legs)
            .filter(|(on, s, _)| on == symbol && *s == side)
            .map(|(_, _, qty)| *qty)
            .sum();
        Room {
            held: held.max(Decimal::ZERO),
            book: on_side(net).max(Decimal::ZERO),
            working: by_order.iter().map(|(_, qty)| *qty).sum(),
            flight,
            broken,
            orders: by_order,
        }
    }

    /// `latch` written to `exits.json` under `id`, before its submit.
    fn latch(&self, id: Uuid, latch: Latch) {
        let held = self.lock();
        let spreads = self.spreads();
        self.fired().insert(id, latch);
        self.save(&held, &spreads);
    }

    /// `id`'s latch cleared: its submit answered.
    fn unlatch(&self, id: Uuid) {
        let held = self.lock();
        let spreads = self.spreads();
        if self.fired().remove(&id).is_some() {
            self.save(&held, &spreads);
        }
    }

    fn fired(&self) -> std::sync::MutexGuard<'_, BTreeMap<Uuid, Latch>> {
        self.fired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// [`Self::read_back`] in the background; nothing on `account` is judged
    /// until it lands or is framed. An account a [`Watch`] brought is judged
    /// on meanwhile, and read only where the last root's read failed.
    pub(crate) fn read_back_soon(&self, account: String, reads: Arc<dyn VenueReads>) {
        let watched = match self.back().get(&account) {
            Some(Some(_)) => return,
            Some(None) => true,
            None => false,
        };
        if !watched {
            self.reading().insert(account.clone());
        }
        let me = self.me.clone();
        self.runtime.spawn(async move {
            if let Some(exits) = me.upgrade() {
                exits.read_back(&account, reads.as_ref()).await;
                if !watched {
                    exits.landed(&account);
                }
            }
        });
    }

    /// One read at relaunch of `account`'s fills from its earliest binding, a
    /// level's, a supervised spread's or a binding's, to the venue's listing: their flat or
    /// reversing steps end a binding ([`Self::ended`]), never seated in the
    /// book. Where the venue serves none, each binding's levels are framed
    /// once and judged as before.
    pub(crate) async fn read_back(&self, account: &str, reads: &dyn VenueReads) {
        let mut bound: Vec<(String, i64)> = (self.lock().iter())
            .flat_map(|(symbol, entry)| {
                (entry.owners.iter())
                    .filter(|((held_by, _), _)| held_by == account)
                    .flat_map(move |(_, (owner, levels, bound))| {
                        levels.iter().map(move |h| {
                            (
                                level_latch(account, owner, symbol, &h.level).what,
                                bound.since,
                            )
                        })
                    })
            })
            .collect();
        let spreads: Vec<Uuid> = (self.spreads().iter())
            .filter(|(_, spread)| spread.account == account)
            .map(|(id, _)| *id)
            .collect();
        bound.extend(spreads.into_iter().filter_map(|id| {
            let since = self.spread_bound(account, id)?.since;
            Some((format!("spread {id} on {account}"), since))
        }));
        // A binding with every pair at the venue: an edit holding a leg keeps it.
        let levelled: BTreeSet<String> = (self.lock().iter())
            .filter(|(_, entry)| entry.owners.keys().any(|(held_by, _)| held_by == account))
            .map(|(symbol, _)| symbol.clone())
            .collect();
        bound.extend(
            (self.bindings().iter())
                .filter(|((held_by, symbol), _)| held_by == account && !levelled.contains(symbol))
                .map(|((_, symbol), (b, _))| (format!("binding {symbol} on {account}"), b.since)),
        );
        let Some(since) = bound.iter().map(|(_, since)| *since).min() else {
            return;
        };
        let mut asked = None;
        for _ in 0..LISTING_WAITS {
            asked = self.read_model.venue_held().as_of(account);
            if asked.is_some() {
                break;
            }
            tokio::time::sleep(LISTING_WAIT).await;
        }
        let steps = match (asked, self.read_model.venue_listing(account)) {
            (Some(asked), Some(listed)) => match reads.fills(account, since).await {
                Ok(Some(fills)) => {
                    let asked = asked.as_second();
                    let fills: Vec<_> = fills.into_iter().filter(|f| f.at <= asked).collect();
                    let anchor = crate::read_model::FillsAnchor {
                        since: crate::read_model::Since::At(since),
                        asked_utc: asked,
                        nets: (listed.into_iter())
                            .map(|p| (p.instrument, (p.qty, p.basis)))
                            .collect(),
                    };
                    self.read_model
                        .steps_over(account, &fills, &anchor)
                        .await
                        .ok()
                }
                Ok(None) | Err(_) => None,
            },
            _ => None,
        };
        if self.quiet() {
            return;
        }
        match steps {
            Some(steps) => {
                self.back().insert(account.to_string(), Some(steps));
            }
            None => {
                let now = taji_types::clock::now();
                for (what, _) in bound {
                    self.failed(&format!(
                        "{what}: outside trades before {now} not readable; bound as held"
                    ));
                }
            }
        }
    }

    fn reading(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.reading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `account`'s read back at relaunch is still out.
    fn reading_back(&self, account: &str) -> bool {
        self.reading().contains(account)
    }

    /// The read back on `account` landed: watching its levels and spreads
    /// restarts now, so a print from before that which reached one suspends
    /// it ([`seen_print`]), as a first net past a spread's exit does. Under
    /// `held`'s lock before `reading`'s, as [`Self::on_print`] takes them, so
    /// no print is judged between the two.
    fn landed(&self, account: &str) {
        let mut held = self.lock();
        for spread in self.spreads().values_mut() {
            spread.first |= spread.account == account;
        }
        self.reading().remove(account);
        let now = taji_types::clock::now().as_second();
        for entry in held.values_mut() {
            entry.restart(account, now);
        }
    }

    /// What goes out on every account, and the closes it is held against.
    pub(crate) fn clearances(&self) -> &Clearances {
        &self.clearances
    }

    /// Whether a close of `account`'s on `symbol`, whose `entry` this is, is
    /// out: a position's, or an exit's whose outcome is unknown. Until it ends
    /// none of the account's levels there fires, while every hold still
    /// replaces them.
    fn closing(&self, entry: &Held, account: &str, symbol: &str) -> bool {
        self.clearances.closing(account, symbol) || entry.out.values().any(|o| o.account == account)
    }

    /// The orders in `symbol` held for a rule on `account`, as its close
    /// withdraws them: each suspended, so a relaunch before the close ends
    /// sends none. Answers each with why it was suspended before.
    pub(crate) fn withdraw_activations(
        &self,
        account: &str,
        symbol: &str,
    ) -> Vec<(Uuid, Option<String>)> {
        let mut held = self.lock();
        let withdrawn: Vec<_> = (held.get_mut(symbol).into_iter())
            .flat_map(|entry| &mut entry.activations)
            // A spread is no order in one symbol: a close leaves it, as at the venue.
            .filter(|(_, a)| {
                a.intent.account == account && matches!(a.intent.kind, OrderKind::Order { .. })
            })
            .map(|(id, a)| {
                let why = format!("a close of {symbol} withdrew it; cancel it and place it again");
                (*id, a.suspended.replace(why))
            })
            .collect();
        if !withdrawn.is_empty() {
            self.save(&held, &self.spreads());
            drop(held);
            self.changed();
        }
        withdrawn
    }

    /// The close of `symbol` did not flatten: what it withdrew is watched as
    /// before, but for one trading `over`'s side for more than its quantity,
    /// what a close filled in part left: that one would open a position, so it
    /// stays suspended, framed `flagged`.
    pub(crate) fn put_back_activations(
        &self,
        symbol: &str,
        withdrawn: Vec<(Uuid, Option<String>)>,
        over: Option<(Side, Decimal)>,
    ) {
        if withdrawn.is_empty() {
            return;
        }
        let mut flags = Vec::new();
        {
            let mut held = self.lock();
            let Some(entry) = held.get_mut(symbol) else {
                return;
            };
            for (id, before) in withdrawn {
                let Some(a) = entry.activations.get_mut(&id) else {
                    continue;
                };
                let past = over.filter(|(side, left)| {
                    order_legs(&a.intent.kind).iter().any(|(_, s)| s == side)
                        && a.intent.kind.qty() > *left
                });
                a.suspended = match past {
                    None => before,
                    Some((_, left)) => {
                        let why = format!(
                            "a close of {symbol} filled in part and left {left}, less than it trades; cancel it and place it again"
                        );
                        flags.push(activation_flag(id, &a.intent.account, &why));
                        Some(why)
                    }
                };
            }
            self.save(&held, &self.spreads());
        }
        for frame in flags {
            self.failed(&frame);
        }
        self.changed();
    }

    /// The close of `symbol` that withdrew `ids` sent its order: each ends
    /// unsent. Answers those still held until now.
    pub(crate) fn end_activations(
        &self,
        symbol: &str,
        withdrawn: Vec<(Uuid, Option<String>)>,
    ) -> Vec<Uuid> {
        let mut held = self.lock();
        let ended: Vec<Uuid> = (withdrawn.into_iter())
            .filter_map(|(id, _)| {
                let a = held.get_mut(symbol)?.activations.remove(&id)?;
                self.end_activation(
                    a.intent,
                    ActivationState::Cancelled,
                    format!("a close of {symbol} withdrew it"),
                );
                Some(id)
            })
            .collect();
        if !ended.is_empty() {
            end_if_empty(&mut held, symbol);
            self.save(&held, &self.spreads());
            drop(held);
            self.changed();
        }
        ended
    }

    /// Each level of `account`'s on `symbol`, its owner and why it is
    /// suspended, if it is.
    pub(crate) fn levels_on(
        &self,
        account: &str,
        symbol: &str,
    ) -> Vec<(OrderSource, SupervisedLevel, Option<String>)> {
        let held = self.lock();
        let Some(entry) = held.get(symbol) else {
            return Vec::new();
        };
        (entry.owners.iter())
            .filter(|((by, _), _)| by == account)
            .flat_map(|(_, (owner, levels, _))| {
                levels
                    .iter()
                    .map(|h| (owner.clone(), h.level.clone(), h.suspended.clone()))
            })
            .collect()
    }

    /// The venue refused `account`'s close of `symbol`: a refusal of a level's
    /// own close there next suspends it.
    pub(crate) fn close_refused(&self, account: &str, symbol: &str) {
        let mut held = self.lock();
        let Some(entry) = held.get_mut(symbol) else {
            return;
        };
        for ((by, _), (_, levels, _)) in &mut entry.owners {
            if by == account {
                for held in levels {
                    held.refused = true;
                }
            }
        }
    }

    /// Whether an exit of `account`'s on `symbol` is decided and its submit
    /// not answered yet, or found so at boot and not yet noticed `unresolved`.
    pub fn in_flight(&self, account: &str, symbol: &str) -> bool {
        self.fired()
            .values()
            .any(|latch| latch.account == account && latch.legs.iter().any(|(on, ..)| on == symbol))
    }

    /// Every level watched afresh from now, as a relaunch holds it again.
    #[cfg(test)]
    pub(crate) fn watch_afresh(&self) {
        let now = taji_types::clock::now().as_second();
        for entry in self.lock().values_mut() {
            for (_, levels, _) in entry.owners.values_mut() {
                for held in levels {
                    (held.from, held.first) = (now, true);
                }
            }
        }
    }

    /// The user's or agent's edit moved `account`'s `tranche` `leg` on
    /// `symbol` to `level`: held there suspended, the suspension lifts and
    /// it is watched from now. `false`, nothing changed, otherwise.
    pub fn lift(
        &self,
        account: &str,
        symbol: &str,
        tranche: &str,
        leg: Leg,
        level: Decimal,
    ) -> bool {
        {
            let mut held = self.lock();
            let now = taji_types::clock::now().as_second();
            let Some(lifted) = (held.get_mut(symbol).into_iter())
                .flat_map(|entry| entry.owners.iter_mut())
                .filter(|((by, _), _)| by == account)
                .flat_map(|(_, (_, levels, _))| levels.iter_mut())
                .find(|h| {
                    h.level.tranche_id == tranche
                        && h.level.leg == leg
                        && h.level.level == level
                        && h.suspended.is_some()
                })
            else {
                return false;
            };
            (lifted.suspended, lifted.refused) = (None, false);
            (lifted.at, lifted.from, lifted.first) = (now, now, false);
            lifted.behind = Behind::Unread;
            self.save(&held, &self.spreads());
        }
        self.changed();
        true
    }

    /// Why `account`'s `tranche` `leg` held on `symbol` is suspended, if it is.
    pub fn suspension(
        &self,
        account: &str,
        symbol: &str,
        tranche: &str,
        leg: Leg,
    ) -> Option<String> {
        let held = self.lock();
        (held.get(symbol)?.owners.iter())
            .filter(|((by, _), _)| by == account)
            .flat_map(|(_, (_, levels, _))| levels)
            .find(|h| h.level.tranche_id == tranche && h.level.leg == leg)?
            .suspended
            .clone()
    }

    fn streams(&self) -> std::sync::MutexGuard<'_, BTreeMap<StreamKey, Stream>> {
        self.streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Locked alone, never across an await.
    fn screened(
        &self,
    ) -> std::sync::MutexGuard<'_, BTreeMap<Subject, (jiff::civil::Date, Screen)>> {
        self.screened
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Locked after `held`, never across an await.
    fn unchecked(&self) -> std::sync::MutexGuard<'_, BTreeMap<Subject, String>> {
        self.unchecked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every registry stream a level in `held` reads (one held, out, or
    /// decided and not yet answered, held again if refused), each
    /// activation's, each leg's of a spread in `spreads` with a tranche
    /// still Taji's, and each crossing chase's spread.
    fn read_keys(
        &self,
        held: &BTreeMap<String, Held>,
        spreads: &HashMap<Uuid, Spread>,
    ) -> BTreeSet<StreamKey> {
        let mut keys: BTreeSet<StreamKey> = spreads.values().flat_map(Spread::keys).collect();
        keys.extend(self.crossing().values().map(|legs| spread_key(legs)));
        for (symbol, entry) in held {
            let levels = (entry.owners.values().flat_map(|(_, levels, _)| levels))
                .chain(entry.out.values().flat_map(|o| &o.levels));
            keys.extend(levels.filter_map(|h| key_of(symbol, &h.level)));
            keys.extend(entry.activations.values().filter_map(activation_key));
        }
        for latch in self.fired().values() {
            if let (Some((symbol, ..)), Some(tranche)) = (latch.legs.first(), &latch.tranche) {
                keys.extend((tranche.levels.iter()).filter_map(|h| key_of(symbol, &h.level)));
            }
        }
        keys
    }

    /// Aborts and drops every registry stream nothing in `held` or `spreads`
    /// reads.
    fn prune_streams(&self, held: &BTreeMap<String, Held>, spreads: &HashMap<Uuid, Spread>) {
        let read = self.read_keys(held, spreads);
        self.streams().retain(|key, stream| {
            let kept = read.contains(key);
            if !kept {
                stream.task.abort();
            }
            kept
        });
    }

    /// `key`'s registry stream, opened if none. A refusal is `Err` with
    /// nothing registered, unless `retry` (a boot's): then it is framed and
    /// registered lapsed, its task reopening.
    fn stream_on(&self, key: &StreamKey, retry: bool) -> Result<(), TradingError> {
        if self.streams().contains_key(key) {
            return Ok(());
        }
        let (feed, state) = match self.open_stream(key) {
            Ok(feed) => (Some(feed), StreamState::Opening),
            Err(err) if retry => {
                self.failed(&format!("feed for {} did not open: {err}; retrying", key.0));
                (None, StreamState::Lapsed(err.to_string()))
            }
            Err(err) => return Err(err),
        };
        let stream = Stream {
            provider: feed.as_ref().map(Feed::provider),
            task: self.spawn_stream(key.clone(), feed),
            state,
            last: Vec::new(),
            lapsed_at: None,
            printed: false,
            quoted: None,
            said_unpriced: false,
        };
        self.streams().insert(key.clone(), stream);
        Ok(())
    }

    /// `key`'s live-only hub stream an exit acts on, never pinned: the hub
    /// refuses a plugin's process and a plan that streams it only delayed,
    /// lapses it on a delayed tick and reroutes only to a live provider
    /// that is no plugin's process.
    fn open_stream(&self, key: &StreamKey) -> Result<Feed, TradingError> {
        let ask = StreamAsk {
            product: key.1,
            symbols: vec![key.0.clone()],
            timeframe: None,
            since_utc: None,
            // An exit acts on every print its position's item makes.
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        };
        let policy = Policy {
            live_only: true,
            acts: true,
            ..Policy::default()
        };
        self.hub
            .stream(&ask, &policy)
            .map_err(|e| TradingError::NoSource(format!("{}: {}", key.0, crate::hub::reason(&e))))
    }

    /// One task per registry stream: each print or quote judged as it
    /// arrives; a lapse, a refusal or a closed upstream framed once and
    /// reopened, never pinned: at once if it delivered since its open, else,
    /// as on each refused reopen, after [`FIRST_WAIT`] doubling to
    /// [`MAX_WAIT`]. Ends once nothing reads it.
    fn spawn_stream(&self, key: StreamKey, feed: Option<Feed>) -> AbortHandle {
        let me = self.me.clone();
        let what = format!("the exits' {} stream", key.0);
        let _entered = self.runtime.enter();
        crate::root::supervised(
            what,
            self.halt.clone(),
            async move {
                let mut feed = feed;
                let mut wait = Duration::ZERO;
                let mut delivered = false;
                loop {
                    let got = match feed.as_mut() {
                        Some(open) => Some(open.recv().await),
                        None => {
                            tokio::time::sleep(wait).await;
                            None
                        }
                    };
                    let Some(exits) = me.upgrade() else {
                        return;
                    };
                    if exits.unread(&key) {
                        return;
                    }
                    #[cfg(test)]
                    assert!(
                        !exits.panics.load(std::sync::atomic::Ordering::SeqCst),
                        "a test's panic"
                    );
                    let lapsed = match got {
                        Some(Some(update @ (Update::Quote(_) | Update::Trade(_)))) => {
                            delivered = true;
                            // Its sends answer on their own: the next update is judged meanwhile.
                            drop(exits.on_tick(&key, update).await);
                            None
                        }
                        Some(Some(Update::Lapsed { reason, .. })) => Some(reason),
                        // A lapse whose feed stays open: its next row resumes it.
                        Some(Some(Update::Shut { reason, .. })) => {
                            exits.lapsed(&key, &reason, "resumes with its next row");
                            None
                        }
                        Some(Some(Update::Refused(missing))) => {
                            Some(crate::hub::reason(&missing.error).to_string())
                        }
                        Some(Some(Update::Lost { n, .. })) => {
                            exits.fell_behind(&key, n);
                            None
                        }
                        Some(None) => Some("closed".to_string()),
                        Some(Some(_)) => None,
                        None => {
                            match exits.open_stream(&key) {
                                Ok(open) => {
                                    (feed, delivered) = (Some(open), false);
                                    if let Some(stream) = exits.streams().get_mut(&key) {
                                        stream.state = StreamState::Opening;
                                    }
                                    exits.changed();
                                }
                                Err(err) => {
                                    log::warn!("exits: {} stream refused: {err}", key.0);
                                    wait = (wait * 2).clamp(FIRST_WAIT, MAX_WAIT);
                                }
                            }
                            None
                        }
                    };
                    if let Some(why) = lapsed {
                        feed = None;
                        wait = if delivered {
                            Duration::ZERO
                        } else {
                            (wait * 2).clamp(FIRST_WAIT, MAX_WAIT)
                        };
                        exits.lapsed(&key, &why, "reopening");
                    }
                }
            },
            || {},
        )
    }

    /// `key`'s stream lapsed for `why`: nothing it held is a price, and the
    /// first lapse's second is kept for the reopen's gap read; framed with
    /// what follows, `then`.
    fn lapsed(&self, key: &StreamKey, why: &str, then: &str) {
        if let Some(stream) = self.streams().get_mut(key) {
            stream.state = StreamState::Lapsed(why.to_string());
            stream
                .lapsed_at
                .get_or_insert_with(|| (self.hub.wall(), why.to_string()));
            stream.last.clear();
            (stream.printed, stream.quoted) = (false, None);
        }
        let lapsed: Vec<Uuid> = (self.spreads().iter())
            .filter(|(_, s)| s.keys().any(|k| k == *key))
            .map(|(id, _)| *id)
            .collect();
        for id in lapsed {
            self.edit_spread(id, |row| row.note = Some(format!("no net quote: {why}")));
        }
        self.failed(&format!(
            "feed for {} {} lapsed: {why}; {then}",
            key.0,
            key.1.wire()
        ));
    }

    /// `key`'s stream's task fell `lost` prints behind what the hub keeps: a
    /// gap from its last row's stamp, read on its next row as a reopen's is
    /// ([`Self::note_gap`]), the stream still live.
    fn fell_behind(&self, key: &StreamKey, lost: u64) {
        log::warn!(
            "exits: {} {} lost {lost} prints behind",
            key.0,
            key.1.wire()
        );
        let now = self.hub.wall();
        if let Some(stream) = self.streams().get_mut(key) {
            let from = (stream.last.iter())
                .filter_map(|(update, _)| stamp(update))
                .max();
            (stream.lapsed_at)
                .get_or_insert_with(|| (from.unwrap_or(now), format!("{lost} prints lost behind")));
        }
    }

    /// Whether nothing reads `key`'s stream any more; then it leaves the
    /// registry, under `held`'s lock so no hold reuses it meanwhile.
    fn unread(&self, key: &StreamKey) -> bool {
        let held = self.lock();
        let read = self.read_keys(&held, &self.spreads()).contains(key);
        if !read {
            self.streams().remove(key);
        }
        !read
    }

    /// The gap `key`'s stream lapsed over, from `from` to now, read once as
    /// `provider`'s 1m bars: each level and activation reading it, not
    /// suspended, that a bar ending after it was held reached is noted once,
    /// never fired; a failed read is framed once, never retried.
    async fn note_gap(&self, key: &StreamKey, provider: ProviderId, from: i64) {
        let now = self.hub.wall();
        // Raw is the tape the levels are judged on; a provider stating no raw
        // is read on its own basis, never one it does not serve.
        let basis = if crate::hub::bars_cap(provider)
            .is_some_and(|cap| cap.adjustments.contains(&Adjustment::Raw))
        {
            Adjustment::Raw
        } else {
            crate::hub::products::basis(Some(provider))
        };
        let g = taji_brokerage::Get {
            timeframe: Some(Timeframe::OneMinute),
            adjustment: Some(basis),
            from: Some(from.div_euclid(60) * 60),
            ..taji_brokerage::Get::new(
                DataProduct::Bars,
                vec![key.0.clone()],
                taji_brokerage::read::open_end(now),
            )
        };
        let policy = Policy {
            provider: Some(provider),
            buy: true,
            lane: taji_brokerage::Lane::Live,
            ..Policy::default()
        };
        let read = async {
            let paid = self.gap_price(&g, &policy, provider).await?;
            crate::hub::sole_part(self.hub.fetch(&g, &policy, &paid).await)
        };
        let why = match std::panic::AssertUnwindSafe(read).catch_unwind().await {
            Ok(Ok(found)) => {
                let bars = (found.rows.batch())
                    .map(taji_brokerage::read::ohlcv)
                    .unwrap_or_default();
                let mut notes = Vec::new();
                for (symbol, entry) in self.lock().iter() {
                    for ((account, _), (owner, levels, _)) in &entry.owners {
                        let reading = (levels.iter())
                            .filter(|h| h.suspended.is_none())
                            .filter(|h| key_of(symbol, &h.level).as_ref() == Some(key));
                        for h in reading {
                            let level = std::slice::from_ref(&h.level);
                            let Some(bar) = bars.iter().find(|bar| {
                                bar.time + 60 > from
                                    && bar.time + 60 > h.at
                                    && !trips(level, bar.low, bar.high).is_empty()
                            }) else {
                                continue;
                            };
                            let what = level_latch(account, owner, symbol, &h.level).what;
                            notes.push(format!(
                                "{what}'s prints crossed {} during a feed gap at {}; not fired, still watching",
                                h.level.level,
                                utc(bar.time)
                            ));
                        }
                    }
                    let reading = (entry.activations.values())
                        .filter(|a| a.suspended.is_none())
                        .filter(|a| activation_key(a).as_ref() == Some(key));
                    for a in reading {
                        let Some(rule) = held_rule(&a.intent.kind) else {
                            continue;
                        };
                        let Some(bar) = bars.iter().find(|bar| {
                            bar.time + 60 > from
                                && bar.time + 60 > a.held_utc
                                && (passes(rule, bar.low) || passes(rule, bar.high))
                        }) else {
                            continue;
                        };
                        notes.push(format!(
                            "held activation {} on {}: {} crossed {} {} during a feed gap at {}; not sent, still watching",
                            a.intent.intent_id,
                            a.intent.account,
                            rule.symbol,
                            op_word(rule.predicate),
                            rule.price,
                            utc(bar.time)
                        ));
                    }
                }
                for note in notes {
                    self.failed(&note);
                }
                return;
            }
            Ok(Err(err)) => err,
            Err(_) => taji_brokerage::ReadError::Unknowable {
                reason: "it panicked".into(),
            },
        };
        self.failed(&format!(
            "the gap on {} was not read, a stop may have traded through unseen: {}",
            key.0,
            crate::hub::reason(&why)
        ));
    }

    /// `on`'s live price now, for an arm or a move of its level: the
    /// registry's last update when its stream is live and the update under
    /// [`FRESH_S`] old, else a probe stream's first update `on.judge` reads,
    /// awaited up to [`PROBE_WAIT`]. Outside every lock.
    ///
    /// # Errors
    /// [`TradingError::NoSource`]: the hub's refusal, a lapse, or no live
    /// price in time, named as quotes carrying no last where a tick's
    /// quotes came with no print.
    pub async fn current(&self, on: &On) -> Result<(Decimal, i64), TradingError> {
        let now = taji_types::clock::now().as_second();
        let key = stream_key(&on.symbol, on.judge);
        let fresh = self.streams().get(&key).and_then(|stream| {
            (stream.state == StreamState::Live)
                .then(|| stream.priced(on.judge))
                .flatten()
                .filter(|(_, _, arrived)| now - arrived < FRESH_S)
        });
        if let Some((price, at, _)) = fresh {
            return Ok((price, at));
        }
        let mut probe = self.open_stream(&key)?;
        let no_source = |why: &str| TradingError::NoSource(format!("{}: {why}", on.symbol));
        let mut quoted = None;
        let read = tokio::time::timeout(PROBE_WAIT, async {
            loop {
                match probe.recv().await {
                    Some(update @ (Update::Quote(_) | Update::Trade(_))) => {
                        if let Some(price) = supervisor::price_of(on.judge, &update) {
                            return Ok(price);
                        }
                        if let Update::Quote(q) = &update {
                            quoted = Some(q.provider);
                        }
                    }
                    Some(Update::Lapsed { reason, .. } | Update::Shut { reason, .. }) => {
                        return Err(no_source(&reason));
                    }
                    Some(Update::Refused(missing)) => {
                        return Err(no_source(crate::hub::reason(&missing.error)));
                    }
                    None => return Err(no_source("its stream closed")),
                    Some(_) => {}
                }
            }
        })
        .await;
        read.unwrap_or_else(|_| {
            Err(match quoted.filter(|_| on.judge == Judge::Tick) {
                Some(provider) => {
                    TradingError::NoSource(unpriced_words(&on.symbol, Some(provider)))
                }
                None => no_source(&format!("no live {} price yet", judge_word(on.judge))),
            })
        })
    }

    fn bindings(&self) -> std::sync::MutexGuard<'_, BTreeMap<Item, (Bound, OrderSource)>> {
        self.bindings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn back(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Option<Vec<Step>>>> {
        self.back
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the gap read `g` buys for, so its pull carries the spend, held to
    /// the device ceiling. A metered quote that fails refuses the read: an
    /// unpriced buy would understate spend.
    async fn gap_price(
        &self,
        g: &taji_brokerage::Get,
        policy: &Policy,
        provider: ProviderId,
    ) -> Result<crate::hub::store::Paid, taji_brokerage::ReadError> {
        let mut paid = crate::hub::store::Paid::default();
        if crate::hub::products::metered(provider) {
            let quote = Policy {
                dry_run: true,
                ..*policy
            };
            let quoted = crate::hub::sole_part(self.hub.fetch(g, &quote, &paid).await)?;
            paid.cost_usd = quoted.cost_usd.unwrap_or_default();
            paid.reserved = self.hub.hold_buy(paid.cost_usd, provider)?;
        }
        Ok(paid)
    }

    /// Holds the idle-sleep assertion while [`holding`] names anything, and
    /// drops it when it names nothing. Called with every save, so the set it
    /// reads is the one just written.
    fn keep_awake(&self, held: &BTreeMap<String, Held>, spreads: &HashMap<Uuid, Spread>) {
        let watched = !holding(held, spreads, &str::to_string).is_empty();
        self.awake.lock().expect("never poisoned").set(watched);
    }

    /// What Taji watches itself and stops watching while it is closed,
    /// [`holding`]'s lines, `alias` naming each account.
    pub fn holding(&self, alias: &dyn Fn(&str) -> String) -> Vec<String> {
        let held = self.lock();
        holding(&held, &self.spreads(), alias)
    }

    #[cfg(all(test, unix))]
    fn keep_awake_with(&self, program: &Path) {
        (self.awake.lock().expect("never poisoned")).set_program(program);
    }

    /// `<state dir>/exits.json`, written whole and durably
    /// (`taji_persist::write_atomic`): the levels by symbol, each tranche whose close is decided and not known done among
    /// them as an ended close would hold it again, under `bindings` each
    /// position bound, under `spreads` each spread with a tranche still
    /// Taji's, and under `ended` each activation ended unsent. Called
    /// under both locks, `held`'s first, so two writers never interleave.
    /// `false` where it was not written, said once and tried again
    /// ([`Self::save_again`]).
    fn save(&self, held: &BTreeMap<String, Held>, spreads: &HashMap<Uuid, Spread>) -> bool {
        if self.quiet() {
            return false;
        }
        self.prune_streams(held, spreads);
        self.keep_awake(held, spreads);
        let deciding: Vec<(String, Unconfirmed)> = (self.fired().values())
            .filter_map(|latch| Some((latch.legs.first()?.0.clone(), latch.tranche.clone()?)))
            .collect();
        let mut file: Map<String, Value> = Map::new();
        // A decided tranche's symbol may hold nothing else meanwhile.
        let none = Held::default();
        let symbols: BTreeSet<&String> = held
            .keys()
            .chain(deciding.iter().map(|(on, _)| on))
            .collect();
        for symbol in symbols {
            let entry = held.get(symbol).unwrap_or(&none);
            let mut owners = entry.owners.clone();
            let deciding = (deciding.iter())
                .filter(|(on, _)| on == symbol)
                .map(|(_, tranche)| tranche);
            for out in entry.out.values().chain(deciding) {
                let ours = self.binds(&out.account, symbol, out.bound, &out.owner);
                let again = out.levels.clone();
                held_again(
                    &mut owners,
                    &out.account,
                    &out.owner,
                    out.bound,
                    ours,
                    again,
                );
            }
            if owners.is_empty() {
                continue;
            }
            let owners: Map<String, Value> = owners
                .iter()
                .map(|((account, owner), (_, levels, bound))| {
                    let levels: Vec<Value> = levels.iter().map(saved_level).collect();
                    (
                        format!("{account}|{owner}"),
                        json!({"since": bound.since, "seen": bound.seen, "levels": levels}),
                    )
                })
                .collect();
            file.insert(symbol.clone(), Value::Object(owners));
        }
        let activations: Map<String, Value> = held
            .values()
            .flat_map(|entry| entry.activations.iter())
            .filter_map(|(id, a)| Some((id.to_string(), serde_json::to_value(a).ok()?)))
            .collect();
        if !activations.is_empty() {
            file.insert("activations".into(), Value::Object(activations));
        }
        let ended = self
            .ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !ended.is_empty() {
            file.insert("ended".into(), json!(*ended));
        }
        drop(ended);
        let bindings: Map<String, Value> = (self.bindings().iter())
            .map(|((account, symbol), (bound, owner))| {
                let saved =
                    json!({"since": bound.since, "seen": bound.seen, "owner": source_key(owner)});
                (format!("{account}|{symbol}"), saved)
            })
            .collect();
        if !bindings.is_empty() {
            file.insert("bindings".into(), Value::Object(bindings));
        }
        let mut saved = self.kept.clone();
        for (id, spread) in spreads {
            if spread.worked() {
                // The quantity its last close was for: a relaunch counts that one's fills again.
                let counted = |r: &SpreadTranche| {
                    (spread.closes.get(&r.tranche)).map_or(Decimal::ZERO, |c| c.counted)
                };
                let tranches: Vec<Value> = spread
                    .rows
                    .iter()
                    .map(
                        |r| json!({"state": r.state, "qty": r.qty + counted(r), "sent": r.sent, "note": r.note}),
                    )
                    .collect();
                saved.insert(
                    format!("{}|{id}", spread.account),
                    json!({"owner": source_key(&spread.owner), "tranches": tranches}),
                );
            }
        }
        if !saved.is_empty() {
            file.insert("spreads".into(), Value::Object(saved));
        }
        let fired = self.fired();
        if !fired.is_empty() {
            file.insert("fired".into(), json!(*fired));
        }
        drop(fired);
        let written = serde_json::to_vec(&Value::Object(file))
            .map_err(std::io::Error::from)
            .and_then(|bytes| taji_persist::write_atomic(&self.path, &bytes));
        let Err(e) = written else {
            return true;
        };
        if !(self.unsaved).swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.failed(&format!(
                "exits.json did not save ({e}): Taji still watches what it holds, but a relaunch \
                 may not; tried again every {} s",
                SAVE_AGAIN.as_secs()
            ));
            self.save_again();
        }
        false
    }

    /// Saves every [`SAVE_AGAIN`] until one is written.
    fn save_again(&self) {
        let me = self.me.clone();
        self.runtime.spawn(async move {
            loop {
                tokio::time::sleep(SAVE_AGAIN).await;
                let Some(exits) = me.upgrade().filter(|exits| !exits.quiet()) else {
                    return;
                };
                let (held, spreads) = (exits.lock(), exits.spreads());
                if exits.save(&held, &spreads) {
                    // Under the locks a save takes: none fails unheard in between.
                    (exits.unsaved).store(false, std::sync::atomic::Ordering::SeqCst);
                    log::info!("exits.json saved again");
                    return;
                }
            }
        });
    }

    fn changed(&self) {
        let _ = self.events.send(ModelEvent::Changed { path: NODE.into() });
    }

    fn failed(&self, err: &str) {
        log::warn!("exits: {err}");
        let _ = self.events.send(ModelEvent::Failed {
            path: NODE.into(),
            err: err.to_string(),
        });
    }

    /// Judges a placed spread's exits on its `spread:` quotes from its
    /// entry's first fill, that stream opened first; nothing for a spread
    /// without exits, any other kind, or an id already held. `true` when this
    /// call registered `id`.
    ///
    /// # Errors
    /// [`TradingError::NoSource`] where the hub streams the spread no live
    /// quotes, naming the leg it refused: nothing registered.
    pub(crate) fn supervise(
        &self,
        account: &str,
        id: Uuid,
        owner: OrderSource,
        kind: &OrderKind,
    ) -> Result<bool, TradingError> {
        let rows = unsupervised(kind).map(|rows| {
            rows.into_iter()
                .map(|t| SpreadTranche {
                    state: TrancheState::Supervised,
                    note: None,
                    ..t
                })
                .collect()
        });
        let Some(spread) = rows.and_then(|rows| Spread::of(account, owner, kind, rows, false))
        else {
            return Ok(false);
        };
        let held = self.lock();
        let mut spreads = self.spreads();
        if spreads.contains_key(&id) {
            return Ok(false);
        }
        if let Err(err) = self.stream_on(&spread_key(&spread.legs), false) {
            self.prune_streams(&held, &spreads);
            return Err(err);
        }
        spreads.insert(id, spread);
        self.save(&held, &spreads);
        Ok(true)
    }

    /// Forgets `id` as if never supervised: its submit was answered that no
    /// order exists. An ambiguous answer keeps it: reconcile may adopt it,
    /// and an entry it finds lost ends it unfilled ([`Self::spread_update`]).
    pub(crate) fn unsupervise(&self, id: Uuid) {
        let held = self.lock();
        let mut spreads = self.spreads();
        spreads.remove(&id);
        self.save(&held, &spreads);
    }

    /// `id`'s exit tranches as this kernel judges them; `None` for a spread
    /// it never supervised.
    #[must_use]
    pub fn spread_tranches(&self, id: Uuid) -> Option<Vec<SpreadTranche>> {
        self.spreads().get(&id).map(|s| s.rows.clone())
    }

    /// Ends `id`'s supervision, if it runs, with `note` on every tranche
    /// still supervised or suspended; a close of it still out is left as it
    /// rests.
    pub(crate) fn end_spread(&self, id: Uuid, note: &str) {
        let held = self.lock();
        let mut spreads = self.spreads();
        let Some(spread) = spreads.get_mut(&id) else {
            return;
        };
        for row in spread.rows.iter_mut().filter(|r| r.state.held()) {
            row.state = TrancheState::Ended;
            row.note = Some(note.to_string());
        }
        spread.closes.clear();
        self.save(&held, &spreads);
    }

    /// Somebody other than Taji asks order `close` cancelled: a spread's
    /// tranche whose close it is sends no other for it.
    pub(crate) fn cancelled_by_others(&self, close: Uuid) {
        for spread in self.spreads().values_mut() {
            let ours = |r: &&SpreadTranche| r.sent == Some(close);
            if let Some(out) = (spread.rows.iter().find(ours))
                .and_then(|row| spread.closes.get_mut(&row.tranche)?.out.as_mut())
            {
                *out = Cancel::Theirs;
            }
        }
    }

    /// The position spread `id`'s supervision is bound to: every leg closed
    /// since the entry's first fill, a spread opened after on the same legs
    /// is not this one. That fill's own second is never judged: the legs'
    /// own fills are in it.
    fn spread_bound(&self, account: &str, id: Uuid) -> Option<Bound> {
        let since = (self.read_model.order_fills(account, id).iter())
            .map(|f| f.at)
            .min()?;
        Some(Bound {
            since,
            seen: usize::MAX,
        })
    }

    /// Whether spread `id` is not to be judged: nothing filled (its entry
    /// ended so ends it), or its legs flat or closed since, which releases
    /// it, framed.
    fn spread_over(&self, id: Uuid, s: &Spread) -> bool {
        let Some(view) = self.read_model.order(&s.account, id) else {
            return true;
        };
        let filled: Decimal = view.lifecycle.legs.values().map(|l| l.filled_qty).sum();
        if filled.is_zero() {
            if let Some((state, _)) = view.terminal {
                self.end_spread(id, &format!("entry {state:?} unfilled").to_lowercase());
            }
            return true;
        }
        let book = self.read_model.book(&s.account);
        let flat = s.legs.iter().all(|leg| {
            let id = leg.instrument.id();
            book.iter()
                .filter(|row| row.symbol() == id && !row.venue_held)
                .all(|row| row.net.is_zero())
        });
        let reopened = self.spread_bound(&s.account, id).is_some_and(|bound| {
            self.read_model
                .with(&s.account, |view| {
                    (s.legs.iter())
                        .all(|leg| self.ended(&s.account, view, &leg.instrument.id(), bound))
                })
                .unwrap_or(false)
        });
        if flat || reopened {
            self.end_spread(id, RELEASED);
            self.failed(&format!(
                "{RELEASED}: spread {id} on {}: its legs are flat or were closed since",
                s.account
            ));
            return true;
        }
        false
    }

    /// One row of spread `id`'s quotes, judged where [`Self::spread_over`]
    /// leaves it: each tranche still supervised is judged on the row's net
    /// ([`Self::spread_net`]) by the backtest's own rule, a net past an exit
    /// closing it at the natural, or suspending it when no net was judged
    /// since watching began again ([`Spread::first`]); a net past the stop of
    /// one whose close is out, at a price short of the natural, cancels that
    /// close ([`Self::cancel_close`]). Nothing is judged
    /// while its account's read back is out, nor without a net: the rows say
    /// why. The closes are sent one after another in a task of their own, as
    /// [`Self::send_trips`] sends a level's, which it answers.
    fn spread_update(
        &self,
        id: Uuid,
        arrived: std::time::Instant,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let s = self.spreads().get(&id).cloned()?;
        let held = s.rows.iter().any(|r| r.state.held());
        if self.quiet() || self.reading_back(&s.account) || (held && self.spread_over(id, &s)) {
            return None;
        }
        let dated = |net: NetQuote| Ok((net, net.ts.ok_or("its row has no time")?));
        let (quote, at) = match self.spread_net(&s.legs).and_then(dated) {
            Ok(net) => net,
            Err(why) => {
                self.edit_spread(id, |row| row.note = Some(format!("no net quote: {why}")));
                return None;
            }
        };
        let bar = fill::net_bar(&quote, at.as_second().div_euclid(60) * 60);
        let ticks =
            taji_brokerage::facts::Facts::table(&s.legs[0].instrument).net_ticks_of(&s.legs);
        // A leg's position being closed, its tranches wait for the close to end.
        let on = s.legs.iter().map(|leg| leg.instrument.id()).collect();
        let cleared = self.clearances.in_stead(&s.account, on).ok()?;
        // The natural now, as [`Self::close_spread`] reads it.
        let natural = -quote.bid;
        let (mut tripped, mut outrun, mut flags) = (Vec::new(), Vec::new(), Vec::new());
        {
            let held = self.lock();
            let mut spreads = self.spreads();
            let spread = spreads.get_mut(&id)?;
            let first = std::mem::replace(&mut spread.first, false);
            let Spread {
                account,
                rows,
                net,
                exits,
                closing,
                closes,
                ..
            } = spread;
            for row in rows.iter_mut() {
                let mut closes = closes.get_mut(&row.tranche);
                let out = closes.as_mut().and_then(|c| c.out.as_mut());
                if closing.contains(&row.tranche)
                    || (row.state != TrancheState::Supervised && out.is_none())
                {
                    continue;
                }
                row.net = Some(quote);
                let t = &exits[row.tranche];
                // A net through both fires the stop.
                let legs =
                    std::iter::once((Leg::Stop, fill::Exec::Stop(t.stop.price), t.stop.price))
                        .chain(t.take.map(|px| (Leg::Take, fill::Exec::Limit(px), px)));
                let reached = legs.into_iter().find_map(|(leg, exec, px)| {
                    let mut r = fill::spread_exit(net, exec, t.qty, bar.open_at, ticks.as_ref());
                    let verdict = fill::judge(Model::SpreadStop, &mut r, &bar);
                    matches!(verdict, Verdict::Fill { .. }).then_some((leg, px))
                });
                if let Some(cancel) = out {
                    let again = match *cancel {
                        Cancel::Unasked => false,
                        Cancel::Untaken(asked) if at.as_second() >= asked + ASK_AGAIN => true,
                        _ => continue,
                    };
                    if let (Some((Leg::Stop, _)), Some(close)) = (reached, row.sent)
                        && self.rests_short_of(account, close, natural)
                    {
                        *cancel = Cancel::Asked;
                        outrun.push((row.tranche, close, again));
                    }
                    continue;
                }
                row.note = None;
                let Some((leg, px)) = reached else {
                    continue;
                };
                let unsent = closes.and_then(|c| c.unsent.as_ref());
                if !first && unsent.is_some_and(|(_, second)| at.as_second() <= *second) {
                    continue;
                }
                if first {
                    let at = utc(at.as_second());
                    let reason =
                        format!("crossed its {} {px} at {at} while {CLOSED}", leg_word(leg));
                    flags.push(format!(
                        "flagged: spread {id} tranche {} on {account} {reason}; not sent: close it",
                        row.tranche
                    ));
                    row.state = TrancheState::Suspended;
                    row.note = Some(reason);
                } else {
                    // Out of judging before any await: a second leg's update
                    // never trips it again.
                    closing.insert(row.tranche);
                    tripped.push(row.tranche);
                }
            }
            if !flags.is_empty() {
                self.save(&held, &spreads);
            }
        }
        for frame in flags {
            self.failed(&frame);
        }
        if tripped.is_empty() && outrun.is_empty() {
            return None;
        }
        let me = self.me.upgrade()?;
        Some(self.runtime.spawn(async move {
            let cancels = (outrun.into_iter()).map(|(tranche, close, again)| {
                me.cancel_close((id, &s), tranche, close, at, again)
            });
            let sends = async {
                for tranche in tripped {
                    me.close_tranche((id, &s), tranche, (&quote, at, arrived), &cleared)
                        .await;
                }
            };
            // A close never waits on another tranche's cancel.
            futures_util::future::join(sends, futures_util::future::join_all(cancels)).await;
        }))
    }

    /// Whether order `close` works at the venue at a net short of `natural`,
    /// what fills it now.
    fn rests_short_of(&self, account: &str, close: Uuid, natural: Decimal) -> bool {
        self.read_model.order(account, close).is_some_and(|order| {
            let OrderKind::Spread { net, .. } = &order.intent.kind else {
                return false;
            };
            Closing::of(Some(&order)) == Closing::Out
                && order.lifecycle.order_id().is_some()
                && order.limit_now.unwrap_or_else(|| net.signed()) < natural
        })
    }

    /// Cancels `tranche`'s `close`, which the net has outrun: its watch says
    /// how it ended ([`Self::close_over`]). One the venue did not take is said
    /// unless `again`, and asked again.
    async fn cancel_close(
        &self,
        (id, s): (Uuid, &Spread),
        tranche: usize,
        close: Uuid,
        at: jiff::Timestamp,
        again: bool,
    ) {
        let root = self.root.get().and_then(Weak::upgrade);
        // No handle: the next root watches it.
        let Some(handle) = root.as_ref().and_then(|root| root.handle(&s.account)) else {
            return;
        };
        let what = format!(
            "spread {id} tranche {tranche} on {}: its close {close}",
            s.account
        );
        let why = match handle.cancel_and_resolve(close, OUTRUN).await {
            Ok(CancelOutcome::Unresolved { reason }) => {
                self.failed(&format!(
                    "{what} is not confirmed cancelled: {reason}; nothing more is sent until the venue's orders say"
                ));
                return;
            }
            Ok(CancelOutcome::Refused { reason }) => reason,
            Ok(_) => return,
            Err(err) => err.to_string(),
        };
        if let Some(out) = (self.spreads().get_mut(&id))
            .and_then(|s| s.closes.get_mut(&tranche)?.out.as_mut())
            .filter(|out| **out == Cancel::Asked)
        {
            *out = Cancel::Untaken(at.as_second());
        }
        if !again {
            self.failed(&format!("{what} was not cancelled: {why}; asked again"));
        }
    }

    /// Watches `tranche`'s close until it is over ([`Self::close_over`]), read
    /// again on each append; holds neither this nor the root meanwhile.
    fn watch_close(&self, id: Uuid, tranche: usize) {
        let Some(mut appends) = (self.root.get().and_then(Weak::upgrade)).map(|r| r.subscribe())
        else {
            return;
        };
        let me = self.me.clone();
        self.runtime.spawn(async move {
            loop {
                let Some(me) = me.upgrade().filter(|me| !me.quiet()) else {
                    return;
                };
                if me.close_over(id, tranche).await {
                    return;
                }
                drop(me);
                if let Err(broadcast::error::RecvError::Closed) = appends.recv().await {
                    return;
                }
            }
        });
    }

    /// Whether `tranche`'s close needs no more watching: over in the venue's
    /// own words, its tranche marked by them, or no longer Taji's.
    async fn close_over(&self, id: Uuid, tranche: usize) -> bool {
        let out = self.spreads().get(&id).and_then(|s| {
            let sent = s.rows.get(tranche)?.sent?;
            s.out(tranche).then(|| (s.account.clone(), sent))
        });
        let Some((account, close)) = out else {
            return true;
        };
        let view = self.read_model.refolded(&account).await;
        let Some(order) = view.as_ref().and_then(|v| v.orders.get(&close)) else {
            return false;
        };
        let its = |ended: &str| format!("its close {close} {ended}");
        let left = match Closing::of(Some(order)) {
            Closing::Unsent | Closing::Out => return false,
            Closing::Filled => Left::Filled,
            Closing::Lost => Left::Suspended(its("was lost and may still fill")),
            Closing::Ended(word) => {
                let filled = combos_filled(order);
                let whole = self.spreads().get(&id).map(|s| s.rows[tranche].qty);
                match (order.lifecycle.terminal_claim, order.terminal) {
                    // Over short of filled, yet no combo of it whole.
                    _ if whole.is_some_and(|whole| filled >= whole) => {
                        Left::Suspended(its("ended with its legs filled unevenly"))
                    }
                    (Some(TerminalState::Expired), _) => Left::Again("expired", filled),
                    (Some(TerminalState::Canceled), _) => {
                        if self.outran(id, tranche, close).await {
                            Left::Again("was cancelled, its price outrun", filled)
                        } else {
                            Left::Suspended(its("was cancelled, not by Taji"))
                        }
                    }
                    (
                        Some(TerminalState::Rejected),
                        None | Some((_, TerminalSource::ReconcilerLostIntent)),
                    ) if filled.is_zero() => Left::Unsent(its("never reached the venue")),
                    (Some(TerminalState::Rejected), _) if filled.is_zero() => {
                        Left::Refused((order.why.clone()).unwrap_or_else(|| its("was rejected")))
                    }
                    _ => Left::Suspended(its(&format!("ended {word}"))),
                }
            }
        };
        self.mark(
            (id, tranche),
            taji_types::clock::now().as_second(),
            None,
            left,
        );
        true
    }

    /// Whether the cancel that ended `tranche`'s `close` was Taji's: asked
    /// this run, or, unasked in it, on file as an earlier one's.
    async fn outran(&self, id: Uuid, tranche: usize, close: Uuid) -> bool {
        let out = (self.spreads().get(&id))
            .and_then(|s| Some((s.account.clone(), s.closes.get(&tranche)?.out?)));
        let (account, root) = match (out, self.root.get().and_then(Weak::upgrade)) {
            (Some((_, Cancel::Asked)), _) => return true,
            (Some((account, Cancel::Unasked)), Some(root)) => (account, root),
            _ => return false,
        };
        let events = root.journal().events_since(&account, None).await;
        events.unwrap_or_default().iter().any(|e| {
            matches!(&e.kind, EventKind::CancelRequested { intent_id, reason, .. }
                if *intent_id == close && reason == OUTRUN)
        })
    }

    /// Spread `id`'s `tranche` closed ([`Self::close_spread`]) and marked
    /// with what became of it ([`Self::mark`]).
    async fn close_tranche(
        &self,
        (id, s): (Uuid, &Spread),
        tranche: usize,
        (quote, at, arrived): (&NetQuote, jiff::Timestamp, std::time::Instant),
        cleared: &Clearance,
    ) {
        let close = taji_types::ids::mint("latch");
        let left =
            (self.close_spread((id, s), close, tranche, (quote, at, arrived), cleared)).await;
        #[cfg(test)]
        let gate = self
            .close_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        #[cfg(test)]
        if let Some(gate) = gate {
            let _ = gate.acquire().await;
        }
        self.mark((id, tranche), at.as_second(), Some(close), left);
    }

    /// `tranche` marked with what its close leaves of it, in one save, and
    /// framed; `answered` names a close just answered, tripped by a row at
    /// `at`, whose latch that save clears: a crash between the two would hold
    /// the tranche again and send it twice.
    fn mark(&self, (id, tranche): (Uuid, usize), at: i64, answered: Option<Uuid>, left: Left) {
        let (mut said, mut watched) = (None, false);
        {
            let held = self.lock();
            let mut spreads = self.spreads();
            if let Some(close) = answered {
                self.fired().remove(&close);
            }
            // Its supervision ended meanwhile, a watched close is nobody's here.
            if let Some(spread) = spreads.get_mut(&id)
                && (answered.is_some() || spread.out(tranche))
                && let Some(row) = spread.rows.get_mut(tranche)
            {
                let what = format!("spread {id} tranche {tranche} on {}", spread.account);
                let closes = spread.closes.entry(tranche).or_default();
                closes.out = None;
                if answered.is_some() {
                    spread.closing.remove(&tranche);
                } else if !matches!(left, Left::Filled) {
                    row.state = TrancheState::Supervised;
                }
                // Ended or suspended while its close was answered, it stays so.
                let ours = row.state == TrancheState::Supervised;
                let on = if ours { "; still watching" } else { "" };
                said = match left {
                    Left::Filled => {
                        if ours {
                            row.state = TrancheState::Sent;
                        }
                        None
                    }
                    Left::Out(why) => {
                        (row.state, row.sent, row.note) = (TrancheState::Sent, answered, None);
                        watched = ours;
                        closes.out = ours.then_some(Cancel::Unasked);
                        closes.counted = Decimal::ZERO;
                        (why.zip(answered)).map(|(why, close)| {
                            format!("{what}: its close {close} is not confirmed: {why}; nothing more is sent until the venue's orders say")
                        })
                    }
                    Left::Again(ended, filled) => {
                        let asked = row.qty;
                        row.qty -= filled;
                        closes.counted = filled;
                        Some(format!(
                            "{what}: its close {ended}, {filled} of {asked} filled{on}"
                        ))
                    }
                    Left::Unsent(why) => (!turned_away(&mut closes.unsent, &why, at))
                        .then(|| format!("{what} did not close: {why}{on}")),
                    Left::Refused(why) if !std::mem::replace(&mut closes.refused, true) => {
                        Some(format!("{what} did not close: {why}{on}"))
                    }
                    Left::Refused(why) | Left::Failed(why) => {
                        if ours {
                            (row.state, row.note) = (TrancheState::Failed, Some(why.clone()));
                        }
                        Some(format!("{what} did not close: {why}"))
                    }
                    Left::Suspended(why) => {
                        (row.state, row.note) = (TrancheState::Suspended, Some(why.clone()));
                        Some(format!("flagged: {what} {why}; not sent: close it"))
                    }
                };
            }
            self.save(&held, &spreads);
        }
        if let Some(said) = said {
            self.failed(&said);
        }
        self.changed();
        if watched {
            self.watch_close(id, tranche);
        }
    }

    /// The combos `tranche` of spread `id` has left to close by `view`.
    fn unfilled(&self, (id, tranche): (Uuid, usize), w: &Spread, view: &AccountView) -> Decimal {
        let mut spreads = self.spreads();
        let Some(spread) = spreads.get_mut(&id) else {
            return w.rows[tranche].qty;
        };
        let row = &mut spread.rows[tranche];
        if let Some(close) = row.sent.and_then(|close| view.orders.get(&close)) {
            (spread.closes.entry(tranche).or_default()).count(row, close);
        }
        row.qty
    }

    /// `legs`' net off its `spread:` stream's last row, or why there is none.
    fn spread_net(&self, legs: &[intent::Leg]) -> Result<NetQuote, String> {
        let streams = self.streams();
        let stream = (streams.get(&spread_key(legs))).ok_or("its quotes are not streamed")?;
        match &stream.state {
            StreamState::Opening => return Err("no row yet".into()),
            StreamState::Lapsed(why) => return Err(why.clone()),
            StreamState::Live => {}
        }
        (stream.last.iter())
            .find_map(|(update, _)| match update {
                Update::Quote(row) => crate::hub::net_quote(row),
                _ => None,
            })
            .ok_or_else(|| "its row is not two-sided".into())
    }

    /// The reversed spread, every leg closing, at the natural that crosses
    /// now, placed as the owner's exit under `id`, its latch left for the
    /// caller to clear. Sized at the trip as [`Self::room`] sizes each leg:
    /// what the tranche has left ([`Self::unfilled`]) where every leg holds
    /// it, the combos every leg holds where they hold equally, else nothing
    /// sent, naming the legs short of it: `Failed`
    /// where other orders or fills left them uneven, `Unsent` where none is
    /// left or the venue is in doubt, which may pass.
    async fn close_spread(
        &self,
        (spread, w): (Uuid, &Spread),
        id: Uuid,
        tranche: usize,
        (quote, at, arrived): (&NetQuote, jiff::Timestamp, std::time::Instant),
        cleared: &Clearance,
    ) -> Left {
        let Some(root) = self.root.get().and_then(Weak::upgrade) else {
            return Left::Unsent("the root is gone".into());
        };
        let legs: Vec<intent::Leg> = w
            .legs
            .iter()
            .map(|leg| intent::Leg {
                side: match leg.side {
                    Side::Buy => Side::Sell,
                    Side::Sell => Side::Buy,
                },
                effect: Some(PositionIntentEffect::Close),
                ..leg.clone()
            })
            .collect();
        let qty = {
            let _one = self.sizing.lock().await;
            let Some(view) = self.read_model.refolded(&w.account).await else {
                return Left::Unsent(format!("{} has no book", w.account));
            };
            let qty = self.unfilled((spread, tranche), w, &view);
            if qty <= Decimal::ZERO {
                return Left::Filled;
            }
            let rooms: Vec<(String, Room)> = legs
                .iter()
                .map(|leg| {
                    let symbol = leg.instrument.id();
                    let room = self.room(&w.account, &view, id, &symbol, leg.side);
                    (symbol, room)
                })
                .collect();
            let combos: Vec<Decimal> = (rooms.iter().zip(&legs))
                .map(|((_, room), leg)| (room.free() / Decimal::from(leg.ratio)).floor())
                .collect();
            let even = combos.windows(2).all(|pair| pair[0] == pair[1]);
            let sized = if combos.iter().all(|c| *c >= qty) {
                qty
            } else if even && !combos[0].is_zero() {
                combos[0]
            } else {
                let short: Vec<String> = (rooms.iter().zip(&combos))
                    .filter(|(_, c)| **c < qty)
                    .map(|((symbol, room), _)| format!("{symbol}: {room}"))
                    .collect();
                let short = short.join("; ");
                let doubt = |room: &Room| room.broken.is_some() || room.held < room.book;
                return if even || rooms.iter().any(|(_, room)| doubt(room)) {
                    Left::Unsent(format!("nothing sent: {short}"))
                } else {
                    Left::Failed(format!("legs no longer form the combo: {short}"))
                };
            };
            self.latch(
                id,
                Latch {
                    account: w.account.to_string(),
                    what: format!("spread {spread} tranche {tranche} on {}", w.account),
                    legs: (legs.iter())
                        .map(|leg| {
                            (
                                leg.instrument.id(),
                                leg.side,
                                sized * Decimal::from(leg.ratio),
                            )
                        })
                        .collect(),
                    spread: Some((spread, tranche)),
                    tranche: None,
                },
            );
            sized
        };
        // The reversed legs' ask is the entry legs' bid, negated.
        let natural = -quote.bid;
        let kind = OrderKind::Spread {
            legs,
            qty,
            net: if natural > Decimal::ZERO {
                NetPrice::Debit(natural)
            } else if natural < Decimal::ZERO {
                NetPrice::Credit(-natural)
            } else {
                NetPrice::Even
            },
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: Vec::new(),
        };
        // A close's ref_price is its own net per share.
        let order = HumanOrder {
            hedge_ref: None,
            account: w.account.to_string(),
            ref_price: natural.abs(),
            ref_price_asof: at,
            kind,
        };
        let source = OrderSource::Exit(Box::new(w.owner.clone()));
        self.minted(&w.account, MintedFor::Spread(spread), id);
        log::info!(
            "exits: spread {spread} tranche {tranche} on {} tripped on its net mid {} at {}; submitted {} ms after the update arrived",
            w.account,
            quote.mid,
            at,
            arrived.elapsed().as_millis()
        );
        match root.place_as(source, id, order, Track::Ack, cleared).await {
            Ok(placed) => match placed.outcome {
                SubmitOutcome::Accepted { .. } => Left::Out(None),
                SubmitOutcome::Rejected(why) => Left::Unsent(why.to_string()),
                SubmitOutcome::WireRejected { reason, .. } => Left::Refused(reason.to_string()),
            },
            // The journal takes the intent before the wire: without it, nothing left.
            Err(err) => match root.journal().intent_stream(id).await {
                Ok(None) => Left::Unsent(err.to_string()),
                _ => Left::Out(Some(err.to_string())),
            },
        }
    }

    /// `legs`' net off their `spread:` stream, the one a spread's tranches
    /// are judged on, held for chase `id` until [`Self::uncross`]; the first
    /// call opens it, so answers why there is no net yet.
    pub(crate) fn net_now(&self, id: Uuid, legs: &[intent::Leg]) -> Result<NetQuote, String> {
        self.crossing().insert(id, legs.to_vec());
        self.stream_on(&spread_key(legs), false)
            .map_err(|e| e.to_string())?;
        self.spread_net(legs)
    }

    /// Chase `id` crosses no more: its spread's stream is dropped unless
    /// something else reads it.
    pub(crate) fn uncross(&self, id: Uuid) {
        if self.crossing().remove(&id).is_some() {
            let held = self.lock();
            self.prune_streams(&held, &self.spreads());
        }
    }

    fn crossing(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Vec<intent::Leg>>> {
        self.crossing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `edit` on each of `id`'s tranches still supervised.
    fn edit_spread(&self, id: Uuid, mut edit: impl FnMut(&mut SpreadTranche)) {
        if let Some(spread) = self.spreads().get_mut(&id) {
            spread
                .rows
                .iter_mut()
                .filter(|r| r.state == TrancheState::Supervised)
                .for_each(&mut edit);
        }
    }

    fn spreads(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Spread>> {
        self.spreads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Held>> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for Exits {
    fn drop(&mut self) {
        self.leave();
        self.wake.notify_one();
        for stream in self.streams().values() {
            stream.task.abort();
        }
    }
}

/// A spread's exit tranches as a kernel that is not supervising them shows
/// them: `ended`, a relaunch's note; `None` for a kind without them.
#[must_use]
pub fn unsupervised(kind: &OrderKind) -> Option<Vec<SpreadTranche>> {
    let OrderKind::Spread { exits, .. } = kind else {
        return None;
    };
    if exits.is_empty() {
        return None;
    }
    Some(
        exits
            .iter()
            .enumerate()
            .map(|(tranche, t): (usize, &Tranche)| SpreadTranche {
                tranche,
                qty: t.qty,
                take: t.take,
                stop: t.stop.price,
                state: TrancheState::Ended,
                net: None,
                sent: None,
                note: Some("not supervised: relaunch".into()),
            })
            .collect(),
    )
}

/// `rows` with each tranche's saved `state`, `qty`, `sent` and `note`; `None`
/// when the saved tranches are not `rows`' own.
fn restored(rows: Vec<SpreadTranche>, saved: &Value) -> Option<Vec<SpreadTranche>> {
    let saved = saved.as_array().filter(|saved| saved.len() == rows.len())?;
    rows.into_iter()
        .zip(saved)
        .map(|(row, s)| {
            Some(SpreadTranche {
                state: serde_json::from_value(s["state"].clone()).ok()?,
                // An older file states none: the tranche's whole.
                qty: serde_json::from_value(s["qty"].clone()).unwrap_or(row.qty),
                sent: serde_json::from_value(s["sent"].clone()).ok()?,
                note: serde_json::from_value(s["note"].clone()).ok()?,
                ..row
            })
        })
        .collect()
}

/// Where an order sent to close a position stands in the fold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Closing {
    /// The fold holds no order of it: nothing reached the venue.
    Unsent,
    /// The venue may still fill it.
    Out,
    Filled,
    /// Done unfilled, partly or wholly: the word for it.
    Ended(&'static str),
    /// Reconcile's word for one the venue never listed, so it may have
    /// rested and filled where the venue echoes no ref.
    Lost,
}

impl Closing {
    pub(crate) fn of(order: Option<&OrderView>) -> Self {
        let Some(order) = order else {
            return Self::Unsent;
        };
        match order.lifecycle.state {
            OrderState::PendingIntent | OrderState::Acked | OrderState::PartiallyFilled => {
                Self::Out
            }
            OrderState::Filled => Self::Filled,
            OrderState::Rejected
                if matches!(
                    order.terminal,
                    Some((_, stadium::event::TerminalSource::ReconcilerLostIntent))
                ) =>
            {
                Self::Ended("not placed")
            }
            OrderState::Rejected => Self::Ended("rejected"),
            OrderState::Canceled => Self::Ended("canceled"),
            OrderState::Expired => Self::Ended("expired"),
            OrderState::TerminalPartial => Self::Ended("partly filled"),
            OrderState::Unknown => Self::Lost,
        }
    }
}

/// The combos of spread `order` its fills began, the leg filled furthest's:
/// what is left never closes another tranche's.
fn combos_filled(order: &OrderView) -> Decimal {
    (order.lifecycle.legs.values())
        .filter(|leg| leg.target_ratio > 0)
        .map(|leg| (leg.filled_qty / Decimal::from(leg.target_ratio)).ceil())
        .max()
        .unwrap_or_default()
}

/// `account`'s order `id` as [`Closing::of`] says once it is not `Out`, the
/// fold read again on each append; `Out` if the journal closes first.
pub(crate) async fn settled(root: &TradingRoot, account: &str, id: Uuid) -> Closing {
    let mut appends = root.subscribe();
    loop {
        let view = root.read_model().refolded(account).await;
        let now = Closing::of(view.as_ref().and_then(|v| v.orders.get(&id)));
        if now != Closing::Out {
            return now;
        }
        if let Err(broadcast::error::RecvError::Closed) = appends.recv().await {
            return Closing::Out;
        }
    }
}

/// `again` held once more among `owners` for `owner` on `account`, each
/// level not held there already, where `owner` holds there under `bound`, or
/// holds nothing there and `ours`, its binding still `bound`: whether it was.
fn held_again(
    owners: &mut BTreeMap<Key, (OrderSource, Vec<HeldLevel>, Bound)>,
    account: &str,
    owner: &OrderSource,
    bound: Bound,
    ours: bool,
    again: Vec<HeldLevel>,
) -> bool {
    let levels = match owners.entry((account.to_string(), source_key(owner))) {
        Entry::Occupied(theirs) if theirs.get().2 == bound => &mut theirs.into_mut().1,
        Entry::Vacant(none) if ours => &mut none.insert((owner.clone(), Vec::new(), bound)).1,
        _ => return false,
    };
    for h in again {
        let there = |l: &HeldLevel| {
            (&l.level.tranche_id, l.level.leg) == (&h.level.tranche_id, h.level.leg)
        };
        if !levels.iter().any(there) {
            levels.push(h);
        }
    }
    true
}

/// `levels` with `level`'s leg suspended for `reason`.
fn suspended_at(
    mut levels: Vec<HeldLevel>,
    level: &SupervisedLevel,
    reason: &str,
) -> Vec<HeldLevel> {
    for h in &mut levels {
        if (&h.level.tranche_id, h.level.leg) == (&level.tranche_id, level.leg) {
            h.suspended = Some(reason.to_string());
        }
    }
    levels
}

/// `unsent` after a close tripped at `at` never reached the venue for `why`:
/// no reach stamped by that second asks again, nor before [`ASK_AGAIN`] once
/// the reason repeats, which it answers. A reason is the same whatever its
/// numbers: a wait counts down.
fn turned_away(unsent: &mut Option<(String, i64)>, why: &str, at: i64) -> bool {
    let words = |why: &str| why.replace(|c: char| c.is_ascii_digit(), "");
    let said = (unsent.as_ref()).is_some_and(|(said, _)| words(said) == words(why));
    let second = if said { at + ASK_AGAIN - 1 } else { at };
    *unsent = Some((why.to_string(), second));
    said
}

/// Drop `symbol`'s entry when nothing is held there.
fn end_if_empty(held: &mut BTreeMap<String, Held>, symbol: &str) {
    if held.get(symbol).is_some_and(Held::is_empty) {
        held.remove(symbol);
    }
}

impl Held {
    fn is_empty(&self) -> bool {
        self.owners.is_empty() && self.activations.is_empty() && self.out.is_empty()
    }

    /// Watching `account`'s levels here restarts at `now`.
    fn restart(&mut self, account: &str, now: i64) {
        for ((by, _), (_, levels, _)) in &mut self.owners {
            if account == by {
                for held in levels {
                    (held.from, held.first) = (now, true);
                }
            }
        }
    }
}

/// [`seen`] for a level at `price`, the print stamped `at` by a feed `behind`
/// this computer's clock.
fn seen_print(held: &mut HeldLevel, price: Decimal, at: i64, behind: i64, watching: bool) -> Seen {
    let reached = reached(held.level.level, held.level.direction, price);
    if reached
        && held
            .unsent
            .as_ref()
            .is_some_and(|(_, second)| at <= *second)
    {
        return Seen::Skip;
    }
    let suspended = held.suspended.is_some();
    seen(
        reached,
        held.at,
        held.from,
        &mut held.first,
        suspended,
        at + behind,
        watching,
    )
}

/// What one update stamped `at`, `reached` or not, is to a level or an
/// activation held at `held_at` and watched from `from`, all on this
/// computer's clock ([`Behind`]), in order: nothing
/// while suspended or stamped before it was held; while its account's read
/// back is out (`!watching`) a reach suspends it; a reach stamped before
/// watching restarted suspends it, as does the first one after a restart
/// (`first`: crossed while Taji was closed); then a reach fires. A lapse while
/// Taji runs restarts nothing: the first live update through fires.
fn seen(
    reached: bool,
    held_at: i64,
    from: i64,
    first: &mut bool,
    suspended: bool,
    at: i64,
    watching: bool,
) -> Seen {
    if suspended || at < held_at {
        return Seen::Skip;
    }
    if !watching || at < from {
        return if reached { Seen::Suspend } else { Seen::Skip };
    }
    if std::mem::take(first) && reached {
        return Seen::Suspend;
    }
    if reached { Seen::Fire } else { Seen::Skip }
}

/// Every step of the book that ended a position in `symbol`, flat or
/// reversed: ours and the venue's fills, and the venue's midnight seed.
fn ends<'a>(steps: &'a [Step], symbol: &'a str) -> impl Iterator<Item = &'a Step> {
    steps
        .iter()
        .filter(move |s| s.instrument.id() == symbol && !s.before.is_zero())
        .filter(|s| s.after.is_zero() || s.after.is_sign_negative() != s.before.is_sign_negative())
}

/// The step that ended `symbol`'s position held at `bound`: the first of
/// [`ends`] past it ([`Bound`]).
fn ended_by<'a>(steps: &'a [Step], symbol: &'a str, bound: Bound) -> Option<&'a Step> {
    let mut in_second = 0;
    ends(steps, symbol).find(|s| {
        in_second += usize::from(s.at == bound.since);
        s.at > bound.since || (s.at == bound.since && in_second > bound.seen)
    })
}

/// What an order placed outside Taji still trades on `side` of `symbol`, as
/// the venue lists it: its quantity where it trades that side or a take or
/// stop of its group does, less what its legs executed on that side.
fn outside_working(order: &taji_brokerage::OrderSnapshot, symbol: &str, side: Side) -> Decimal {
    let Some(asked) = order
        .asked
        .as_ref()
        .filter(|a| listed_id(&a.symbol) == symbol)
    else {
        return Decimal::ZERO;
    };
    let on_side = |leg: &&taji_brokerage::LegState| {
        leg.side == side && listed_id(&leg.instrument_id) == symbol
    };
    let exits = order.legs.iter().filter(on_side).any(|leg| {
        matches!(
            leg.role,
            Some(taji_brokerage::LegRole::Take | taji_brokerage::LegRole::Stop)
        )
    });
    if asked.side != side && !exits {
        return Decimal::ZERO;
    }
    let done: Decimal = (order.legs.iter().filter(on_side))
        .flat_map(|leg| &leg.executions)
        .map(|e| e.quantity.abs())
        .sum();
    (asked.qty - done).max(Decimal::ZERO)
}

/// What `order`, still working, has left to trade on `side` of `symbol`: its
/// own quantity on that side, a bracket's exits over what its entry filled,
/// a spread's legs on it; less what it already filled there.
pub(crate) fn working(order: &OrderView, view: &AccountView, symbol: &str, side: Side) -> Decimal {
    let id = order.intent.intent_id;
    let filled = |on: Side| -> Decimal {
        (view.fills.iter())
            .filter(|f| f.id == id && f.side == on && f.instrument.id() == symbol)
            .map(|f| f.qty.abs())
            .sum()
    };
    let asked = match &order.intent.kind {
        OrderKind::Order { instrument, .. } if instrument.id() != symbol => return Decimal::ZERO,
        OrderKind::Order { side: s, qty, .. } if *s == side => *qty,
        OrderKind::Order {
            side: s,
            entry: Some(_),
            exits,
            ..
        } => exits.iter().map(|t| t.qty).sum::<Decimal>().min(filled(*s)),
        OrderKind::Order { .. } => Decimal::ZERO,
        OrderKind::Spread { legs, qty, .. } => (legs.iter())
            .filter(|leg| leg.instrument.id() == symbol && leg.side == side)
            .map(|leg| qty * Decimal::from(leg.ratio))
            .sum(),
    };
    (asked - filled(side)).max(Decimal::ZERO)
}

/// A tripped level's latch at its quantity, `held`, the tranche it closes,
/// kept beside it for `exits.json` to hold suspended until the answer.
fn trip_latch(
    id: Uuid,
    account: &str,
    owner: &OrderSource,
    symbol: &str,
    level: &SupervisedLevel,
    bound: Bound,
    held: Vec<HeldLevel>,
) -> Latch {
    Latch {
        tranche: Some(Unconfirmed::of(id, account, owner, bound, held, level)),
        ..level_latch(account, owner, symbol, level)
    }
}

/// A tripped level's latch at its quantity.
fn level_latch(account: &str, owner: &OrderSource, symbol: &str, level: &SupervisedLevel) -> Latch {
    Latch {
        account: account.to_string(),
        what: format!(
            "held {} {} {symbol} on {account} for {}",
            level.tranche_id,
            leg_word(level.leg),
            source_key(owner)
        ),
        legs: vec![(symbol.to_string(), level.side, level.qty)],
        spread: None,
        tranche: None,
    }
}

/// Why a level a print at `time` reached is suspended: `why` Taji did not watch it.
fn crossed(level: &SupervisedLevel, time: i64, why: &str) -> String {
    let crossed = format!("crossed {} at {} while {why}", level.level, utc(time));
    match &level.on {
        Some(on) => format!("{} {crossed}", on.symbol),
        None => crossed,
    }
}

/// `time` as the frames say an instant.
fn utc(time: i64) -> String {
    jiff::Timestamp::from_second(time).map_or(time.to_string(), |at| at.to_string())
}

/// A level suspended for `reason` ([`crossed`]): never sent, until the user
/// closes the position or moves the level.
fn flagged_frame(
    account: &str,
    owner: &OrderSource,
    symbol: &str,
    level: &SupervisedLevel,
    reason: &str,
) -> String {
    let what = level_latch(account, owner, symbol, level).what;
    // An `on` level's move past the market is refused, never sent.
    let past = if level.on.is_some() {
        ""
    } else {
        "; a move to a price the market is already past sends at market on the next print"
    };
    format!(
        "flagged: {what} {reason}; not sent: close it, or move the level to watch it again{past}"
    )
}

/// The levels `owner` held on `symbol` released, its position ended as `why` says.
fn released_frame(
    account: &str,
    owner: &OrderSource,
    symbol: &str,
    levels: &[SupervisedLevel],
    why: &str,
) -> String {
    let tranches: BTreeSet<&str> = levels.iter().map(|l| l.tranche_id.as_str()).collect();
    format!(
        "{RELEASED}: {symbol} on {account} {why}; held {} for {} released",
        tranches.into_iter().collect::<Vec<_>>().join(", "),
        source_key(owner)
    )
}

/// An activation suspended for `why`: never sent, until a cancel ends it.
fn activation_flag(id: Uuid, account: &str, why: &str) -> String {
    format!(
        "flagged: held activation {id} on {account}: {why}; not sent: cancel it, or cancel and place it again to watch"
    )
}

/// `update`'s UTC second, delayed or not.
fn stamp(update: &Update) -> Option<i64> {
    let (event, init) = match update {
        Update::Trade(t) => (t.ts_event, t.ts_init),
        Update::Quote(q) => (q.ts_event, q.ts_init),
        _ => return None,
    };
    Some(event.unwrap_or(init).div_euclid(1_000_000_000))
}

/// The equity whose corporate actions move `item`: itself, or an option's
/// underlying equity.
fn equity_of(item: &Subject) -> Option<Subject> {
    let equity = |s: &Subject| s.class() == Some(taji_brokerage::InstrumentClass::Equity);
    match item.class()? {
        taji_brokerage::InstrumentClass::Equity => Some(item.clone()),
        taji_brokerage::InstrumentClass::Option => item.underlying().filter(equity),
        _ => None,
    }
}

/// What `entry` on `symbol` is held on: the position's own item, its
/// levels' `on` symbols and its activations' rule symbols.
fn held_items<'a>(symbol: &str, entry: &'a Held) -> impl Iterator<Item = Subject> + 'a {
    let levels = (entry.owners.values())
        .flat_map(|(_, levels, _)| levels)
        .filter_map(|h| Some(h.level.on.as_ref()?.symbol.clone()));
    let rules = (entry.activations.values())
        .filter_map(|a| Some(held_on(held_rule(&a.intent.kind)?)?.symbol));
    crate::hub::untyped_item(symbol)
        .into_iter()
        .chain(levels)
        .chain(rules)
}

/// The words of an action that moves a held price or size: a split, a
/// reverse split, a symbol change.
fn moves_levels(caev: Option<Caev>) -> Option<&'static str> {
    match caev? {
        Caev::Splf => Some("split"),
        Caev::Splr => Some("reverse split"),
        Caev::Chan => Some("symbol change"),
        _ => None,
    }
}

fn unresolved_frame(id: Uuid, latch: &Latch) -> String {
    format!(
        "unresolved: {} was decided as {id} and its submit never answered; not sent again, check the venue",
        latch.what
    )
}

/// Whether `price`, as `rule`'s judge reads it, passes `rule`.
fn passes(rule: &PriceRule, price: Decimal) -> bool {
    match rule.predicate {
        Predicate::Lt => price < rule.price,
        Predicate::Lte => price <= rule.price,
        Predicate::Gt => price > rule.price,
        Predicate::Gte => price >= rule.price,
    }
}

fn op_word(predicate: Predicate) -> &'static str {
    match predicate {
        Predicate::Lt => "<",
        Predicate::Lte => "<=",
        Predicate::Gt => ">",
        Predicate::Gte => ">=",
    }
}

/// The stream `rule` is judged on, as an `on` stop's: its symbol and judge,
/// [`own_judge`]'s when it names none. The predicate only names the stream
/// for [`Exits::current`]; passing is always [`passes`].
fn held_on(rule: &PriceRule) -> Option<On> {
    let symbol = crate::hub::untyped_item(&rule.symbol)?;
    let below = matches!(rule.predicate, Predicate::Lt | Predicate::Lte);
    Some(On {
        judge: rule.judge.unwrap_or_else(|| own_judge(&symbol, below)),
        symbol,
        predicate: if below {
            supervisor::Predicate::Le
        } else {
            supervisor::Predicate::Ge
        },
    })
}

/// The registry stream `a` is judged on.
fn activation_key(a: &Activation) -> Option<StreamKey> {
    held_on(held_rule(&a.intent.kind)?).map(|on| stream_key(&on.symbol, on.judge))
}

/// `kind` with its `activate` rules cleared, what the venue is sent.
fn unconditioned(mut kind: OrderKind) -> OrderKind {
    let (OrderKind::Order { constraints, .. } | OrderKind::Spread { constraints, .. }) = &mut kind;
    if let Some(c) = constraints {
        c.activate.clear();
        if !c.is_set() {
            *constraints = None;
        }
    }
    kind
}

/// One line per thing Taji watches itself, `alias` naming its account: each
/// level not suspended, `<symbol> <leg> [<on> ]<level> on <account>`; each
/// activation not suspended, `<symbol> held order on <account>`; each spread
/// tranche supervised or whose close is out, `<root> stop <stop> on <account>`.
fn holding(
    held: &BTreeMap<String, Held>,
    spreads: &HashMap<Uuid, Spread>,
    alias: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (symbol, entry) in held {
        for ((account, _), (_, levels, _)) in &entry.owners {
            for h in levels.iter().filter(|h| h.suspended.is_none()) {
                let on =
                    (h.level.on.as_ref()).map_or(String::new(), |on| format!("{} ", on.symbol));
                let leg = ExitLevel::from(&h.level).leg.word();
                let level = h.level.level;
                lines.push(format!("{symbol} {leg} {on}{level} on {}", alias(account)));
            }
        }
        for a in entry.activations.values().filter(|a| a.suspended.is_none()) {
            lines.push(format!(
                "{symbol} held order on {}",
                alias(&a.intent.account)
            ));
        }
    }
    for spread in spreads.values() {
        let root = match spread.legs.first().map(|leg| &leg.instrument) {
            Some(intent::Instrument::Option { root, .. }) => root.clone(),
            Some(other) => other.id(),
            None => "spread".into(),
        };
        for row in (spread.rows.iter())
            .filter(|row| row.state == TrancheState::Supervised || spread.out(row.tranche))
        {
            lines.push(format!(
                "{root} stop {} on {}",
                row.stop,
                alias(&spread.account)
            ));
        }
    }
    lines
}

/// Where an order Taji holds for a price rule stands.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ActivationState {
    /// Held until its rule passes.
    Held,
    /// Its rule passed; the venue has not answered the place.
    Sending,
    /// Released before it fired.
    Cancelled,
    /// Its time in force ended while held.
    Expired,
    /// The place was refused.
    Rejected,
}

/// An order Taji holds for a price rule, as the `orders` read and `trading/exits` show it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct HeldOrder {
    /// The order's id, the `intent_id` it will be placed with.
    pub intent_id: Uuid,
    /// The handle of the row it will be placed on.
    pub account: String,
    /// The instrument's id.
    pub symbol: String,
    pub kind: OrderKind,
    pub state: ActivationState,
    pub held_by: HeldBy,
    /// The rule it waits on, in words.
    pub note: Option<String>,
    /// How an ended one ended; `null` while held or sending.
    pub why: Option<String>,
    /// Why a held one is not judged.
    pub suspended: Option<String>,
}

/// Who holds an order that waits on its rule: Taji, never a venue.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum HeldBy {
    Taji,
}

/// An activation as the `orders` read and `trading/exits` show it.
fn held_order(
    intent: &OrderIntent,
    state: ActivationState,
    why: Option<&String>,
    suspended: Option<&String>,
) -> HeldOrder {
    let symbol = intent.kind.instrument().id();
    let note = held_rule(&intent.kind).map(|rule| {
        let judge = match held_on(rule).map_or(Judge::Tick, |on| on.judge) {
            Judge::Tick => "print",
            judge => judge_word(judge),
        };
        format!(
            "sent when {} {} {} on each live {judge}; judged in {symbol}'s session, only while Taji runs",
            rule.symbol,
            op_word(rule.predicate),
            rule.price
        )
    });
    HeldOrder {
        intent_id: intent.intent_id,
        account: intent.account.clone(),
        symbol,
        kind: intent.kind.clone(),
        state,
        held_by: HeldBy::Taji,
        note,
        why: why.cloned(),
        suspended: suspended.cloned(),
    }
}

/// What `GET /read/trading/exits` answers.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct HeldExits {
    /// One row per symbol Taji holds levels or orders over, `[]` with none.
    pub rows: Vec<ExitRow>,
    /// What boot found on disk and could not resume (an entry of `exits.json`, a plan, a staged
    /// draft, an account), one line each, kept for the run: nothing this run does resumes what one
    /// names.
    /// `[]` with none.
    pub notices: Vec<String>,
}

/// One symbol's row on `trading/exits`: what Taji holds over it, every account in it.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitRow {
    /// The instrument's id.
    pub symbol: String,
    /// Why the day's corporate-actions check of an equity this row's exits
    /// are held on (its own, an option's underlying, a level's `on` or a
    /// rule's symbol) did not run, in its `failed` notice's words: what is
    /// held stays live, unscreened. `null` once a check answers, or with no
    /// equity.
    pub actions_unchecked: Option<String>,
    pub owners: Vec<ExitOwner>,
    /// The orders in this symbol held until their rule passes.
    pub activations: Vec<ExitActivation>,
}

/// The levels one owner holds over one account's position.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitOwner {
    /// The handle of the account whose position the levels cover.
    pub account: String,
    /// `human`, `agent:<id>` or `seat:<desk>/<name>`.
    pub owner: String,
    pub legs: Vec<ExitLeg>,
}

/// A price level Taji watches and the order it sends when reached.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitLevel {
    /// The id of the exit pair the level belongs to.
    pub tranche: String,
    pub leg: ExitKind,
    /// The side of the order to send, never the position's: a long's exits sell.
    pub side: Side,
    /// The quantity the order sends.
    pub qty: Decimal,
    /// The price that trips it.
    pub level: Decimal,
    pub direction: ExitDirection,
    /// The other symbol's stream it is judged on (a plan's stop on another symbol); `null` for its own.
    pub on: Option<On>,
}

impl From<&SupervisedLevel> for ExitLevel {
    fn from(level: &SupervisedLevel) -> Self {
        Self {
            tranche: level.tranche_id.clone(),
            leg: match level.leg {
                Leg::Take => ExitKind::Take,
                Leg::Stop => ExitKind::Stop,
            },
            side: level.side,
            qty: level.qty,
            level: level.level,
            direction: match level.direction {
                TriggerDirection::AtOrBelow => ExitDirection::AtOrBelow,
                TriggerDirection::AtOrAbove => ExitDirection::AtOrAbove,
            },
            on: level.on.clone(),
        }
    }
}

/// Which exit of a pair.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ExitKind {
    Take,
    Stop,
}

impl ExitKind {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Stop => "stop",
        }
    }
}

/// Which way price moves to reach a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitDirection {
    AtOrBelow,
    AtOrAbove,
}

/// A level Taji holds and the stream it is judged on.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitLeg {
    #[serde(flatten)]
    pub level: ExitLevel,
    /// Why Taji will not send this leg; `null` while it is judged.
    pub suspended: Option<String>,
    /// `null` where no stream is open for it.
    pub feed: Option<ExitFeed>,
}

/// A held order and the stream its rule is judged on.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitActivation {
    #[serde(flatten)]
    pub order: HeldOrder,
    /// `null` where the rule names no stream.
    pub feed: Option<ExitFeed>,
}

/// The one hub stream per (symbol, product) a level or rule is judged on.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ExitFeed {
    /// The data product's wire word, `trades` or `quotes`.
    pub product: &'static str,
    /// The provider's wire word, `null` before one is chosen.
    pub provider: Option<&'static str>,
    pub state: ExitFeedState,
    /// Why a lapsed stream lapsed.
    pub reason: Option<String>,
    /// The newest judged print's UTC second.
    pub last_utc: Option<i64>,
}

/// Whether a level's or rule's stream is delivering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitFeedState {
    Opening,
    Live,
    Lapsed,
}

/// Whether `activation`'s time in force ended by `utc`.
fn expired(activation: &Activation, utc: i64) -> bool {
    expires_utc(&activation.intent.kind, activation.held_utc).is_some_and(|end| utc >= end)
}

/// When an order held at `held` stops being good: a `Gtd`'s instant or its
/// date's close; a `Gtc` and a venue's week and month durations never here;
/// any other the first US equities regular close after it was held.
fn expires_utc(kind: &OrderKind, held: i64) -> Option<i64> {
    let cal = taji_brokerage::calendar::SessionCalendar::UsEquities;
    let ny = jiff::tz::TimeZone::get("America/New_York").ok()?;
    let close_after = |from: jiff::civil::Date, after: i64| {
        from.series(jiff::ToSpan::day(1))
            .take(14)
            .filter_map(|date| cal.session(date))
            .map(|session| session.close.as_second())
            .find(|close| *close > after)
    };
    match kind.tif() {
        Tif::Gtc | Tif::EndOfWeek | Tif::EndOfMonth | Tif::NextEndOfMonth => None,
        Tif::Gtd(intent::GoodTill::At(at)) => Some(at.as_second()),
        Tif::Gtd(intent::GoodTill::Date(date)) => close_after(date, i64::MIN),
        _ => close_after(
            jiff::Timestamp::from_second(held)
                .ok()?
                .to_zoned_datetime(ny)
                .date(),
            held,
        ),
    }
}

fn expiry(intent: &OrderIntent) -> String {
    format!("its {:?} time in force ended unsent", intent.kind.tif())
}

fn expired_frame(intent: &OrderIntent) -> String {
    format!(
        "held activation {} on {} expired: {}",
        intent.intent_id,
        intent.account,
        expiry(intent)
    )
}

/// The level is reached; the point is to be out, so the exit is the held
/// class's plain market order.
fn exit_order(
    account: &str,
    symbol: &str,
    level: &SupervisedLevel,
    close: Decimal,
    asof: jiff::Timestamp,
) -> Result<HumanOrder, taji_brokerage::intent::Unsupported> {
    Ok(HumanOrder {
        hedge_ref: None,
        account: account.to_string(),
        ref_price: close,
        ref_price_asof: asof,
        kind: OrderKind::closing(
            symbol,
            level.side,
            level.qty,
            intent::Exec::Market,
            Tif::Day,
        )?,
    })
}

fn stream_key(symbol: &Subject, judge: Judge) -> StreamKey {
    (symbol.clone(), supervisor::product(symbol, judge))
}

/// The symbol and judge `level`, held over `symbol`'s position, is judged on:
/// its `on`'s, else the position's own prints, but where those ride its
/// quotes (an option's) the side that crosses the level last, so the whole
/// quote is through it: an option's prints are sparse and some quote streams
/// pair none, and IBKR's and Robinhood's option stops trigger so.
fn feed_of(symbol: &str, level: &SupervisedLevel) -> Option<(Subject, Judge)> {
    if let Some(on) = &level.on {
        return Some((on.symbol.clone(), on.judge));
    }
    let item = crate::hub::untyped_item(symbol)?;
    let judge = own_judge(&item, level.direction == TriggerDirection::AtOrBelow);
    Some((item, judge))
}

/// The judge a level or rule on `item` naming none reads: its prints, but
/// an option's or future option's quotes, the side that crosses it last
/// (`below` on the ask, above on the bid). An index's quotes carry its last
/// and no sides, so it reads prints.
fn own_judge(item: &Subject, below: bool) -> Judge {
    match item.class() {
        Some(
            taji_brokerage::InstrumentClass::Option | taji_brokerage::InstrumentClass::FutureOption,
        ) if below => Judge::Quote(QuoteSide::Ask),
        Some(
            taji_brokerage::InstrumentClass::Option | taji_brokerage::InstrumentClass::FutureOption,
        ) => Judge::Quote(QuoteSide::Bid),
        _ => Judge::Tick,
    }
}

/// The `spread:` quotes stream a spread on `legs` reads, whatever each leg
/// opens or closes.
pub(crate) fn spread_key(legs: &[intent::Leg]) -> StreamKey {
    let legs = (legs.iter())
        .map(|leg| intent::Leg {
            effect: None,
            ..leg.clone()
        })
        .collect();
    (Subject::Spread(legs), DataProduct::Quotes)
}

fn key_of(symbol: &str, level: &SupervisedLevel) -> Option<StreamKey> {
    feed_of(symbol, level).map(|(item, judge)| stream_key(&item, judge))
}

/// The distinct streams `levels` held over `symbol` read.
fn keys_of(symbol: &str, levels: &[SupervisedLevel]) -> Result<BTreeSet<StreamKey>, TradingError> {
    levels
        .iter()
        .map(|level| key_of(symbol, level).ok_or_else(|| not_a_symbol(symbol)))
        .collect()
}

fn not_a_symbol(symbol: &str) -> TradingError {
    TradingError::NoSource(format!("{symbol} is not a symbol"))
}

/// A tick read off `symbol`'s quotes from `provider`, which carry no print.
fn unpriced_words(symbol: &Subject, provider: Option<ProviderId>) -> String {
    format!(
        "{symbol}: {}'s quotes carry no last price; its tick levels are not judged: judge them on quote bid, ask or mid",
        provider.map_or("its provider", ProviderId::wire)
    )
}

/// A judge as the frames say it: `tick`, `quote bid`.
pub(crate) fn judge_word(judge: Judge) -> &'static str {
    match judge {
        Judge::Tick => "tick",
        Judge::Quote(QuoteSide::Bid) => "quote bid",
        Judge::Quote(QuoteSide::Ask) => "quote ask",
        Judge::Quote(QuoteSide::Mid) => "quote mid",
    }
}

impl Stream {
    /// `judge`'s price off the last update it reads, its instant, and when
    /// that update arrived.
    fn priced(&self, judge: Judge) -> Option<(Decimal, i64, i64)> {
        self.last.iter().find_map(|(update, arrived)| {
            supervisor::price_of(judge, update).map(|(price, at)| (price, at, *arrived))
        })
    }

    /// A leg's `feed`, `product` this stream's, as `judge` reads it.
    fn feed(&self, judge: Judge, product: DataProduct) -> ExitFeed {
        let (state, reason) = match &self.state {
            StreamState::Opening => (ExitFeedState::Opening, None),
            StreamState::Live => (ExitFeedState::Live, None),
            StreamState::Lapsed(why) => (ExitFeedState::Lapsed, Some(why.clone())),
        };
        ExitFeed {
            product: product.wire(),
            provider: self.provider.map(ProviderId::wire),
            state,
            reason,
            last_utc: self.priced(judge).map(|(_, at, _)| at),
        }
    }
}

fn leg_word(leg: Leg) -> &'static str {
    match leg {
        Leg::Take => "take",
        Leg::Stop => "stop",
    }
}

/// `held` as `exits.json` keeps it: its node, when it was first held, and
/// why it is suspended, if it is.
fn saved_level(held: &HeldLevel) -> Value {
    let mut row = json!(ExitLevel::from(&held.level));
    row["held_utc"] = held.at.into();
    if let Some(why) = &held.suspended {
        row["suspended"] = why.as_str().into();
    }
    row
}

/// The levels `exits.json` keeps, watched from `now`.
fn levels_of(rows: &Value, now: i64) -> Option<Vec<HeldLevel>> {
    rows.as_array()?
        .iter()
        .map(|row| {
            let level = SupervisedLevel {
                tranche_id: row["tranche"].as_str()?.to_string(),
                leg: match row["leg"].as_str()? {
                    "take" => Leg::Take,
                    "stop" => Leg::Stop,
                    _ => return None,
                },
                side: serde_json::from_value::<Side>(row["side"].clone()).ok()?,
                qty: row["qty"].as_str()?.parse().ok()?,
                level: row["level"].as_str()?.parse().ok()?,
                direction: match row["direction"].as_str()? {
                    "at_or_below" => TriggerDirection::AtOrBelow,
                    "at_or_above" => TriggerDirection::AtOrAbove,
                    _ => return None,
                },
                on: match &row["on"] {
                    Value::Null => None,
                    on => Some(serde_json::from_value(on.clone()).ok()?),
                },
            };
            let suspended = match &row["suspended"] {
                Value::Null => None,
                Value::String(why) => Some(why.clone()),
                _ => return None,
            };
            Some(HeldLevel {
                level,
                at: row["held_utc"].as_i64()?,
                from: now,
                behind: Behind::Unread,
                first: true,
                suspended,
                refused: false,
                unsent: None,
            })
        })
        .collect()
}

/// The owner a `source_key` names; only a human, an agent or a seat holds.
fn owner_of(key: &str) -> Option<OrderSource> {
    if key == "human" {
        return Some(OrderSource::Human);
    }
    if let Some(id) = key.strip_prefix("agent:") {
        return Some(OrderSource::Agent(id.to_string()));
    }
    key.strip_prefix("seat:")
        .map(|id| OrderSource::Seat(id.to_string()))
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::LazyLock;
    use taji_brokerage::OrderSnapshot;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::traits::ExecutionOps;
    use taji_plugin::vendor::VendorError;

    use super::*;
    use crate::config::{AccountConfig, Arm, TradingConfig};
    use crate::hub::tests::{FakeStream, hub_over, open_clock, settle};
    use stadium::clock::Clock;
    use taji_brokerage::InstrumentClass;
    use taji_brokerage::intent::OrderIntent;
    use taji_types::OHLCV;
    use taji_types::testing::HANG;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    /// 09:31 ET Tuesday 2026-09-15.
    const MINUTE: i64 = 1_789_479_060;

    /// The furthest past [`live_second`] a test stamps a print.
    const LIVE_SPAN: i64 = 180;

    fn config(dir: &Path, accounts: &[&str], hub: Arc<Hub>) -> TradingConfig {
        TradingConfig {
            carry: Some(
                accounts
                    .iter()
                    .fold(crate::config::Carry::hub(hub), |c, a| {
                        c.sim_armed(a, Some(dir))
                    }),
            ),
            state_dir: dir.to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: accounts
                .iter()
                .map(|account| AccountConfig {
                    account: (*account).to_string(),
                    arm: Arm::Sim,
                    hash: String::new(),
                    tail: String::new(),
                })
                .collect(),
            reconcile_cadence: Duration::from_secs(3600),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
        }
    }

    async fn root(dir: &Path, accounts: &[&str], vendor: &Arc<FakeStream>) -> Arc<TradingRoot> {
        TradingRoot::boot(&config(dir, accounts, hub_over(vendor.clone())))
            .await
            .expect("the sim arms")
    }

    fn stop(at: i64) -> SupervisedLevel {
        SupervisedLevel {
            tranche_id: "run".into(),
            leg: Leg::Stop,
            side: Side::Sell,
            qty: Decimal::ONE,
            level: Decimal::new(at, 0),
            direction: TriggerDirection::AtOrBelow,
            on: None,
        }
    }

    fn target(at: i64) -> SupervisedLevel {
        SupervisedLevel {
            leg: Leg::Take,
            direction: TriggerDirection::AtOrAbove,
            ..stop(at)
        }
    }

    /// `qty` AMD bought on `account` at market, once the book holds it.
    async fn hold_shares(root: &Arc<TradingRoot>, account: &str, qty: i64) {
        hold_in(root, account, "AMD", qty).await;
    }

    /// `qty` of `symbol` held on `account` off a mark at 100, bought at
    /// market or, an option the sim neither rests nor fills, a seeded fill
    /// after the boot's pass, so that listing, which never holds it, is
    /// older than the fill and bounds no close; once the book holds it.
    async fn hold_in(root: &Arc<TradingRoot>, account: &str, symbol: &str, qty: i64) {
        let model = crate::model::TradingModel::boot(root, account);
        let (price, qty) = (Decimal::new(100, 0), Decimal::new(qty, 0));
        model.mark(symbol, price, root.now());
        let item = crate::hub::untyped_item(symbol).expect("a symbol");
        if item.class() == Some(InstrumentClass::Option) {
            settle("the boot's pass seated the venue", || {
                root.read_model().venue_held().as_of(account).is_some()
            })
            .await;
            model
                .seed_fill(
                    taji_types::ids::mint("intent"),
                    symbol,
                    qty,
                    price,
                    "x-open",
                )
                .await;
        } else {
            (model.place_at_market(&item, Side::Buy, qty, false).await)
                .expect("the sim fills at market");
        }
        settle("the book holds it", || {
            (root.read_model().book(account).iter())
                .any(|row| row.symbol() == symbol && row.net == qty)
        })
        .await;
    }

    /// The exits Taji sent on `account`.
    fn exits_sent(root: &TradingRoot, account: &str) -> Vec<OrderIntent> {
        root.read_model()
            .account(account)
            .map(|view| {
                view.orders
                    .values()
                    .filter(|order| matches!(order.intent.source, OrderSource::Exit(_)))
                    .map(|order| order.intent.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The one exit the account's journal holds, once the read model has it.
    async fn the_exit(root: &TradingRoot, account: &str) -> OrderIntent {
        let mut sent = Vec::new();
        settle("an exit reached the account", || {
            sent = exits_sent(root, account);
            !sent.is_empty()
        })
        .await;
        assert_eq!(sent.len(), 1, "one exit: {sent:?}");
        sent.remove(0)
    }

    /// The journal folded into `account`'s read model now, not when the
    /// append's notification gets there: a check that nothing was sent reads
    /// every append, with no wall-clock wait.
    async fn drained(root: &TradingRoot, account: &str) {
        root.read_model().refolded(account).await;
    }

    /// Every `failed` frame on the node, the corporate-actions check's
    /// notice aside: no test hub answers that check unless it holds actions,
    /// and [`an_unanswered_corporate_actions_check_warns_and_keeps_the_stop`]
    /// reads the notice.
    fn failures(heard: &mut broadcast::Receiver<ModelEvent>) -> Vec<String> {
        (notices(heard).into_iter())
            .filter(|err| !err.contains(UNCHECKED))
            .collect()
    }

    /// The words of the corporate-actions check's notice.
    const UNCHECKED: &str = ": corporate actions ex ";

    fn notices(heard: &mut broadcast::Receiver<ModelEvent>) -> Vec<String> {
        frames(heard)
            .into_iter()
            .filter_map(|event| match event {
                ModelEvent::Failed { path, err } if path == NODE => Some(err),
                _ => None,
            })
            .collect()
    }

    fn frames(heard: &mut broadcast::Receiver<ModelEvent>) -> Vec<ModelEvent> {
        std::iter::from_fn(|| heard.try_recv().ok()).collect()
    }

    /// The stream AMD's own levels read: its prints.
    fn amd_key() -> StreamKey {
        ("equity:AMD".parse().unwrap(), DataProduct::Trades)
    }

    /// `provider`'s AMD print at `price`, stamped `at`, `delayed` as it marks it.
    fn amd_tick(
        provider: ProviderId,
        price: f64,
        at: i64,
        delayed: Option<bool>,
    ) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: "AMD".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider,
            price: d(price),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    }

    fn amd_print(provider: ProviderId, price: f64, at: i64) -> Update {
        let crate::hub::TickEvent::Trade(trade) = amd_tick(provider, price, at, Some(false)) else {
            unreachable!()
        };
        Update::Trade(trade)
    }

    /// A live Alpaca print of AMD at `price` stamped `at`, judged as its
    /// stream's task judges it.
    async fn print(exits: &Exits, price: f64, at: i64) {
        (exits.judged(&amd_key(), amd_print(taji_alpaca::provider(), price, at))).await;
    }

    #[tokio::test]
    async fn a_print_through_a_held_level_trips_it_once_with_its_siblings() {
        for (case, levels, mark, short, through) in [
            ("a stop", vec![stop(95)], None, 95.01, 94.0),
            (
                "a target beside its stop",
                vec![target(105), stop(95)],
                None,
                104.99,
                106.0,
            ),
            (
                "a stop on shares the venue marks",
                vec![stop(95)],
                Some(96.0),
                95.01,
                94.0,
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let vendor = FakeStream::new();
            let root = root(dir.path(), &["SIM"], &vendor).await;
            hold_shares(&root, "SIM", 1).await;
            if mark.is_some() {
                listed_at(&root, 1, now(), mark.map(d)).await;
            }
            let exits = root.exits();
            exits
                .hold("SIM", "AMD", levels, Bind::Fresh(OrderSource::Human))
                .expect("the feed opens");
            held_since(exits, "AMD", MINUTE - 60);
            let mut heard = exits.subscribe();

            print(exits, short, MINUTE).await;
            drained(&root, "SIM").await;
            assert!(
                exits_sent(&root, "SIM").is_empty(),
                "{case}: short of every level"
            );
            print(exits, through, MINUTE + 1).await;

            let exit = the_exit(&root, "SIM").await;
            assert_eq!(exit.source, OrderSource::Exit(Box::new(OrderSource::Human)));
            let priced = d(mark.unwrap_or(through));
            assert_eq!(exit.ref_price, priced, "{case}: the mark, else the print");
            assert_eq!(exit.ref_price_asof.as_second(), MINUTE + 1, "the print's");
            assert!(
                exits.held("SIM", "AMD").is_empty(),
                "{case}: the level left the set, its sibling with it"
            );
            assert!(
                frames(&mut heard).contains(&ModelEvent::Changed { path: NODE.into() }),
                "{case}: the fire is framed"
            );

            print(exits, 90.0, MINUTE + 2).await;
            drained(&root, "SIM").await;
            assert_eq!(
                exits_sent(&root, "SIM").len(),
                1,
                "{case}: a tripped level cannot refire, nor its sibling fire"
            );
        }
    }

    /// The seat the hold tests place and hold as.
    const BOT: &str = "desk/bot";

    /// [`BOT`]'s gate row on SIM trading AMD and SPY alone, shares and options.
    fn bot_row() -> crate::config::SeatGate {
        use stadium::gate::{SourceConfig, allow_entry, position_limit_key};
        let ten = Decimal::TEN;
        crate::config::SeatGate {
            source: OrderSource::Seat(BOT.into()),
            account: "SIM".into(),
            gate: SourceConfig {
                kill: false,
                expires: None,
                max_intents_per_minute: 30,
                notional_cap: Decimal::new(100_000, 0),
                allow: [InstrumentClass::Equity, InstrumentClass::Option]
                    .map(|class| allow_entry("SIM", class))
                    .to_vec(),
                position_limits: ["AMD", "SPY"]
                    .map(|listed| (position_limit_key("SIM", listed), ten))
                    .into(),
                max_contracts: ten,
                max_future_contracts: ten,
                // Past any wait a loaded run makes: no test here judges freshness.
                max_ref_price_age_ms: 60_000,
                capped_only: true,
                hours: None,
            },
        }
    }

    /// [`BOT`] places `order` under a new id; the actor's answer.
    async fn bot_places(root: &TradingRoot, order: crate::commands::SeatOrder) -> SubmitOutcome {
        (root
            .place_seat(BOT, taji_types::ids::mint("intent"), order)
            .await)
            .expect("the actor answers")
            .outcome
    }

    /// One of `instrument` to `side` on SIM at `entry`, `effect` on an
    /// option, quoted at `price` on `root`'s hub at its now: stamped there.
    fn one_of(
        root: &TradingRoot,
        instrument: intent::Instrument,
        side: Side,
        entry: intent::Exec,
        effect: Option<PositionIntentEffect>,
        price: Decimal,
    ) -> crate::commands::SeatOrder {
        let symbol = instrument.id();
        crate::hub::fake::quote_at(root.hub(), &symbol, (price, price), None, root.now());
        let mut kind = crate::model::market_kind(instrument, side, Decimal::ONE, effect);
        if let OrderKind::Order { entry: at, .. } = &mut kind {
            *at = Some(entry);
        }
        crate::commands::SeatOrder {
            account: "SIM".into(),
            kind,
        }
    }

    /// Whether `outcome` is the refusal a hold on [`BOT`] answers.
    fn held_back(outcome: &SubmitOutcome) -> bool {
        matches!(
            outcome,
            SubmitOutcome::Rejected(stadium::gate::RejectReason::Halted {
                taxonomy: stadium::halt::HaltTaxonomy::Requested,
                ..
            })
        )
    }

    /// A stop Taji holds for a seat trips under a person's hold on that seat,
    /// which refuses the seat's own next order, and closes the seat's position.
    #[tokio::test]
    async fn a_requested_halt_still_fires_a_held_stop() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        root.set_rows(vec![bot_row()])
            .await
            .expect("the row is set");
        let model = crate::model::TradingModel::boot(&root, "SIM");
        model.mark("AMD", Decimal::ONE_HUNDRED, taji_types::clock::now());
        let amd_buy = || {
            let amd = intent::Instrument::Equity {
                symbol: "AMD".into(),
            };
            one_of(
                &root,
                amd,
                Side::Buy,
                intent::Exec::Market,
                None,
                Decimal::ONE_HUNDRED,
            )
        };
        let bought = bot_places(&root, amd_buy());
        assert!(
            matches!(bought.await, SubmitOutcome::Accepted { .. }),
            "the seat buys"
        );
        settle("the book holds the seat's AMD", || {
            (root.read_model().book("SIM").iter())
                .any(|row| row.symbol() == "AMD" && row.net == Decimal::ONE)
        })
        .await;
        let seat = OrderSource::Seat(BOT.into());
        let exits = root.exits();
        (exits.hold("SIM", "AMD", vec![stop(95)], Bind::Fresh(seat.clone())))
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);

        (root.hold(BOT, stadium::halt::Holder::Person, "stop"))
            .await
            .expect("held");
        let refused = bot_places(&root, amd_buy()).await;
        assert!(held_back(&refused), "{refused:?}");
        print(exits, 94.0, MINUTE + 1).await;

        let exit = the_exit(&root, "SIM").await;
        assert_eq!(exit.source, OrderSource::Exit(Box::new(seat)));
        settle("the stop closed the seat's AMD", || {
            !(root.read_model().book("SIM").iter())
                .any(|row| row.symbol() == "AMD" && !row.net.is_zero())
        })
        .await;
    }

    /// 100 AMD with a sell stop at 90 over all of it, held the day before
    /// [`MINUTE`].
    async fn held_over_a_hundred(root: &Arc<TradingRoot>) {
        hold_shares(root, "SIM", 100).await;
        let exits = root.exits();
        let level = SupervisedLevel {
            qty: Decimal::ONE_HUNDRED,
            ..stop(90)
        };
        (exits.hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human)))
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 86_400);
    }

    /// A 2:1 split of AMD ex the print's day suspends the stop before that
    /// day's first print is judged: the print at 50 sends nothing.
    #[tokio::test]
    async fn a_split_ex_today_suspends_a_held_stop() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let amd: Subject = "equity:AMD".parse().unwrap();
        crate::hub::reference::hold_actions(
            root.hub(),
            &amd,
            &[("split", "forward", "2026-09-15", (1, 2))],
        );
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        let mut heard = exits.subscribe();

        print(exits, 50.0, MINUTE).await;
        drained(&root, "SIM").await;
        let said = failures(&mut heard);
        assert!(
            exits_sent(&root, "SIM").is_empty(),
            "nothing sent: {said:?}"
        );
        let why = exits.suspension("SIM", "AMD", "run", Leg::Stop);
        assert!(why.as_ref().is_some_and(|w| w.contains("split")), "{why:?}");
        assert!(
            said.iter()
                .any(|s| s.starts_with("flagged:") && s.contains("split")),
            "{said:?}"
        );
        assert!(
            exits.node()["rows"][0]["actions_unchecked"].is_null(),
            "checked"
        );
    }

    /// A day is checked only once a read answered: the day's first print, at
    /// 07:00 ET, comes while no source answers for corporate actions. One does
    /// by the open, with a 2:1 split ex that day: the open's print at 50 sends
    /// nothing.
    #[tokio::test]
    async fn a_corporate_actions_check_that_failed_is_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        print(exits, 100.0, SEVEN_ET).await;
        let unchecked = exits.node()["rows"][0]["actions_unchecked"].clone();
        assert!(unchecked.is_string(), "not checked at 07:00: {unchecked}");

        crate::hub::reference::hold_actions(
            root.hub(),
            &"equity:AMD".parse().unwrap(),
            &[("split", "forward", "2026-09-15", (1, 2))],
        );
        print(exits, 50.0, MINUTE).await;
        drained(&root, "SIM").await;
        let sold: Vec<Decimal> = (exits_sent(&root, "SIM").iter())
            .map(|exit| exit.kind.qty())
            .collect();
        assert_eq!(sold, Vec::<Decimal>::new(), "shares sold on the split");
        assert_eq!(suspended(exits).len(), 1, "suspended for the split");
    }

    /// A corporate-actions read that answers past its [`ACTIONS_WAIT`] still
    /// suspends what a split ex that day left held, no print asking.
    #[tokio::test(start_paused = true)]
    async fn a_corporate_actions_answer_past_its_wait_still_suspends() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        crate::hub::reference::hold_actions(
            root.hub(),
            &"equity:AMD".parse().unwrap(),
            &[("split", "forward", "2026-09-15", (1, 2))],
        );
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *exits.actions_gate.lock().unwrap() = Some(gate.clone());
        print(exits, 100.0, MINUTE).await;
        assert!(suspended(exits).is_empty(), "not answered yet");
        assert!(exits.node()["rows"][0]["actions_unchecked"].is_string());

        gate.add_permits(1);
        settle("the late answer suspends it", || {
            suspended(exits).len() == 1
        })
        .await;
        assert!(exits.node()["rows"][0]["actions_unchecked"].is_null());
    }

    /// A split suspends the spreads with a leg on its equity and no other,
    /// framed: SPY's the vertical of its puts, AMD's only the stop beside it.
    #[tokio::test]
    async fn a_split_ex_today_suspends_the_spreads_on_its_equity_alone() {
        let today = (taji_types::clock::now().in_tz("America/New_York"))
            .expect("the New York zone loads")
            .date()
            .to_string();
        for (split, ex, spread) in [
            ("SPY", today.as_str(), TrancheState::Suspended),
            ("AMD", "2026-09-15", TrancheState::Supervised),
        ] {
            eprintln!("case: {split} splits");
            let dir = tempfile::tempdir().unwrap();
            let nets = Arc::new(Nets::default());
            let root = sim_root(dir.path(), &nets, &journal(), Clock::Wall).await;
            crate::hub::reference::hold_actions(
                root.hub(),
                &format!("equity:{split}").parse().unwrap(),
                &[("split", "forward", ex, (1, 2))],
            );
            let exits = root.exits();
            let mut heard = exits.subscribe();
            let tranches = vec![tranche(None, 240)];
            let id = sold_vertical(&root, &nets, OrderSource::Human, tranches).await;
            exits
                .hold(
                    "SIM",
                    "AMD",
                    vec![stop(90)],
                    Bind::Fresh(OrderSource::Human),
                )
                .expect("the feed opens");
            held_since(exits, "AMD", MINUTE - 86_400);
            print(exits, 95.0, MINUTE).await;

            let held = row(&root, id);
            assert_eq!(held.state, spread, "{split}: {held:?}");
            let said = failures(&mut heard);
            let flagged: Vec<&String> = (said.iter())
                .filter(|s| s.starts_with("flagged:"))
                .collect();
            assert!(
                matches!(flagged.as_slice(), [one] if one.contains(split) && one.contains("split ex")),
                "{split}: {said:?}"
            );
        }
    }

    /// Reconcile adopting 100 AMD more than Taji saw fill suspends the stop:
    /// no corporate-actions provider needed, the print at 50 sends nothing.
    #[tokio::test]
    async fn an_unseen_quantity_change_suspends_a_held_stop() {
        use stadium::discrepancy::{Discrepancy, DiscrepancyKind, QuietMark};
        use stadium::event::{AdjustmentBody, EventKind, NewEvent, TerminalSource};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        let break_id = taji_types::ids::mint("break");
        let discrepancy = Discrepancy {
            break_id,
            account: "SIM".into(),
            instrument: "AMD".into(),
            owner: None,
            kind: DiscrepancyKind::QuantityExcess,
            expected: Decimal::ONE_HUNDRED,
            actual: Decimal::new(200, 0),
            structure: Vec::new(),
        };
        let quiet = QuietMark {
            last_order_event: 0,
            venue_cum: Decimal::ZERO,
            in_flight: Decimal::ZERO,
        };
        let adopted = EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "adopt".into(),
            adjustment_id: format!("adopt:{break_id}"),
            body: AdjustmentBody::VenueAdopted {
                instrument_id: "AMD".into(),
                instrument: taji_brokerage::intent::Instrument::Equity {
                    symbol: "AMD".into(),
                },
                quantity_delta: Decimal::ONE_HUNDRED,
                venue_avg: None,
            },
        };
        let now = taji_types::clock::now();
        (root.journal())
            .append_money(&[
                NewEvent::new(
                    "SIM",
                    now,
                    EventKind::DiscrepancyOpened { discrepancy, quiet },
                ),
                NewEvent::new("SIM", now, adopted),
            ])
            .await
            .expect("the journal takes it");
        settle("the book holds 200", || {
            (root.read_model().book("SIM").iter())
                .any(|row| row.symbol() == "AMD" && row.net == Decimal::new(200, 0))
        })
        .await;
        let mut heard = exits.subscribe();

        print(exits, 50.0, MINUTE).await;
        drained(&root, "SIM").await;
        assert!(exits_sent(&root, "SIM").is_empty(), "nothing sent");
        let why = exits.suspension("SIM", "AMD", "run", Leg::Stop);
        assert!(why.as_ref().is_some_and(|w| w.contains("200")), "{why:?}");
        let said = failures(&mut heard);
        assert!(said.iter().any(|s| s.starts_with("flagged:")), "{said:?}");
    }

    /// No corporate-actions provider answering is framed once, in the words
    /// the symbol's exits row carries, and keeps the stop armed: the first
    /// print through fires it.
    #[tokio::test]
    async fn an_unanswered_corporate_actions_check_warns_and_keeps_the_stop() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        let mut heard = exits.subscribe();

        print(exits, 95.0, MINUTE).await;
        let row = exits.node()["rows"][0]["actions_unchecked"].clone();
        print(exits, 89.0, MINUTE + 1).await;
        the_exit(&root, "SIM").await;
        let said = notices(&mut heard);
        let unchecked: Vec<&String> = (said.iter()).filter(|s| s.contains(UNCHECKED)).collect();
        assert_eq!(unchecked.len(), 1, "framed once: {said:?}");
        assert!(
            unchecked[0].starts_with("AMD: corporate actions ex 2026-09-15 not checked: ")
                && unchecked[0].ends_with("; what Taji holds on it stays live"),
            "{said:?}"
        );
        assert_eq!(row.as_str(), Some(unchecked[0].as_str()), "the row says it");
    }

    /// A corporate-actions read that never answers holds the day's first
    /// print no longer than [`ACTIONS_WAIT`]: framed not checked once, the
    /// stop fires, and the next print does not wait again.
    #[tokio::test(start_paused = true)]
    async fn a_hung_corporate_actions_read_never_holds_a_stop_past_its_wait() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        held_over_a_hundred(&root).await;
        let exits = root.exits();
        *exits.actions_gate.lock().unwrap() = Some(Arc::new(tokio::sync::Semaphore::new(0)));
        let mut heard = exits.subscribe();

        let arrived = tokio::time::Instant::now();
        let first = amd_print(taji_alpaca::provider(), 89.0, MINUTE);
        let sends = exits.on_tick(&amd_key(), first).await;
        let (waited, bound) = (arrived.elapsed(), ACTIONS_WAIT + Duration::from_secs(1));
        assert!(waited < bound, "the print waited {waited:?}");
        for send in sends {
            send.await.expect("the send ran");
        }
        the_exit(&root, "SIM").await;
        let arrived = tokio::time::Instant::now();
        let next = amd_print(taji_alpaca::provider(), 88.0, MINUTE + 1);
        exits.on_tick(&amd_key(), next).await;
        let waited = arrived.elapsed();
        assert!(
            waited < Duration::from_millis(500),
            "the next waited {waited:?}"
        );
        let said = notices(&mut heard);
        let unchecked: Vec<&String> = (said.iter()).filter(|s| s.contains(UNCHECKED)).collect();
        assert_eq!(unchecked.len(), 1, "framed once: {said:?}");
        assert!(unchecked[0].contains("no answer in 2s"), "{said:?}");
    }

    /// A feed that lapses right after its open, as a subscription the vendor
    /// refuses does, is reopened after [`FIRST_WAIT`] doubling, never at
    /// once; one that delivered a print since its open is reopened at once.
    #[tokio::test(start_paused = true)]
    async fn a_lapse_with_nothing_delivered_backs_off_until_a_print() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        let mut amd = upstream(&slot).await;
        let mut waits = Vec::new();
        for delivered in [false, false, false, true] {
            if delivered {
                (amd.send(amd_tick(
                    taji_alpaca::provider(),
                    100.0,
                    live_second(),
                    None,
                )))
                .unwrap();
            }
            *slot.lock().unwrap() = None;
            amd.send(crate::hub::TickEvent::Lapsed("405 symbol limit".into()))
                .unwrap();
            let lapsed = tokio::time::Instant::now();
            amd = upstream(&slot).await;
            waits.push(lapsed.elapsed().as_millis() / 10 * 10);
        }
        assert!(
            waits[0] >= 250 && waits[1] >= 500 && waits[2] >= 1_000 && waits[3] < 250,
            "{waits:?}"
        );
    }

    /// A panic in an exit stream's task halts trading rather than ending
    /// the held exits with nothing said.
    #[tokio::test]
    async fn a_panicking_exit_stream_task_halts_trading() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        let amd = upstream(&slot).await;
        exits
            .panics
            .store(true, std::sync::atomic::Ordering::SeqCst);
        (amd.send(amd_tick(
            taji_alpaca::provider(),
            100.0,
            live_second(),
            None,
        )))
        .unwrap();

        settle("trading is halted", || {
            root.read_model()
                .halt(&stadium::halt::HaltScope::Global)
                .is_halted()
        })
        .await;
        let (_, taxonomy) = (root.read_model().halt(&stadium::halt::HaltScope::Global))
            .blocking
            .expect("a global halt");
        assert_eq!(taxonomy, stadium::halt::HaltTaxonomy::VenueRelayStopped);
    }

    /// A delayed print lapses its stream and fires nothing, AMD's own under
    /// its stop or SPX's under a stop on it; the first live print through
    /// after the reopen does.
    #[tokio::test]
    async fn a_delayed_print_lapses_and_the_first_live_print_through_fires() {
        let alpaca = taji_alpaca::provider();
        for (stream, level, delayed, live) in [
            (
                "equity:AMD trades",
                stop(95),
                amd_tick(alpaca, 94.0, MINUTE, Some(true)),
                amd_tick(alpaca, 94.5, MINUTE + 2, Some(false)),
            ),
            (
                "index:$SPX quotes",
                le_tick(5800),
                spx_print(5790, MINUTE, Some(true)),
                spx_print(5795, MINUTE + 2, Some(false)),
            ),
        ] {
            eprintln!("case: {stream}");
            let dir = tempfile::tempdir().unwrap();
            let (root, slot) = if level.on.is_some() {
                let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
                hold_shares(&root, "SIM", 1).await;
                (root, slot)
            } else {
                let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
                hold_shares(&root, "SIM", 1).await;
                let slot = root.hub().serve_ticks();
                (root, slot)
            };
            let exits = root.exits();
            *slot.lock().unwrap() = None;
            (exits.hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human)))
                .expect("the stream opens");
            held_since(exits, "AMD", MINUTE - 60);
            let opened = upstream(&slot).await;
            let mut heard = exits.subscribe();

            *slot.lock().unwrap() = None;
            opened.send(delayed).unwrap();
            let reopened = upstream(&slot).await;
            assert!(
                exits_sent(&root, "SIM").is_empty(),
                "{stream}: a delayed print judges nothing"
            );
            let said = failures(&mut heard);
            assert!(
                said.iter()
                    .any(|f| f.contains(&format!("feed for {stream} lapsed"))),
                "{stream}: the lapse is framed: {said:?}"
            );

            reopened.send(live).unwrap();
            the_exit(&root, "SIM").await;
        }
    }

    #[tokio::test]
    async fn two_accounts_and_owners_share_one_stream() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM", "SIM0000"], &vendor).await;
        let exits = root.exits();
        let seat = OrderSource::Seat("d/s".into());
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        exits
            .hold("SIM0000", "AMD", vec![stop(90)], Bind::Fresh(seat.clone()))
            .expect("the same stream");
        assert_eq!(
            exits.streams().keys().cloned().collect::<Vec<_>>(),
            [amd_key()],
            "one stream: AMD's prints"
        );
        assert!(vendor.asked().is_empty(), "no 1m bars");
        let node = exits.node()["rows"].clone();
        assert_eq!(node[0]["symbol"], "AMD", "{node}");
        assert_eq!(node[0]["feed"], Value::Null, "{node}");
        assert_eq!(node[0]["owners"][0]["account"], "SIM", "{node}");
        assert_eq!(node[0]["owners"][0]["owner"], "human", "{node}");
        assert_eq!(node[0]["owners"][1]["owner"], "seat:d/s", "{node}");
        assert_eq!(
            node[0]["owners"][1]["legs"][0],
            json!({"tranche": "run", "leg": "stop", "side": "Sell", "qty": "1",
                   "level": "90", "direction": "at_or_below", "on": null, "suspended": null,
                   "feed": {"product": "trades", "provider": "alpaca", "state": "opening",
                            "reason": null, "last_utc": null}}),
            "{node}"
        );

        exits.release("SIM", &OrderSource::Human, "AMD");
        assert_eq!(exits.held("SIM0000", "AMD").len(), 1);
        assert_eq!(exits.streams().len(), 1, "the other owner keeps the stream");

        exits.release("SIM0000", &seat, "AMD");
        assert!(exits.streams().is_empty(), "the stream dropped");
    }

    /// A held stop whose close the venue refuses is held again, live: the
    /// next print through it sends its close again; refused twice, it is
    /// suspended with the venue's reason, and a third print sends nothing.
    #[tokio::test]
    async fn a_refused_close_is_held_again_once_then_suspended() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::Exit);
        let root = TradingRoot::boot_with(
            &config(dir.path(), &["SIM"], hub_over(vendor)),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(crate::journal::NotifyingJournal::in_memory()),
        )
        .await
        .expect("the double boots");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();
        let stopped = vec![(OrderSource::Human, vec![stop(95)])];

        print(exits, 94.0, MINUTE).await;
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|s| s.contains("on SIM for human did not fire: ")
                    && s.ends_with("; still watching")),
            "{said:?}"
        );
        assert_eq!(exits.held("SIM", "AMD"), stopped, "held again");
        assert!(suspended(exits).is_empty(), "held again live");

        print(exits, 94.0, MINUTE + 60).await;
        let why = (exits.suspension("SIM", "AMD", "run", Leg::Stop)).expect("refused twice");
        assert!(
            why.starts_with("the venue refused the close twice: ")
                && why.ends_with("; move or close it"),
            "{why}"
        );
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|s| s.starts_with("flagged: ") && s.ends_with(&why)),
            "{said:?}"
        );

        print(exits, 94.0, MINUTE + 2 * 60).await;
        drained(&root, "SIM").await;
        assert_eq!(failures(&mut heard), Vec::<String>::new(), "a third close");
        assert_eq!(exits.held("SIM", "AMD"), stopped);
        assert_eq!(exits_sent(&root, "SIM").len(), 2, "two closes sent");
    }

    /// A stop whose close never reached the venue (a 429, never written to the
    /// socket, Taji's own halt) stays live, said once: asked again by a print
    /// in a later second, no sooner than 5 s once the reason repeats, and sent
    /// by the first print past the cause.
    #[tokio::test]
    async fn a_close_that_never_reached_the_venue_is_asked_again_live() {
        use stadium::halt::{HaltScope, HaltTaxonomy};
        // What the POST meets, the wait it names counting down; none: a halt.
        type Met = Option<fn(u64) -> BrokerageError>;
        let cases: [(&str, Met); 3] = [
            (
                "rate limited",
                Some(|ask| BrokerageError::RateLimited {
                    retry_after_ms: 9_000 - 1_000 * ask,
                }),
            ),
            (
                "never written",
                Some(|_| BrokerageError::NotSent("connection refused".into())),
            ),
            ("Taji's own halt, then resumed", None),
        ];
        for (case, met) in cases {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let (gate, ops) = crate::arms::Refusing::gated(crate::arms::Refuses::Nothing);
            let root = double_root_over(dir.path(), ops).await;
            hold_shares(&root, "SIM", 100).await;
            let exits = root.exits();
            let level = SupervisedLevel {
                qty: Decimal::ONE_HUNDRED,
                ..stop(95)
            };
            (exits.hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human)))
                .expect("the feed opens");
            held_since(exits, "AMD", MINUTE - 60);
            let mut heard = exits.subscribe();
            let refusals = async || {
                let events = root.journal().events_since("SIM", None).await;
                (events.unwrap().iter())
                    .filter(|e| matches!(e.kind, EventKind::IntentRejected { .. }))
                    .count()
            };

            if met.is_none() {
                (root.halts())
                    .halt(HaltScope::Global, HaltTaxonomy::JournalUnavailable, "full")
                    .await;
            }
            for (after, asks) in [(0, 1), (0, 1), (1, 2), (2, 2), (5, 2), (6, 3)] {
                *gate.next_place.lock().unwrap() = met.map(|err| (false, err(after)));
                print(exits, 94.0, MINUTE + i64::try_from(after).unwrap()).await;
                assert_eq!(refusals().await, asks, "asks by {after} s");
            }
            let said = failures(&mut heard);
            assert!(
                matches!(&said[..], [one] if one.contains(" did not fire: ") && one.ends_with("; still watching")),
                "{said:?}"
            );

            *gate.next_place.lock().unwrap() = None;
            if met.is_none() {
                // The person's own Resume: nothing else lifts a global halt.
                let shown = (root.halts()).halt_reason(&HaltScope::Global);
                (root.resume(&shown.expect("halted")).await).expect("resumed");
            }
            print(exits, 93.0, MINUTE + 60).await;
            drained(&root, "SIM").await;
            assert_eq!(exits.suspension("SIM", "AMD", "run", Leg::Stop), None);
            assert_eq!(net(&root, "SIM"), Decimal::ZERO, "sold whole");
        }
    }

    /// A held stop whose close may have reached the venue, its answer lost:
    /// nothing more of its account's fires on the symbol until the venue's
    /// orders say; lost, the stop is held again, live.
    #[tokio::test]
    async fn an_unconfirmed_close_parks_its_account_until_the_venue_says() {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::LostExit);
        let journal = Arc::new(crate::journal::NotifyingJournal::in_memory());
        let root = TradingRoot::boot_with(
            &config(dir.path(), &["SIM"], hub_over(vendor)),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .expect("the double boots");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let other = SupervisedLevel {
            tranche_id: "t2".into(),
            ..stop(94)
        };
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), other.clone()],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();

        print(exits, 94.5, MINUTE).await;
        root.read_model().refresh_all().await.expect("refolds");
        let [close] = &exits_sent(&root, "SIM")[..] else {
            panic!("one close: {:?}", exits_sent(&root, "SIM"));
        };
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|s| s.contains(&format!("its close {} is not confirmed", close.intent_id))),
            "{said:?}"
        );
        print(exits, 93.5, MINUTE + 60).await;
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![other.clone()])],
            "nothing fires while it is out"
        );

        // Reconcile finds no row to adopt.
        journal
            .append_money(&[NewEvent::new(
                "SIM",
                taji_types::clock::now(),
                EventKind::OrderTerminated {
                    intent_id: close.intent_id,
                    order_id: close.intent_id.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: None,
                },
            )])
            .await
            .expect("the journal takes it");
        settle("held again, nothing out", || {
            exits.parked().is_empty()
                && exits.held("SIM", "AMD")
                    == vec![(OrderSource::Human, vec![other.clone(), stop(95)])]
        })
        .await;
        assert!(suspended(exits).is_empty(), "held again live");
    }

    /// SIM holding one AMD under a human stop at 95 whose close, sent at a
    /// cross, reconcile lost, the stop held again: the root and that close.
    async fn a_lost_close_held_again() -> (tempfile::TempDir, Arc<TradingRoot>, Uuid) {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::LostExit);
        let journal = Arc::new(crate::journal::NotifyingJournal::in_memory());
        let root = TradingRoot::boot_with(
            &config(dir.path(), &["SIM"], hub_over(vendor)),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .expect("the double boots");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        print(exits, 94.5, MINUTE).await;
        root.read_model().refresh_all().await.expect("refolds");
        let [close] = &exits_sent(&root, "SIM")[..] else {
            panic!("one close: {:?}", exits_sent(&root, "SIM"));
        };
        journal
            .append_money(&[NewEvent::new(
                "SIM",
                taji_types::clock::now(),
                EventKind::OrderTerminated {
                    intent_id: close.intent_id,
                    order_id: close.intent_id.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: None,
                },
            )])
            .await
            .expect("the journal takes it");
        let stopped = vec![(OrderSource::Human, vec![stop(95)])];
        settle("held again, nothing out", || {
            exits.parked().is_empty() && exits.held("SIM", "AMD") == stopped
        })
        .await;
        let close = close.intent_id;
        (dir, root, close)
    }

    /// A stop held again after its close was lost, crossed again while only
    /// that close, which the venue may still fill, covers the position, is
    /// held suspended naming it, or the break opened beside it, never dropped,
    /// and nothing more is sent.
    #[tokio::test]
    async fn a_lost_close_suspends_its_tranche_and_never_drops_it() {
        for breaks in [false, true] {
            eprintln!("case: a break opened beside it: {breaks}");
            let (_dir, root, close) = a_lost_close_held_again().await;
            let exits = root.exits();
            let stopped = vec![(OrderSource::Human, vec![stop(95)])];
            let named = match breaks {
                false => format!("close {close} was lost"),
                true => format!("break {} is open", open_break(&root).await),
            };
            let mut heard = exits.subscribe();

            print(exits, 94.0, MINUTE + 60).await;
            assert_eq!(exits.held("SIM", "AMD"), stopped, "never dropped");
            let why = exits
                .suspension("SIM", "AMD", "run", Leg::Stop)
                .expect("suspended");
            root.read_model().refresh_all().await.expect("refolds");
            assert_eq!(exits_sent(&root, "SIM").len(), 1, "nothing more sent");
            assert!(why.contains(&named), "{why}");
            let said = failures(&mut heard);
            assert!(
                said.iter()
                    .any(|s| s.starts_with("flagged: ") && s.contains(&why)),
                "{said:?}"
            );
        }
    }

    /// A held stop's close that a venue listing every placed
    /// ref never listed ends not placed (reconcile's `Rejected`): its stop is held
    /// again, and crossed again it sends a fresh close, never suspended over
    /// an order that holds nothing.
    #[tokio::test]
    async fn a_stop_whose_close_was_not_placed_fires_again() {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::LostExit);
        let journal = Arc::new(crate::journal::NotifyingJournal::in_memory());
        let root = TradingRoot::boot_with(
            &config(dir.path(), &["SIM"], hub_over(FakeStream::new())),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .expect("the double boots");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();
        print(exits, 94.5, MINUTE).await;
        root.read_model().refresh_all().await.expect("refolds");
        let [close] = &exits_sent(&root, "SIM")[..] else {
            panic!("one close: {:?}", exits_sent(&root, "SIM"));
        };
        journal
            .append_money(&[NewEvent::new(
                "SIM",
                taji_types::clock::now(),
                EventKind::OrderTerminated {
                    intent_id: close.intent_id,
                    order_id: close.intent_id.to_string(),
                    state: TerminalState::Rejected,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: Some("not placed: sim has no such order".into()),
                },
            )])
            .await
            .expect("the journal takes it");
        let stopped = vec![(OrderSource::Human, vec![stop(95)])];
        settle("held again, nothing out", || {
            exits.parked().is_empty() && exits.held("SIM", "AMD") == stopped
        })
        .await;
        let said = failures(&mut heard);
        assert!(
            said.iter().any(|s| s.ends_with(&format!(
                "its close {} ended not placed; still watching",
                close.intent_id
            ))),
            "{said:?}"
        );

        print(exits, 94.0, MINUTE + 60).await;
        root.read_model().refresh_all().await.expect("refolds");
        assert_eq!(exits_sent(&root, "SIM").len(), 2, "a fresh close");
        assert!(suspended(exits).is_empty(), "never suspended");
    }

    /// A relaunch while a held stop's close is unconfirmed holds its tranche
    /// again, the stop suspended naming that close: the position is never
    /// left with no level and no close the venue works.
    #[tokio::test]
    async fn an_unconfirmed_close_at_relaunch_holds_its_tranche_suspended() {
        async fn launch(
            dir: &Path,
            ops: &Arc<dyn taji_brokerage::traits::ExecutionOps>,
        ) -> Arc<TradingRoot> {
            let config = config(dir, &["SIM"], hub_over(FakeStream::new()));
            let paths = BTreeMap::from([("SIM".to_string(), config.journal_path("SIM"))]);
            let journal = crate::journal::NotifyingJournal::on_disk(&paths, &BTreeMap::new())
                .await
                .0;
            TradingRoot::boot_with(
                &config,
                BTreeMap::from([("SIM".to_string(), ops.clone())]),
                BTreeMap::new(),
                BTreeMap::new(),
                Arc::new(journal),
            )
            .await
            .expect("the double boots")
        }

        let dir = tempfile::tempdir().unwrap();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::LostExit);
        let first = launch(dir.path(), &ops).await;
        hold_shares(&first, "SIM", 1).await;
        first
            .exits()
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(first.exits(), "AMD", MINUTE - 60);
        print(first.exits(), 94.5, MINUTE).await;
        first.read_model().refresh_all().await.expect("refolds");
        let [close] = &exits_sent(&first, "SIM")[..] else {
            panic!("one close: {:?}", exits_sent(&first, "SIM"));
        };
        let close = close.intent_id;
        assert!(!first.exits().parked().is_empty(), "its close is out");
        // The crash: nothing more of the first run is written.
        first.exits().quiesce();
        drop(first);

        let second = launch(dir.path(), &ops).await;
        second.read_model().refresh_all().await.expect("refolds");
        let view = second.read_model().account("SIM").expect("a book");
        let closing = Closing::of(view.orders.get(&close));
        assert!(
            matches!(closing, Closing::Out | Closing::Lost),
            "{closing:?}"
        );
        assert!(
            (second.read_model().book("SIM").iter())
                .any(|row| row.symbol() == "AMD" && row.net == Decimal::ONE),
            "the position is still held"
        );
        assert_eq!(
            second.exits().held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])],
            "held again"
        );
        let why = second
            .exits()
            .suspension("SIM", "AMD", "run", Leg::Stop)
            .expect("suspended");
        assert!(
            why.contains(&format!("its close {close} was not confirmed")),
            "{why}"
        );
    }

    /// An unconfirmed close's tranche, saved suspended while it is out,
    /// leaves `exits.json` once the venue's orders say it filled.
    #[tokio::test]
    async fn an_unconfirmed_close_once_filled_is_saved_no_more() {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let (_, ops) = crate::arms::Refusing::arm(crate::arms::Refuses::LostExit);
        let journal = Arc::new(crate::journal::NotifyingJournal::in_memory());
        let root = TradingRoot::boot_with(
            &config(dir.path(), &["SIM"], hub_over(FakeStream::new())),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .expect("the double boots");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        print(exits, 94.5, MINUTE).await;
        root.read_model().refresh_all().await.expect("refolds");
        let [close] = &exits_sent(&root, "SIM")[..] else {
            panic!("one close: {:?}", exits_sent(&root, "SIM"));
        };
        assert!(
            exits_file(dir.path())["AMD"]["SIM|human"]["levels"][0]["suspended"].is_string(),
            "{}",
            exits_file(dir.path())
        );

        journal
            .append_money(&[NewEvent::new(
                "SIM",
                taji_types::clock::now(),
                EventKind::OrderTerminated {
                    intent_id: close.intent_id,
                    order_id: close.intent_id.to_string(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            )])
            .await
            .expect("the journal takes it");
        settle("nothing out", || exits.parked().is_empty()).await;
        assert!(exits.held("SIM", "AMD").is_empty());
        assert_eq!(exits_file(dir.path()).get("AMD"), None);
    }

    /// A level held again while its account's close is out keeps the second
    /// it was first held: a print through it stamped before the re-hold fires.
    #[tokio::test]
    async fn a_level_held_again_while_parked_keeps_when_it_was_held() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let close = exits.clearances().close("SIM", "AMD", Side::Sell);
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("held again");
        drop(close);

        print(exits, 94.0, MINUTE).await;
        assert_eq!(exits_sent(&root, "SIM").len(), 1, "{:?}", watched(exits));
    }

    #[tokio::test]
    async fn held_levels_survive_a_reboot() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM", "SIM0000"], &vendor).await;
        first
            .exits()
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        first
            .exits()
            .hold(
                "SIM0000",
                "AMD",
                vec![stop(90)],
                Bind::Fresh(OrderSource::Agent("claude".into())),
            )
            .expect("the same feed");
        drop(first);

        let vendor = FakeStream::new();
        let second = root(dir.path(), &["SIM", "SIM0000"], &vendor).await;
        assert_eq!(
            second.exits().held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])]
        );
        assert_eq!(
            second.exits().held("SIM0000", "AMD"),
            vec![(OrderSource::Agent("claude".into()), vec![stop(90)])]
        );
        assert_eq!(
            second.exits().streams().keys().cloned().collect::<Vec<_>>(),
            [amd_key()],
            "one stream for the symbol"
        );
    }

    #[tokio::test]
    async fn a_lapse_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        let mut heard = exits.subscribe();

        exits.lapsed(&amd_key(), "socket closed", "reopening");
        assert!(
            failures(&mut heard)
                .iter()
                .any(|f| f == "feed for equity:AMD trades lapsed: socket closed; reopening"),
            "the lapse is framed"
        );
        let feed = &exits.node()["rows"][0]["owners"][0]["legs"][0]["feed"];
        assert_eq!(feed["state"], "lapsed", "{feed}");
        assert_eq!(feed["reason"], "socket closed", "{feed}");
        assert_eq!(exits.held("SIM", "AMD").len(), 1, "the levels stay held");
    }

    #[tokio::test]
    async fn boot_keeps_an_unbound_accounts_exits() {
        let dir = tempfile::tempdir().unwrap();
        let saved = json!({"AMD": {
            "GONE|human": {"since": 0, "seen": 0, "levels": [saved(stop(95))]},
            "SIM|human": {"since": 0, "seen": 0, "levels": [saved(stop(90))]},
        }});
        std::fs::write(dir.path().join("exits.json"), saved.to_string()).unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;

        assert_eq!(root.exits().held("GONE", "AMD").len(), 1, "still held");
        let file: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("exits.json")).unwrap()).unwrap();
        assert!(
            file["AMD"]["GONE|human"]["levels"].is_array(),
            "still on disk: {file}"
        );
        let said = root.exits().notices();
        assert!(
            said.iter()
                .any(|err| err.contains("on GONE are not worked: the account is not bound")),
            "{said:?}"
        );

        print(root.exits(), 80.0, MINUTE).await;
        assert_eq!(
            root.exits().held("GONE", "AMD").len(),
            1,
            "an unbound account's level is not tripped away"
        );
    }

    /// A print through the last level on a symbol its account holds none of
    /// sends nothing, releases the level and drops its stream at once: no
    /// vendor slot is held for nothing.
    #[tokio::test]
    async fn nothing_held_sends_nothing_and_drops_the_stream() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        assert!(!exits.streams().is_empty(), "its stream is open");
        let mut heard = exits.subscribe();

        print(exits, 94.0, MINUTE).await;
        drained(&root, "SIM").await;

        assert!(exits_sent(&root, "SIM").is_empty(), "no exit sent");
        assert!(exits.streams().is_empty(), "the stream dropped");
        assert!(exits.held("SIM", "AMD").is_empty(), "the level released");
        assert!(
            exits.node()["rows"].as_array().is_some_and(Vec::is_empty),
            "no row left"
        );
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|err| err.starts_with("released: flat: AMD on SIM")),
            "{said:?}"
        );
    }

    /// A print that crosses a level fires it as it arrives: no drain cadence
    /// between the stream and the trip. The clock paused, a trip that waited on
    /// a timer would move it.
    #[tokio::test(start_paused = true)]
    async fn a_print_trips_a_level_without_a_timer() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 3).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits();
        for (round, sells) in (0..3).zip(1..) {
            *slot.lock().unwrap() = None;
            exits
                .hold(
                    "SIM",
                    "AMD",
                    vec![stop(95)],
                    Bind::Fresh(OrderSource::Human),
                )
                .expect("the stream opens");
            held_since(exits, "AMD", MINUTE - 60);
            let amd = upstream(&slot).await;
            let mut heard = exits.subscribe();
            let sent = tokio::time::Instant::now();
            amd.send(amd_tick(
                taji_alpaca::provider(),
                90.0,
                MINUTE + round,
                Some(false),
            ))
            .unwrap();
            while !exits.held("SIM", "AMD").is_empty() {
                // A hang guard, on the paused clock.
                let said = tokio::time::timeout(Duration::from_secs(60), heard.recv()).await;
                assert!(
                    said.is_ok_and(|said| !matches!(
                        said,
                        Err(broadcast::error::RecvError::Closed)
                    )),
                    "round {round}: the exits went quiet"
                );
            }
            assert_eq!(
                sent.elapsed(),
                Duration::ZERO,
                "round {round}: the stop waited on a timer"
            );
            settle(
                &format!("round {round}: the exit reached the account"),
                || exits_sent(&root, "SIM").len() == sells,
            )
            .await;
            settle("the stream dropped", || exits.streams().is_empty()).await;
        }
    }

    /// An SPY sell held until SPX trades below 5000, on an account whose
    /// venue holds no activation rule.
    fn spy_when_spx_below(account: &str) -> HumanOrder {
        HumanOrder {
            hedge_ref: None,
            account: account.to_string(),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: intent::Instrument::Equity {
                    symbol: "SPY".into(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Limit(Decimal::new(400, 0))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: Some(intent::Constraints {
                    activate: vec![intent::Rule::Price(intent::PriceRule {
                        symbol: "SPX".into(),
                        predicate: intent::Predicate::Lt,
                        price: Decimal::new(5000, 0),
                        join: intent::Join::And,
                        trigger: None,
                        judge: None,
                    })],
                    ..intent::Constraints::default()
                }),
                chase: None,
            },
        }
    }

    /// The stream the rule symbol `SPX`'s prints ride.
    fn spx_key() -> StreamKey {
        stream_key(&crate::hub::untyped_item("SPX").unwrap(), Judge::Tick)
    }

    /// A live print of the equity `symbol` at `price`, stamped `at`.
    fn equity_print(symbol: &str, price: f64, at: i64) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: symbol.into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            price: d(price),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    }

    fn update_of(tick: crate::hub::TickEvent) -> Update {
        match tick {
            crate::hub::TickEvent::Trade(t) => Update::Trade(t),
            crate::hub::TickEvent::Quote(q) => Update::Quote(q),
            _ => unreachable!(),
        }
    }

    /// A live print of the rule symbol `SPX` at `price`, stamped `at`, as its
    /// stream's task hands it on.
    async fn rule_print(exits: &Exits, price: f64, at: i64) {
        (exits.judged(&spx_key(), update_of(equity_print("SPX", price, at)))).await;
    }

    /// `hold` with the hold's live probe of `key` answered by `answer`: the
    /// registry's stream made live by it where one is open, else the probe's
    /// own upstream handed it.
    async fn probed<T>(
        root: &TradingRoot,
        key: &StreamKey,
        answer: crate::hub::TickEvent,
        hold: impl std::future::Future<Output = T>,
    ) -> T {
        if root.exits().streams().contains_key(key) {
            root.exits().judged(key, update_of(answer)).await;
            return hold.await;
        }
        let slot = root.hub().serve_ticks();
        let answered = async {
            let _ = upstream(&slot).await.send(answer);
        };
        tokio::join!(hold, answered).0
    }

    /// `order` held by Taji, placed now, its probe of `key` answered by `answer`.
    async fn held_order(
        root: &Arc<TradingRoot>,
        order: HumanOrder,
        key: &StreamKey,
        answer: crate::hub::TickEvent,
    ) -> Uuid {
        let placed = probed(root, key, answer, root.place_working(order.compose()))
            .await
            .expect("the root answers");
        assert!(
            placed.held && matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        placed.intent_id
    }

    /// The SPY orders that reached `account`'s actor.
    fn sent_spy(root: &TradingRoot, account: &str) -> Vec<OrderIntent> {
        sent_in(root, account, "SPY")
    }

    /// The orders in `symbol` that reached `account`'s actor.
    fn sent_in(root: &TradingRoot, account: &str, symbol: &str) -> Vec<OrderIntent> {
        root.read_model()
            .account(account)
            .map(|view| {
                view.orders
                    .values()
                    .filter(|order| order.intent.kind.instrument().id() == symbol)
                    .map(|order| order.intent.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `order` held, good till cancelled, until `symbol` `predicate` `price`
    /// on `judge`.
    fn when(
        mut order: HumanOrder,
        symbol: &str,
        predicate: intent::Predicate,
        price: i64,
        judge: Option<Judge>,
    ) -> HumanOrder {
        let OrderKind::Order {
            tif, constraints, ..
        } = &mut order.kind
        else {
            unreachable!()
        };
        *tif = Tif::Gtc;
        *constraints = Some(intent::Constraints {
            activate: vec![intent::Rule::Price(intent::PriceRule {
                symbol: symbol.into(),
                predicate,
                price: Decimal::new(price, 0),
                join: intent::Join::And,
                trigger: None,
                judge,
            })],
            ..intent::Constraints::default()
        });
        order
    }

    /// An MNQZ26 market buy on `SIM`, its rule [`when`]'s.
    fn mnq_buy() -> HumanOrder {
        let mut order = spy_when_spx_below("SIM");
        order.ref_price = Decimal::new(21_000, 0);
        let OrderKind::Order {
            instrument,
            side,
            entry,
            ..
        } = &mut order.kind
        else {
            unreachable!()
        };
        *instrument = intent::Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        (*side, *entry) = (Side::Buy, Some(intent::Exec::Market));
        order
    }

    /// The stream `symbol`'s `judge` reads.
    fn judged_key(symbol: &str, judge: Judge) -> StreamKey {
        stream_key(&crate::hub::untyped_item(symbol).unwrap(), judge)
    }

    /// A live SPY quote, `bid` by `ask`, stamped `at`.
    fn spy_quote(bid: i64, ask: i64, at: i64) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some(Decimal::new(bid, 0)),
            ask_price: Some(Decimal::new(ask, 0)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed: Some(false),
            halted: None,
            session: None,
        })
    }

    /// Holds [`spy_when_spx_below`] on `account`, placed now, SPX printing 5001.
    async fn held_spy(root: &Arc<TradingRoot>, account: &str) -> Uuid {
        let answer = equity_print("SPX", 5_001.0, now());
        held_order(root, spy_when_spx_below(account), &spx_key(), answer).await
    }

    fn order_row(root: &Arc<TradingRoot>, account: &str, id: Uuid) -> Value {
        crate::model::TradingModel::boot(root, account)
            .read(&format!("trading/{account}/orders/{id}"))
            .unwrap_or_else(|| panic!("no orders/{id}"))
    }

    /// A cancel that lands after the rule passed and before the place sends
    /// is answered and sends nothing.
    #[tokio::test]
    async fn a_cancel_while_an_activation_fires_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let id = held_spy(&root, "SIM").await;
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *root.exits().fire_gate.lock().unwrap() = Some(gate.clone());
        let exits = root.exits().clone();
        let firing = tokio::spawn(async move { rule_print(&exits, 4_999.0, next_open()).await });
        settle("the rule passed", || {
            !root.exits().holds_activation("SIM", id)
        })
        .await;
        assert_eq!(order_row(&root, "SIM", id)["state"], "sending");

        assert_eq!(
            root.cancel_as(&OrderSource::Human, "SIM", id, "cancel")
                .await
                .expect("released"),
            stadium::actor::CancelOutcome::Canceled
        );
        gate.add_permits(1);
        firing.await.unwrap();
        drained(&root, "SIM").await;
        assert!(sent_spy(&root, "SIM").is_empty(), "nothing sent");
        assert_eq!(order_row(&root, "SIM", id)["state"], "cancelled");
    }

    /// An `intent_id` Taji holds, or held until a cancel, is its order's to the
    /// claim: the same order is `Placed` and other legs `Reused`, so a retry
    /// after the cancel holds nothing again, nor after a relaunch, which still
    /// reads it cancelled.
    #[tokio::test]
    async fn a_held_or_cancelled_activations_intent_id_is_claimed_across_a_relaunch() {
        use crate::root::Known;
        let dir = tempfile::tempdir().unwrap();
        let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let id = held_spy(&first, "SIM").await;
        let spy = intent::Instrument::Equity {
            symbol: "SPY".into(),
        };
        let (same, other) = ([(&spy, Side::Sell)], [(&spy, Side::Buy)]);
        let placed = Some(Known::Placed {
            account: "SIM".into(),
        });
        let human = OrderSource::Human;
        for (when, cancel) in [("held", true), ("cancelled", false)] {
            let known = first.claim(id, &human, Some("SIM"), Some(&same)).await;
            assert_eq!(known.err(), placed, "{when}");
            let known = first.claim(id, &human, Some("SIM"), Some(&other)).await;
            assert!(matches!(known.err(), Some(Known::Reused(_))), "{when}");
            if cancel {
                (first.cancel_as(&human, "SIM", id, "cancel"))
                    .await
                    .expect("released");
            }
        }
        drop(first);

        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        assert_eq!(
            root.exits().activation_row("SIM", id).map(|row| row.state),
            Some(ActivationState::Cancelled)
        );
        let known = root.claim(id, &human, Some("SIM"), Some(&same)).await;
        assert_eq!(known.err(), placed, "relaunched");
    }

    /// An ended activation is kept 90 days from its end: a boot drops one
    /// ended 91 days ago and keeps one ended 89 days ago.
    #[tokio::test]
    async fn an_ended_activation_is_kept_ninety_days() {
        let dir = tempfile::tempdir().unwrap();
        let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let (old, young) = (held_spy(&first, "SIM").await, held_spy(&first, "SIM").await);
        for id in [old, young] {
            (first.cancel_as(&OrderSource::Human, "SIM", id, "cancel"))
                .await
                .expect("released");
        }
        drop(first);
        let mut file = exits_file(dir.path());
        let now = taji_types::clock::now().as_second();
        for (id, days) in [(old, 91), (young, 89)] {
            file["ended"][id.to_string()]["ended_utc"] = json!(now - days * 86_400);
        }
        std::fs::write(dir.path().join("exits.json"), file.to_string()).unwrap();

        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        assert!(root.exits().activation(old).is_none(), "pruned");
        assert!(root.exits().activation(young).is_some(), "kept");
        assert!(
            root.exits().notices().is_empty(),
            "{:?}",
            root.exits().notices()
        );
    }

    /// A fired activation whose place may rest at the venue, its answer
    /// ambiguous or lost on the network after the request left, is framed
    /// sent, unconfirmed, and never ended rejected: reconcile reads it.
    #[tokio::test]
    async fn an_ambiguous_or_lost_activation_is_unconfirmed_never_rejected() {
        use crate::arms::{Refuses, Refusing};
        let px = Decimal::new(400, 0);
        let (gate, ambiguous) = Refusing::gated(Refuses::UnconfirmedPlaceAt(px));
        let (_, lost) = Refusing::arm(Refuses::LostPlaceAt(px));
        for (case, gate, ops) in [("ambiguous", Some(gate), ambiguous), ("lost", None, lost)] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = TradingRoot::boot_with(
                &config(dir.path(), &["SIM"], hub_over(FakeStream::new())),
                BTreeMap::from([("SIM".to_string(), ops)]),
                BTreeMap::new(),
                BTreeMap::new(),
                Arc::new(crate::journal::NotifyingJournal::in_memory()),
            )
            .await
            .expect("the double boots");
            let id = held_spy(&root, "SIM").await;
            let mut heard = root.exits().subscribe();
            if let Some(gate) = gate {
                gate.open.add_permits(1);
            }

            rule_print(root.exits(), 4_999.0, next_open()).await;

            assert_ne!(order_row(&root, "SIM", id)["state"], "rejected", "{case}");
            let failed = failures(&mut heard);
            assert!(
                failed.iter().any(|f| f.starts_with(&format!(
                    "held activation {id} on SIM was sent, unconfirmed: "
                ))),
                "{case}: {failed:?}"
            );
            assert!(
                !failed.iter().any(|f| f.contains("did not fire")),
                "{case}: {failed:?}"
            );
        }
    }

    /// A Day activation ends unsent at its session's close, from the wake or
    /// at the next boot: the next morning's print never fires it.
    #[tokio::test]
    async fn a_day_activation_ends_at_the_close_and_at_boot() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM"], &vendor).await;
        let mut heard = first.exits().subscribe();
        let id = held_spy(&first, "SIM").await;
        first.exits().held_at(id, MINUTE - 30);
        settle("the wake ended it", || {
            !first.exits().holds_activation("SIM", id)
        })
        .await;
        // 09:31 ET the next day.
        rule_print(first.exits(), 4_999.0, MINUTE + 86_400).await;
        drained(&first, "SIM").await;
        assert!(sent_spy(&first, "SIM").is_empty(), "never sent");
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|err| err.contains(&format!("{id}")) && err.contains("expired")),
            "{said:?}"
        );
        assert_eq!(order_row(&first, "SIM", id)["state"], "expired");

        let at_boot = held_spy(&first, "SIM").await;
        // Saved backdated, then nothing more runs: no await between.
        first.exits().held_at(at_boot, MINUTE - 30);
        first.exits().quiesce();
        drop(first);
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        assert!(
            !root.exits().holds_activation("SIM", at_boot),
            "dropped at boot"
        );
        assert_eq!(order_row(&root, "SIM", at_boot)["state"], "expired");
        assert!(exits_file(dir.path())["activations"][at_boot.to_string()].is_null());
    }

    /// One wake ends a held activation at its time in force, with no print:
    /// the clock alone moves it.
    #[tokio::test(start_paused = true)]
    async fn an_activation_expires_from_the_wake() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let mut intent = spy_when_spx_below("SIM").compose().intent().clone();
        // On a whole second, as the wake reads it.
        let end =
            jiff::Timestamp::from_second(taji_types::clock::now().as_second() + 3_600).unwrap();
        let OrderKind::Order { tif, .. } = &mut intent.kind else {
            unreachable!()
        };
        *tif = Tif::Gtd(intent::GoodTill::At(end));
        let id = intent.intent_id;
        let answer = equity_print("SPX", 5_001.0, now());
        let hold = root.exits().activate(intent, Track::Ack);
        // On the paused clock each sleep ends once every task is parked. The
        // wake sleeps the whole seconds the wall clock has left to `end` when
        // it arms, which is between these two readings of both clocks.
        let clocks = || (taji_types::clock::now(), tokio::time::Instant::now());
        let before = clocks();
        (probed(&root, &spx_key(), answer, hold).await).expect("held");
        let mut heard = root.exits().subscribe();
        tokio::time::sleep(Duration::from_millis(1)).await;
        let after = clocks();
        assert!(root.exits().holds_activation("SIM", id));

        let to_end = |from: jiff::Timestamp| Duration::try_from(end.duration_since(from)).unwrap();
        tokio::time::sleep_until(before.1 + to_end(after.0) - Duration::from_secs(1)).await;
        assert!(root.exits().holds_activation("SIM", id), "ended early");
        tokio::time::sleep_until(after.1 + to_end(before.0) + Duration::from_secs(1)).await;
        assert!(!root.exits().holds_activation("SIM", id), "still held");
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|err| err.contains(&format!("{id}")) && err.contains("expired")),
            "{said:?}"
        );
    }

    /// Exits open no 1m bars: a hub whose bars are refused still holds a
    /// level and an activation, on their prints.
    #[tokio::test(start_paused = true)]
    async fn exits_open_no_bars_subscription() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        root.hub().learn_refusal(
            taji_alpaca::provider(),
            InstrumentClass::Equity,
            DataProduct::Bars,
            crate::hub::products::Span::Live,
        );
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("held on its prints");
        let id = held_spy(&root, "SIM").await;
        assert!(exits.holds_activation("SIM", id));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            vendor.asked().is_empty(),
            "a bars subscription: {:?}",
            vendor.asked()
        );
        assert!(
            (exits.streams().keys()).all(|(_, product)| *product == DataProduct::Trades),
            "{:?}",
            exits.streams().keys().collect::<Vec<_>>()
        );
    }

    /// Only prints from the hold on are judged: one before it that crossed
    /// before the order existed never fires it.
    #[tokio::test]
    async fn a_print_before_the_hold_never_fires_it() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let id = held_spy(&root, "SIM").await;
        let at = next_open() + 30;
        root.exits().held_at(id, at);
        rule_print(root.exits(), 4_999.0, at - 1).await;
        drained(&root, "SIM").await;
        assert!(sent_spy(&root, "SIM").is_empty(), "a print before the hold");
        assert!(root.exits().holds_activation("SIM", id));

        rule_print(root.exits(), 4_999.0, at).await;
        settle("the hold's own second fires it", || {
            !sent_spy(&root, "SIM").is_empty()
        })
        .await;
    }

    #[tokio::test]
    async fn a_seat_activation_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let err = root
            .place_as(
                OrderSource::Seat("d/s".into()),
                taji_types::ids::mint("intent"),
                spy_when_spx_below("SIM"),
                Track::Ack,
                &Clearance::exempt(),
            )
            .await
            .expect_err("refused");
        assert_eq!(err.to_string(), "SIM does not hold activate for a seat");
        assert!(
            root.exits().node()["rows"]
                .as_array()
                .is_some_and(Vec::is_empty)
        );
    }

    /// The sim holds no activation rule, so Taji holds it: nothing reaches
    /// the venue until an SPX regular-session low below 5000, then the order
    /// goes once, under its own id, without the rule.
    #[tokio::test]
    async fn a_price_rule_no_venue_holds_is_held_by_taji() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let id = held_spy(&root, "SIM").await;
        drained(&root, "SIM").await;
        assert!(sent_spy(&root, "SIM").is_empty(), "held, not sent");
        let model = crate::model::TradingModel::boot(&root, "SIM");
        let orders = model.read("trading/SIM/orders").expect("the orders read");
        let row = orders
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["intent_id"] == json!(id)))
            .unwrap_or_else(|| panic!("no held row: {orders}"));
        assert_eq!(row["state"], "held", "{row}");
        assert_eq!(row["held_by"], "taji", "{row}");
        assert_eq!(
            row["note"],
            "sent when SPX < 5000 on each live print; judged in SPY's session, only while Taji runs"
        );
        assert_eq!(row["suspended"], Value::Null, "{row}");
        // The exits node puts it on its order's symbol, not its rule's, with
        // the feed the rule is judged on.
        let node = root.exits().node()["rows"].clone();
        let rows = node.as_array().expect("rows");
        assert!(rows.iter().all(|row| row["symbol"] != "SPX"), "{node}");
        let on_spy = rows
            .iter()
            .find(|row| row["symbol"] == "SPY")
            .expect("SPY's row");
        let Some([held]) = on_spy["activations"].as_array().map(Vec::as_slice) else {
            panic!("one activation: {on_spy}");
        };
        assert_eq!(held["intent_id"], json!(id), "{held}");
        assert_eq!(held["suspended"], Value::Null, "{held}");
        assert_eq!(held["feed"]["product"], "trades", "{held}");

        rule_print(root.exits(), 5_001.0, next_open()).await;
        // Before the regular session.
        rule_print(root.exits(), 4_999.0, next_open() - 60).await;
        drained(&root, "SIM").await;
        assert!(
            sent_spy(&root, "SIM").is_empty(),
            "5001 is not below 5000, and a pre-market print is not judged"
        );
        let mut heard = root.exits().subscribe();

        rule_print(root.exits(), 4_999.0, next_open() + 1).await;
        settle("the order was sent", || !sent_spy(&root, "SIM").is_empty()).await;
        let sent = sent_spy(&root, "SIM");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].intent_id, id, "under its own id");
        assert_eq!(sent[0].source, OrderSource::Human);
        assert!(
            sent[0].kind.constraints().is_none(),
            "no rule at the venue: {:?}",
            sent[0].kind
        );
        assert!(!root.exits().holds_activation("SIM", id));

        rule_print(root.exits(), 4_990.0, next_open() + 2).await;
        drained(&root, "SIM").await;
        assert_eq!(
            sent_spy(&root, "SIM").len(),
            1,
            "a fired activation never refires"
        );
        assert_eq!(failures(&mut heard), Vec::<String>::new(), "it was taken");
    }

    /// A held order whose rule passes while a close of its symbol is out stays
    /// held, unflagged, and goes once that close ends.
    #[tokio::test]
    async fn a_held_order_never_fires_while_its_symbol_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_in(&root, "SIM", "SPY", 1).await;
        let id = held_spy(&root, "SIM").await;
        let mut heard = root.exits().subscribe();
        for side in [Side::Sell, Side::Buy] {
            let close = root.exits().clearances().close("SIM", "SPY", side);
            rule_print(root.exits(), 4_999.0, next_open() + 1).await;
            drained(&root, "SIM").await;
            assert!(root.exits().holds_activation("SIM", id), "{side:?}");
            assert!(sent_spy(&root, "SIM").iter().all(|o| o.intent_id != id));
            drop(close);
        }
        assert_eq!(failures(&mut heard), Vec::<String>::new());

        rule_print(root.exits(), 4_999.0, next_open() + 2).await;
        settle("it goes after", || {
            sent_spy(&root, "SIM").iter().any(|o| o.intent_id == id)
        })
        .await;
    }

    /// A close withdraws an order Taji holds for a rule on its symbol, whichever
    /// its price: it ends cancelled, and its rule passing after opens no short.
    #[tokio::test]
    async fn a_close_withdraws_the_held_orders_on_its_symbol() {
        for market in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let vendor = FakeStream::new();
            let root = root(dir.path(), &["SIM"], &vendor).await;
            hold_in(&root, "SIM", "SPY", 1).await;
            let mut order = spy_when_spx_below("SIM");
            if let (OrderKind::Order { entry, .. }, true) = (&mut order.kind, market) {
                *entry = Some(intent::Exec::Market);
            }
            let answer = equity_print("SPX", 5_001.0, now());
            let id = held_order(&root, order, &spx_key(), answer).await;
            let model = crate::model::TradingModel::boot(&root, "SIM");
            model.mark("SPY", Decimal::new(500, 0), taji_types::clock::now());

            let close = taji_types::ids::mint("intent");
            (model.close_position("SPY", false, &crate::model::Actor::Human, close))
                .await
                .expect("it closes");
            settle("the close ended", || root.exits().parked().is_empty()).await;
            assert!(!root.exits().holds_activation("SIM", id), "still held");
            let row = model
                .read(&format!("trading/SIM/orders/{id}"))
                .expect("a row");
            assert_eq!(row["state"], "cancelled", "{row}");
            assert_eq!(row["why"], "a close of SPY withdrew it", "{row}");

            rule_print(root.exits(), 4_999.0, next_open() + 1).await;
            drained(&root, "SIM").await;
            assert!(sent_spy(&root, "SIM").iter().all(|o| o.intent_id != id));
        }
    }

    /// A close the venue refuses puts a held order back as it was, and it
    /// goes when its rule passes.
    #[tokio::test]
    async fn a_refused_close_puts_the_held_orders_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = double_root(dir.path(), crate::arms::Refuses::MarketSell).await;
        hold_in(&root, "SIM", "SPY", 1).await;
        let id = held_spy(&root, "SIM").await;
        let model = crate::model::TradingModel::boot(&root, "SIM");
        model.mark("SPY", Decimal::new(500, 0), taji_types::clock::now());
        let close = taji_types::ids::mint("intent");
        (model.close_position("SPY", false, &crate::model::Actor::Human, close))
            .await
            .expect_err("the venue refuses the close");
        let row = order_row(&root, "SIM", id);
        assert_eq!(
            (&row["state"], &row["suspended"]),
            (&json!("held"), &Value::Null)
        );

        rule_print(root.exits(), 4_999.0, next_open() + 1).await;
        settle("it goes after", || {
            sent_spy(&root, "SIM").iter().any(|o| o.intent_id == id)
        })
        .await;
    }

    /// What a close filled in part left is less than a held order on its side
    /// trades: that one stays suspended and says so, any other is watched.
    #[tokio::test]
    async fn a_partly_filled_close_never_leaves_a_held_order_to_open_a_position() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        hold_in(&root, "SIM", "SPY", 1).await;
        let id = held_spy(&root, "SIM").await;
        let exits = root.exits();
        let mut heard = exits.subscribe();
        let suspended = || order_row(&root, "SIM", id)["suspended"].clone();
        let half = Decimal::new(5, 1);
        for (over, stays) in [
            (Some((Side::Sell, Decimal::ONE)), false),
            (Some((Side::Buy, half)), false),
            (Some((Side::Sell, half)), true),
        ] {
            let withdrawn = exits.withdraw_activations("SIM", "SPY");
            assert_eq!(
                suspended(),
                "a close of SPY withdrew it; cancel it and place it again"
            );
            exits.put_back_activations("SPY", withdrawn, over);
            assert_eq!(!suspended().is_null(), stays, "{over:?}");
        }
        let said = failures(&mut heard);
        assert!(
            matches!(said.as_slice(), [one] if one.contains("filled in part and left 0.5")),
            "{said:?}"
        );
    }

    /// Taji quits between a close's withdrawal of a held order and the close's
    /// end: the relaunch keeps it suspended, never sent.
    #[tokio::test]
    async fn a_held_order_a_close_withdrew_stays_suspended_at_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let id = held_spy(&first, "SIM").await;
        first.exits().withdraw_activations("SIM", "SPY");
        let root = relaunched(first, &[id], dir.path()).await;
        settle("the stream reopened", || {
            (root.exits().streams()).contains_key(&spx_key())
        })
        .await;
        rule_print(root.exits(), 5_001.0, next_open()).await;
        rule_print(root.exits(), 4_999.0, next_open() + 1).await;
        drained(&root, "SIM").await;
        assert!(sent_spy(&root, "SIM").is_empty(), "sent");
        assert_eq!(
            order_row(&root, "SIM", id)["suspended"],
            "a close of SPY withdrew it; cancel it and place it again"
        );
    }

    /// A relaunch re-holds what Taji held, an unbound account's kept and
    /// never fired; a cancel releases it and nothing fires after.
    #[tokio::test]
    async fn a_held_activation_survives_a_relaunch_and_a_cancel_releases_it() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM", "GONE"], &vendor).await;
        let id = held_spy(&first, "SIM").await;
        let gone = held_spy(&first, "GONE").await;
        // Held now, so the relaunch finds them in force.
        let now = taji_types::clock::now().as_second();
        first.exits().held_at(id, now);
        first.exits().held_at(gone, now);
        drop(first);

        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        assert!(root.exits().holds_activation("SIM", id), "re-held");
        assert!(root.exits().holds_activation("GONE", gone), "kept");
        settle("the stream reopened", || {
            (root.exits().streams()).contains_key(&spx_key())
        })
        .await;

        assert_eq!(
            root.cancel_as(&OrderSource::Seat("d/s".into()), "SIM", id, "cancel")
                .await
                .expect_err("a seat acts through its door")
                .to_string(),
            "refused: a seat acts through the strategy door"
        );
        let by_the_door = root.cancel_seat("d/s", "SIM", id, "cancel").await;
        assert!(
            matches!(&by_the_door, Err(TradingError::Config(why)) if *why == format!("{id} is not d/s's")),
            "{by_the_door:?}"
        );
        assert!(root.exits().holds_activation("SIM", id), "still held");
        assert_eq!(
            root.cancel_as(&OrderSource::Human, "SIM", id, "cancel")
                .await
                .expect("released"),
            stadium::actor::CancelOutcome::Canceled
        );
        assert!(!root.exits().holds_activation("SIM", id));
        rule_print(root.exits(), 4_999.0, next_open()).await;
        drained(&root, "SIM").await;
        assert!(
            sent_spy(&root, "SIM").is_empty(),
            "a released activation never fires"
        );
        assert!(
            root.exits().holds_activation("GONE", gone),
            "an unbound account's activation is not worked"
        );
        let file = exits_file(dir.path());
        assert!(file["activations"][gone.to_string()].is_object(), "{file}");
        assert!(file["activations"][id.to_string()].is_null(), "{file}");
    }

    /// `root`'s activations held now, saved, then nothing more runs; a
    /// relaunch on `dir`.
    async fn relaunched(root: Arc<TradingRoot>, ids: &[Uuid], dir: &Path) -> Arc<TradingRoot> {
        let now = taji_types::clock::now().as_second();
        for id in ids {
            root.exits().held_at(*id, now);
        }
        root.exits().quiesce();
        drop(root);
        self::root(dir, &["SIM"], &FakeStream::new()).await
    }

    /// A rule crossed while Taji was closed: the relaunch's first update past
    /// it suspends the activation, flagged and never sent, still suspended
    /// after a second relaunch until a cancel releases it. A first update
    /// after a relaunch not past it leaves the next one past it to fire, once.
    #[tokio::test]
    async fn a_relaunch_suspends_an_activation_crossed_while_closed() {
        let dir = tempfile::tempdir().unwrap();
        let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let id = held_spy(&first, "SIM").await;
        let second = relaunched(first, &[id], dir.path()).await;
        let mut heard = second.exits().subscribe();
        rule_print(second.exits(), 4_999.0, next_open()).await;
        rule_print(second.exits(), 4_990.0, next_open() + 1).await;
        drained(&second, "SIM").await;
        assert!(sent_spy(&second, "SIM").is_empty(), "crossed while closed");
        assert!(second.exits().holds_activation("SIM", id), "kept");
        let flagged = format!("flagged: held activation {id} on SIM: SPX crossed < 5000 at ");
        let said = failures(&mut heard);
        assert_eq!(
            said.iter().filter(|f| f.starts_with(&flagged)).count(),
            1,
            "{said:?}"
        );
        assert!(
            exits_file(dir.path())["activations"][id.to_string()]["suspended"].is_string(),
            "saved suspended"
        );

        let third = relaunched(second, &[], dir.path()).await;
        rule_print(third.exits(), 4_999.0, next_open() + 2).await;
        drained(&third, "SIM").await;
        assert!(sent_spy(&third, "SIM").is_empty(), "still suspended");
        assert!(third.exits().holds_activation("SIM", id));
        assert_eq!(
            (third
                .cancel_as(&OrderSource::Human, "SIM", id, "cancel")
                .await)
                .expect("released"),
            stadium::actor::CancelOutcome::Canceled
        );
        assert!(!third.exits().holds_activation("SIM", id));

        let dir = tempfile::tempdir().unwrap();
        let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let id = held_spy(&first, "SIM").await;
        let root = relaunched(first, &[id], dir.path()).await;
        rule_print(root.exits(), 5_001.0, next_open()).await;
        rule_print(root.exits(), 4_999.0, next_open() + 1).await;
        settle("the order was sent", || !sent_spy(&root, "SIM").is_empty()).await;
        rule_print(root.exits(), 4_990.0, next_open() + 2).await;
        drained(&root, "SIM").await;
        assert_eq!(sent_spy(&root, "SIM").len(), 1, "sent once");
    }

    /// An MNQ buy held on SPY's quote mid fires on the first quote whose mid
    /// passes, once; a print past the rule is not a quote.
    #[tokio::test]
    async fn an_activation_judges_its_quote_side() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let mid = Judge::Quote(QuoteSide::Mid);
        let key = judged_key("SPY", mid);
        let order = when(mnq_buy(), "SPY", intent::Predicate::Gte, 500, Some(mid));
        let id = held_order(&root, order, &key, spy_quote(498, 499, now())).await;
        root.exits().held_at(id, MINUTE - 60);

        let print = update_of(equity_print("SPY", 510.0, MINUTE));
        root.exits().judged(&key, print).await;
        root.exits()
            .judged(&key, update_of(spy_quote(499, 500, MINUTE)))
            .await;
        drained(&root, "SIM").await;
        assert!(
            sent_in(&root, "SIM", "MNQZ26").is_empty(),
            "a print, a mid of 499.5"
        );

        root.exits()
            .judged(&key, update_of(spy_quote(500, 501, MINUTE + 1)))
            .await;
        settle("the order was sent", || {
            !sent_in(&root, "SIM", "MNQZ26").is_empty()
        })
        .await;
        root.exits()
            .judged(&key, update_of(spy_quote(502, 503, MINUTE + 2)))
            .await;
        drained(&root, "SIM").await;
        let sent = sent_in(&root, "SIM", "MNQZ26");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].intent_id, id);
    }

    /// An activation is judged in its order instrument's session, not its
    /// rule symbol's: an SPY print at 22:00 ET fires an MNQ buy (Globex), the
    /// same hour's QQQ print not an SPY order, a print in Globex's 17:00 ET
    /// halt neither.
    #[tokio::test]
    async fn an_activations_session_is_the_orders() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let (spy_key, qqq_key) = (
            judged_key("SPY", Judge::Tick),
            judged_key("QQQ", Judge::Tick),
        );
        let gte = intent::Predicate::Gte;
        let mnq = when(mnq_buy(), "SPY", gte, 500, None);
        let mnq = held_order(&root, mnq, &spy_key, equity_print("SPY", 499.0, now())).await;
        let spy = when(spy_when_spx_below("SIM"), "QQQ", gte, 400, None);
        let spy = held_order(&root, spy, &qqq_key, equity_print("QQQ", 399.0, now())).await;
        root.exits().held_at(mnq, MINUTE - 60);
        root.exits().held_at(spy, MINUTE - 60);
        let (halt, night) = (MINUTE + 115_140, MINUTE + 131_340);

        let print = |symbol, at| update_of(equity_print(symbol, 501.0, at));
        root.exits().judged(&spy_key, print("SPY", halt)).await;
        root.exits().judged(&qqq_key, print("QQQ", night)).await;
        drained(&root, "SIM").await;
        assert!(
            sent_in(&root, "SIM", "MNQZ26").is_empty(),
            "the Globex halt"
        );
        assert!(
            sent_spy(&root, "SIM").is_empty(),
            "SPY's regular session is closed"
        );

        root.exits().judged(&spy_key, print("SPY", night)).await;
        settle("the MNQ buy was sent", || {
            !sent_in(&root, "SIM", "MNQZ26").is_empty()
        })
        .await;
        assert!(root.exits().holds_activation("SIM", spy));
        assert!(sent_spy(&root, "SIM").is_empty());
    }

    /// A reopen's gap bars that pass a held activation's rule note it, never
    /// send it: the live print after them does not pass.
    #[tokio::test(start_paused = true)]
    async fn a_gap_notes_an_activation_crossed_in_its_bars() {
        let dir = tempfile::tempdir().unwrap();
        let forming = MINUTE;
        let store = crate::hub::store::Store::new(dir.path().join("store"));
        let raw = taji_types::Adjustment::Raw;
        crate::hub::tests::stored_minutes_on(
            &store,
            "AMD",
            &[forming],
            taji_alpaca::provider(),
            raw,
        );
        // The store covers the gap: no vendor is asked.
        let hub = Hub::sourced(
            vec![(
                taji_alpaca::provider(),
                FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
            )],
            crate::hub::tests::alpaca_on("http://127.0.0.1:9"),
            tokio::runtime::Handle::current(),
            store,
        );
        crate::hub::tests::hold_in(&hub, forming);
        let root = TradingRoot::boot(&config(dir.path(), &["SIM"], hub))
            .await
            .expect("the sim arms");
        let order = when(
            spy_when_spx_below("SIM"),
            "AMD",
            intent::Predicate::Lt,
            95,
            None,
        );
        let id = held_order(&root, order, &amd_key(), equity_print("AMD", 100.0, now())).await;
        let exits = root.exits();
        exits.lapsed(&amd_key(), "socket closed", "reopening");
        let mut heard = exits.subscribe();

        reopen(exits, taji_alpaca::provider()).await;
        let said = until_noted(&mut heard).await;
        let note = format!(
            "held activation {id} on SIM: AMD crossed < 95 during a feed gap at {}; not sent, still watching",
            utc(forming)
        );
        assert!(said.contains(&note), "{said:?}");
        drained(&root, "SIM").await;
        assert!(sent_spy(&root, "SIM").is_empty(), "the gap sent it");
        assert!(exits.holds_activation("SIM", id));
    }

    /// An activation is held on a live price its rule does not pass yet: a rule
    /// symbol only a delayed source streams, one with no live price in time, and
    /// one whose live price already passes are refused, nothing held or saved.
    #[tokio::test]
    async fn an_activation_hold_with_no_live_price_or_one_already_past_is_refused() {
        #[derive(PartialEq)]
        enum Spx {
            Delayed,
            Silent,
            Past,
        }
        type Refused = fn(&TradingError) -> bool;
        let rows: [(&str, Spx, Refused); 3] = [
            ("only a delayed source", Spx::Delayed, |err| {
                err.to_string().contains("only a delayed source streams it")
            }),
            (
                "no live price in time",
                Spx::Silent,
                |err| matches!(err, TradingError::NoSource(why) if why == "equity:SPX: no live tick price yet"),
            ),
            ("already past", Spx::Past, |err| {
                err.to_string()
                    .ends_with("SPX tick is 4999, already past the rule < 5000; nothing held")
            }),
        ];
        for (case, spx, refused) in rows {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
            if spx == Spx::Delayed {
                delayed_equities(root.hub());
            }
            let _silent = (spx == Spx::Silent).then(|| root.hub().serve_ticks());
            let intent = spy_when_spx_below("SIM").compose().intent().clone();
            let id = intent.intent_id;
            let hold = root.exits().activate(intent, Track::Ack);
            let held = if spx == Spx::Past {
                let past = equity_print("SPX", 4_999.0, now());
                probed(&root, &spx_key(), past, hold).await
            } else {
                hold.await
            };
            assert!(!root.exits().holds_activation("SIM", id), "{case}");
            let err = held.expect_err(case);
            assert!(refused(&err), "{case}: {err}");
            assert!(root.exits().streams().is_empty(), "{case}");
            assert!(unsaved(dir.path(), id), "{case}");
        }
    }

    /// `exits.json` under `dir` holds no activation `id`.
    fn unsaved(dir: &Path, id: Uuid) -> bool {
        !dir.join("exits.json").exists() || exits_file(dir)["activations"][id.to_string()].is_null()
    }

    /// Two puts' quotes, per contract `(bid, ask)`, dated a minute ahead so
    /// the sim's net bar is never the placement minute: the sim fills off
    /// them ([`quote`] also hands each to the supervisor, netted as the
    /// hub's composed spread stream nets them: one per kernel, each reopen a
    /// fresh one).
    #[derive(Debug, Default)]
    struct Nets(
        std::sync::Mutex<BTreeMap<String, (i64, i64)>>,
        std::sync::Mutex<Option<crate::hub::Composed>>,
    );

    impl Nets {
        fn quote(&self, contract: &str, bid: i64, ask: i64) {
            self.0.lock().unwrap().insert(contract.into(), (bid, ask));
        }

        fn of(&self, legs: &[intent::Leg]) -> Option<NetQuote> {
            let quotes = &*self.0.lock().unwrap();
            let (mut bid, mut ask) = (Decimal::ZERO, Decimal::ZERO);
            for leg in legs {
                let (b, a) = quotes.get(&leg.instrument.id())?;
                let (b, a) = (Decimal::new(*b, 2), Decimal::new(*a, 2));
                match leg.side {
                    Side::Buy => (bid, ask) = (bid + b, ask + a),
                    Side::Sell => (bid, ask) = (bid - a, ask - b),
                }
            }
            let ts = taji_types::clock::now() + jiff::SignedDuration::from_secs(60);
            Some(NetQuote {
                bid,
                ask,
                mid: (bid + ask) / Decimal::TWO,
                ts: Some(ts),
            })
        }
    }

    impl stadium::sim::Marks for Nets {
        fn last(&self, _: &str) -> Option<stadium::sim::Mark> {
            None
        }

        fn net<'a>(
            &'a self,
            legs: &'a [intent::Leg],
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Option<stadium::sim::SpreadMark>> + Send + 'a>,
        > {
            let marked = self.of(legs).map(|net| {
                let quotes = &self.0.lock().unwrap();
                let mids = legs
                    .iter()
                    .map(|l| {
                        let (b, a) = quotes[&l.instrument.id()];
                        Decimal::new(b + a, 2) / Decimal::TWO
                    })
                    .collect();
                (net, mids)
            });
            Box::pin(std::future::ready(marked))
        }
    }

    /// The spread's legs: SPY puts a month past the clock the supervisor
    /// reads, so no run outlives their expiry.
    static SHORT: LazyLock<String> = LazyLock::new(|| put(500));
    static LONG: LazyLock<String> = LazyLock::new(|| put(495));

    /// SPY's `strike` put, OCC, expiring 31 days after today (ET).
    fn put(strike: u32) -> String {
        let expiry = taji_types::clock::now()
            .in_tz("America/New_York")
            .expect("the New York zone loads")
            .date()
            .checked_add(jiff::Span::new().days(31))
            .expect("a date a month out");
        format!("SPY{}P{:08}", expiry.strftime("%y%m%d"), strike * 1000)
    }
    /// A root on the sim row over `journal` whose spreads fill off `nets`,
    /// its actors and chases on `clock`; the sim's book is kept in `dir`, so
    /// a relaunch meets what it held.
    async fn sim_root(
        dir: &Path,
        nets: &Arc<Nets>,
        journal: &Arc<crate::journal::NotifyingJournal>,
        clock: Clock,
    ) -> Arc<TradingRoot> {
        sim_root_over(
            dir,
            nets,
            journal,
            BTreeMap::new(),
            hub_over(FakeStream::new()),
            clock,
        )
        .await
    }

    /// [`sim_root`] over `hub`, whose venue answers reads off `reads`.
    async fn sim_root_over(
        dir: &Path,
        nets: &Arc<Nets>,
        journal: &Arc<crate::journal::NotifyingJournal>,
        reads: BTreeMap<String, Arc<dyn VenueReads>>,
        hub: Arc<Hub>,
        clock: Clock,
    ) -> Arc<TradingRoot> {
        let (_, ops) = crate::arms::sim_arm(Some(nets.clone()), Some(dir.join("sim.json")))
            .expect("the sim arm");
        sim_root_on(dir, nets, journal, ops, reads, hub, clock).await
    }

    /// [`sim_root_over`] on the arm `ops`.
    async fn sim_root_on(
        dir: &Path,
        nets: &Nets,
        journal: &Arc<crate::journal::NotifyingJournal>,
        ops: Arc<dyn ExecutionOps>,
        reads: BTreeMap<String, Arc<dyn VenueReads>>,
        hub: Arc<Hub>,
        clock: Clock,
    ) -> Arc<TradingRoot> {
        reopened(nets);
        let config = TradingConfig {
            reconcile_cadence: Duration::from_millis(50),
            ..config(dir, &["SIM"], hub)
        };
        TradingRoot::boot_clocked(
            &config,
            BTreeMap::from([("SIM".to_string(), ops)]),
            reads,
            BTreeMap::new(),
            journal.clone(),
            clock,
        )
        .await
        .expect("the sim boots")
    }

    /// A [`sim_root`] and a put vertical sold for a 1.20 credit (500 at
    /// 2.00/2.10, 495 at 0.80/0.90) carrying `exits`, filled, both legs'
    /// quotes judged once since.
    async fn credit_vertical(
        dir: &Path,
        nets: &Arc<Nets>,
        journal: &Arc<crate::journal::NotifyingJournal>,
        exits: Vec<Tranche>,
        clock: Clock,
    ) -> (Arc<TradingRoot>, Uuid) {
        let root = sim_root(dir, nets, journal, clock).await;
        let id = sold_vertical(&root, nets, OrderSource::Human, exits).await;
        (root, id)
    }

    /// The vertical of [`credit_vertical`] sold by `source` on `root`,
    /// filled, both legs' quotes judged once since.
    async fn sold_vertical(
        root: &TradingRoot,
        nets: &Nets,
        source: OrderSource,
        exits: Vec<Tranche>,
    ) -> Uuid {
        nets.quote(&SHORT, 200, 210);
        nets.quote(&LONG, 80, 90);
        let id = taji_types::ids::mint("intent");
        let cleared = &Clearance::exempt();
        let placed = (root.place_as(source, id, vertical(exits), Track::Ack, cleared))
            .await
            .expect("the spread places");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        settle("the entry filled", || {
            root.read_model()
                .order("SIM", id)
                .is_some_and(|v| v.terminal.is_some())
        })
        .await;
        quote(root.exits(), nets, &SHORT, 200, 210).await;
        quote(root.exits(), nets, &LONG, 80, 90).await;
        id
    }

    /// The vertical's spread stream opened afresh: no leg quoted yet.
    fn reopened(nets: &Nets) {
        let legs = vertical_legs();
        *nets.1.lock().unwrap() = Some(crate::hub::Composed::new(&legs, taji_alpaca::provider()));
    }

    /// `contract`'s live quote at `bid`/`ask` cents: the sim fills off it and
    /// the supervisor judges the spread stream's event off it as that
    /// stream's task does.
    async fn quote(exits: &Exits, nets: &Nets, contract: &str, bid: i64, ask: i64) {
        sided(exits, nets, contract, Some(bid), Some(ask)).await;
    }

    /// [`quote`] with a side perhaps absent, the sim's then 0.
    async fn sided(exits: &Exits, nets: &Nets, contract: &str, bid: Option<i64>, ask: Option<i64>) {
        nets.quote(contract, bid.unwrap_or(0), ask.unwrap_or(0));
        judge(
            exits,
            composed(nets, contract, bid, ask, taji_types::clock::now()),
        )
        .await;
    }

    /// The spread stream's `event`, judged as that stream's task does.
    async fn judge(exits: &Exits, event: Option<crate::hub::TickEvent>) {
        let key = spread_key(&vertical_legs());
        match event {
            Some(crate::hub::TickEvent::Quote(row)) => exits.judged(&key, Update::Quote(row)).await,
            Some(crate::hub::TickEvent::Shut(why)) => {
                exits.lapsed(&key, &why, "resumes with its next row")
            }
            _ => {}
        }
    }

    /// The spread stream's event off `contract`'s quote in cents, stamped `at`.
    fn composed(
        nets: &Nets,
        contract: &str,
        bid: Option<i64>,
        ask: Option<i64>,
        at: jiff::Timestamp,
    ) -> Option<crate::hub::TickEvent> {
        let now = i64::try_from(at.as_nanosecond()).expect("ns in i64");
        let quote = taji_brokerage::QuoteTick {
            volume: None,
            symbol: contract.into(),
            class: InstrumentClass::Option,
            provider: taji_alpaca::provider(),
            bid_price: bid.map(|bid| Decimal::new(bid, 2)),
            ask_price: ask.map(|ask| Decimal::new(ask, 2)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(now),
            ts_init: now,
            delayed: Some(false),
            halted: None,
            session: None,
        };
        (nets.1.lock().unwrap().as_mut())
            .expect("a sim root")
            .on(Update::Quote(quote))
    }

    /// The vertical's legs: the 500 put sold, the 495 bought, opening.
    fn vertical_legs() -> Vec<intent::Leg> {
        let leg = |contract: &str, side| intent::Leg {
            instrument: intent::Instrument::of_symbol(contract).expect("OCC"),
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        vec![leg(&SHORT, Side::Sell), leg(&LONG, Side::Buy)]
    }

    /// A put vertical on SIM sold for a 1.20 credit carrying `exits`.
    fn vertical(exits: Vec<Tranche>) -> HumanOrder {
        HumanOrder {
            hedge_ref: None,
            account: "SIM".into(),
            kind: OrderKind::Spread {
                legs: vertical_legs(),
                qty: exits.iter().map(|t| t.qty).sum(),
                net: NetPrice::Credit(Decimal::new(120, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits,
            },
            ref_price: Decimal::from(380),
            ref_price_asof: taji_types::clock::now(),
        }
    }

    /// A root on SIM over the double refusing `refuses`.
    async fn double_root(dir: &Path, refuses: crate::arms::Refuses) -> Arc<TradingRoot> {
        double_root_over(dir, crate::arms::Refusing::arm(refuses).1).await
    }

    /// A root on SIM over a double whose every POST's answer waits at the gate.
    async fn slow_root(dir: &Path) -> (Arc<crate::arms::Gate>, Arc<TradingRoot>) {
        let (gate, ops) = crate::arms::Refusing::gated(crate::arms::Refuses::SlowPlace);
        (gate, double_root_over(dir, ops).await)
    }

    async fn double_root_over(dir: &Path, ops: Arc<dyn ExecutionOps>) -> Arc<TradingRoot> {
        TradingRoot::boot_with(
            &config(dir, &["SIM"], hub_over(FakeStream::new())),
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal(),
        )
        .await
        .expect("the double boots")
    }

    /// The order is read while its POST is still out: its exits read
    /// supervised, never a relaunch's note.
    #[tokio::test]
    async fn a_spreads_exits_read_supervised_while_its_submit_is_out() {
        let dir = tempfile::tempdir().unwrap();
        let (_gate, root) = slow_root(dir.path()).await;
        let order = vertical(vec![tranche(None, 240)]).compose();
        let id = order.intent_id();
        let placing = tokio::spawn({
            let root = root.clone();
            async move { root.place_working(order).await }
        });
        settle("the order journaled", || {
            root.read_model().order("SIM", id).is_some()
        })
        .await;
        assert!(!placing.is_finished(), "the POST is still out");
        let rows = root.exits().spread_tranches(id);
        assert_eq!(
            rows.map(|r| (r[0].state, r[0].note.clone())),
            Some((TrancheState::Supervised, None))
        );
        placing.abort();
    }

    #[tokio::test]
    async fn a_refused_spread_leaves_no_supervision() {
        let dir = tempfile::tempdir().unwrap();
        let root = double_root(dir.path(), crate::arms::Refuses::Place).await;
        let placed = root
            .place_working(vertical(vec![tranche(None, 240)]).compose())
            .await
            .expect("the submit answers");
        assert!(
            !matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        assert_eq!(root.exits().spread_tranches(placed.intent_id), None);
        assert!(exits_file(dir.path()).get("spreads").is_none());
    }

    /// A [`sim_root`] over the gated double whose next submit is answered
    /// `AckedUnconfirmed`, the venue taking it when `taken`: the put vertical
    /// of [`credit_vertical`] placed on it, its legs quoted to fill. The root,
    /// the sim, and the spread's id.
    async fn ambiguous_vertical(
        dir: &Path,
        nets: &Arc<Nets>,
        taken: bool,
    ) -> (Arc<TradingRoot>, Arc<stadium::sim::SimBroker>, Uuid) {
        let sim = Arc::new(stadium::sim::SimBroker::with_marks(
            stadium::clock::Clock::Wall,
            nets.clone(),
        ));
        let (gate, ops) =
            crate::arms::Refusing::gated_on(sim.clone(), crate::arms::Refuses::Nothing);
        *gate.next_place.lock().unwrap() = Some((
            taken,
            taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                "timed out after the request left".into(),
            ),
        ));
        reopened(nets);
        let config = TradingConfig {
            reconcile_cadence: Duration::from_millis(50),
            ..config(dir, &["SIM"], hub_over(FakeStream::new()))
        };
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal(),
        )
        .await
        .expect("the double boots");
        nets.quote(&SHORT, 200, 210);
        nets.quote(&LONG, 80, 90);
        let order = vertical(vec![tranche(None, 240)]).compose();
        let id = order.intent_id();
        let err = root
            .place_working(order)
            .await
            .expect_err("its answer was ambiguous");
        assert!(matches!(err, TradingError::AmbiguousSubmit { .. }), "{err}");
        (root, sim, id)
    }

    /// The venue may hold a spread whose submit was answered ambiguously: its
    /// exits stay supervised, on disk too. Where the venue took it, reconcile
    /// adopts it, it fills, and its stop is judged as an accepted spread's.
    #[tokio::test]
    async fn an_ambiguous_spread_keeps_its_exits_supervised_and_judged_once_adopted() {
        for taken in [false, true] {
            eprintln!("case: the venue took it: {taken}");
            let dir = tempfile::tempdir().unwrap();
            let nets = Arc::new(Nets::default());
            let (root, _, id) = ambiguous_vertical(dir.path(), &nets, taken).await;
            let held = row(&root, id);
            assert_eq!((held.state, held.note), (TrancheState::Supervised, None));
            assert!(
                exits_file(dir.path())["spreads"][format!("SIM|{id}")].is_object(),
                "not on disk"
            );
            if !taken {
                continue;
            }
            settle("the entry adopted and filled", || {
                root.read_model()
                    .order("SIM", id)
                    .is_some_and(|v| v.terminal.is_some())
            })
            .await;
            quote(root.exits(), &nets, &SHORT, 200, 210).await;
            quote(root.exits(), &nets, &LONG, 50, 60).await;
            assert_eq!(row(&root, id).state, TrancheState::Supervised);
            quote(root.exits(), &nets, &SHORT, 300, 310).await;
            let close = the_close(&root, id).await;
            assert_closes(
                &close,
                &OrderSource::Human,
                NetPrice::Debit(Decimal::new(260, 2)),
            );
        }
    }

    /// The venue never took it: once reconcile ends the entry lost, the
    /// spread's next row ends its exits unfilled, nothing sent.
    #[tokio::test]
    async fn a_lost_ambiguous_spread_ends_its_exits_unfilled() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        use taji_brokerage::traits::ExecutionOps;
        let (root, sim, id) = ambiguous_vertical(dir.path(), &nets, false).await;
        let journal = root.journal().clone();
        let ops: Arc<dyn stadium::reconcile_ops::ReconcileOps> = Arc::new(
            stadium::reconcile_ops::ReconcileView::new(sim.clone() as Arc<dyn ExecutionOps>),
        );
        let halts = tempfile::tempdir().unwrap();
        let halt = stadium::halt::HaltController::new(
            journal.clone(),
            halts.path().to_path_buf(),
            stadium::clock::Clock::Wall,
        );
        // Past the in-flight window: the first pass sights it lost, the second confirms.
        for secs in [61, 62] {
            let listed = (sim
                .orders_since("tok", "SIM", jiff::Timestamp::UNIX_EPOCH)
                .await)
                .expect("the sim lists");
            stadium::reconcile::reconcile_pass(
                "SIM",
                &journal,
                &ops,
                &listed,
                None,
                "tok",
                taji_brokerage::FillSource::BrokerWire,
                None,
                &mut stadium::reconcile::Lowered::new(),
                taji_types::clock::now() + jiff::SignedDuration::from_secs(secs),
                &halt,
            )
            .await
            .expect("the pass runs");
        }
        settle("the entry ended", || {
            root.read_model()
                .order("SIM", id)
                .is_some_and(|v| v.terminal.is_some())
        })
        .await;
        quote(root.exits(), &nets, &LONG, 80, 90).await;
        quote(root.exits(), &nets, &SHORT, 300, 310).await;
        let ended = row(&root, id);
        assert_eq!(ended.state, TrancheState::Ended, "{ended:?}");
        assert_eq!(ended.note.as_deref(), Some("entry rejected unfilled"));
        assert!(exits_sent(&root, "SIM").is_empty(), "a close was sent");
    }

    /// Both legs of a supervised spread adopted flat with no fill (an OCC
    /// adjustment renames the contracts): the book's change ends the
    /// supervision, framed, with no row of its quotes to wait for.
    #[tokio::test]
    async fn a_spread_adopted_flat_ends_on_the_book_change() {
        use stadium::discrepancy::{Discrepancy, DiscrepancyKind, QuietMark};
        use stadium::event::{AdjustmentBody, EventKind, NewEvent, TerminalSource};
        use stadium::journal::Journal;

        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let (root, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(None, 240)],
            Clock::Wall,
        )
        .await;
        let now = taji_types::clock::now();
        let mut events = Vec::new();
        for (contract, held) in [(&*SHORT, -Decimal::ONE), (&*LONG, Decimal::ONE)] {
            let break_id = taji_types::ids::mint("break");
            let discrepancy = Discrepancy {
                break_id,
                account: "SIM".into(),
                instrument: contract.clone(),
                owner: None,
                kind: DiscrepancyKind::PositionMissing,
                expected: held,
                actual: Decimal::ZERO,
                structure: Vec::new(),
            };
            let quiet = QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            };
            let adopted = EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "adopt".into(),
                adjustment_id: format!("adopt:{break_id}"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: contract.clone(),
                    instrument: intent::Instrument::of_symbol(contract).expect("OCC"),
                    quantity_delta: -held,
                },
            };
            events.push(NewEvent::new(
                "SIM",
                now,
                EventKind::DiscrepancyOpened { discrepancy, quiet },
            ));
            events.push(NewEvent::new("SIM", now, adopted));
        }
        (root.journal().append_money(&events).await).expect("the journal takes it");
        settle("both legs flat", || {
            (root.read_model().book("SIM").iter())
                .filter(|row| [&*SHORT, &*LONG].contains(&&row.symbol().to_string()))
                .all(|row| row.net.is_zero())
        })
        .await;
        let mut heard = root.exits().subscribe();

        root.exits().on_book("SIM");

        let ended = row(&root, id);
        assert_eq!(ended.state, TrancheState::Ended, "{ended:?}");
        assert_eq!(ended.note.as_deref(), Some(RELEASED));
        let said = failures(&mut heard);
        assert!(
            said.contains(&format!(
                "released: flat: spread {id} on SIM: its legs are flat or were closed since"
            )),
            "{said:?}"
        );
    }

    /// Both legs of a supervised spread closed and opened again
    /// outside while Taji was down, before the day the venue's day read
    /// covers: the relaunch reads it back and the supervision ends, nothing
    /// sent.
    #[tokio::test]
    async fn a_spread_closed_outside_while_down_ends_at_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let clock = open_clock();
        let (first, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(None, 240)],
            Clock::Virtual(clock.clone()),
        )
        .await;
        let since = (first.read_model().order_fills("SIM", id).iter())
            .map(|f| f.at)
            .min()
            .expect("the entry filled");
        drop(first);
        clock.advance(3);
        let fill = |contract: &str, side, after: i64, id: &str| taji_brokerage::VenueFill {
            instrument: intent::Instrument::of_symbol(contract).expect("OCC"),
            side,
            qty: Decimal::ONE,
            price: Decimal::ONE,
            at: since + after,
            order_id: format!("outside-{id}"),
            execution_id: id.into(),
        };
        let trip = vec![
            fill(&SHORT, Side::Buy, 1, "a"),
            fill(&LONG, Side::Sell, 1, "b"),
            fill(&SHORT, Side::Sell, 2, "c"),
            fill(&LONG, Side::Buy, 2, "d"),
        ];
        let reads = VenueFills::new(Some(since), Some(trip));
        let second = sim_root_over(
            dir.path(),
            &nets,
            &journal,
            BTreeMap::from([("SIM".to_string(), reads.clone() as Arc<dyn VenueReads>)]),
            hub_over(FakeStream::new()),
            Clock::Virtual(clock),
        )
        .await;
        let mut heard = second.exits().subscribe();
        settle("the read back landed", || {
            !second.exits().reading_back("SIM")
        })
        .await;
        quote(second.exits(), &nets, &SHORT, 200, 210).await;
        quote(second.exits(), &nets, &LONG, 80, 90).await;

        let said = failures(&mut heard);
        assert!(
            said.contains(&format!(
                "released: flat: spread {id} on SIM: its legs are flat or were closed since"
            )),
            "{said:?}"
        );
        assert!(exits_sent(&second, "SIM").is_empty(), "a close was sent");
    }

    fn journal() -> Arc<crate::journal::NotifyingJournal> {
        Arc::new(crate::journal::NotifyingJournal::in_memory())
    }

    fn tranche(take: Option<i64>, stop: i64) -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: take.map(|px| Decimal::new(px, 2)),
            stop: intent::Stop {
                price: Decimal::new(stop, 2),
                limit: None,
                adjust: None,
            },
            oca: intent::OcaMode::default(),
        }
    }

    fn row(root: &TradingRoot, id: Uuid) -> SpreadTranche {
        root.exits().spread_tranches(id).expect("supervised")[0].clone()
    }

    /// The reversed spread the tranche sent, once the read model has it.
    async fn the_close(root: &TradingRoot, id: Uuid) -> OrderIntent {
        settle("the tranche sent", || {
            row(root, id).state == TrancheState::Sent
        })
        .await;
        let sent = row(root, id).sent.expect("an id");
        root.read_model()
            .order("SIM", sent)
            .expect("journaled")
            .intent
    }

    /// The reversed legs, each closing, at `natural`, as `owner`'s exit.
    fn assert_closes(close: &OrderIntent, owner: &OrderSource, natural: NetPrice) {
        assert_eq!(close.source, OrderSource::Exit(Box::new(owner.clone())));
        let OrderKind::Spread { legs, net, .. } = &close.kind else {
            panic!("a spread: {close:?}");
        };
        let sides: Vec<_> = legs
            .iter()
            .map(|l| (l.instrument.id(), l.side, l.effect))
            .collect();
        let close_effect = Some(PositionIntentEffect::Close);
        assert_eq!(
            sides,
            vec![
                (SHORT.to_string(), Side::Buy, close_effect),
                (LONG.to_string(), Side::Sell, close_effect),
            ]
        );
        assert_eq!(*net, natural);
    }

    /// A 1.20 credit stopped at twice it: the quote moving its net mid past
    /// an exit sends the reversed spread at its natural, once. On a reopened
    /// stream a leg bidding nothing counts a 0.00 bid; one asking nothing
    /// leaves no net to judge, and the tranche's note names it.
    #[tokio::test]
    async fn a_spread_closes_once_at_the_natural_of_the_quote_its_net_crosses() {
        let debit = |cents| NetPrice::Debit(Decimal::new(cents, 2));
        // The quotes before the short leg's that crosses, the net mid they
        // leave; then the close's natural and net mid, or the note.
        for (case, take, afresh, before, held_mid, (bid, ask), want) in [
            (
                "a stop",
                None,
                false,
                vec![
                    (&*SHORT, Some(280), Some(290)),
                    (&*LONG, Some(50), Some(60)),
                ],
                Some(-230),
                (300, 310),
                Ok((debit(260), -250)),
            ),
            (
                "a take",
                Some(60),
                false,
                vec![(&*LONG, Some(10), Some(20))],
                Some(-190),
                (70, 80),
                Ok((debit(70), -60)),
            ),
            (
                "a take whose close is paid",
                Some(60),
                false,
                vec![(&*LONG, Some(30), Some(40))],
                Some(-170),
                (10, 20),
                Ok((NetPrice::Credit(Decimal::new(10, 2)), 20)),
            ),
            (
                "a leg bidding nothing",
                None,
                true,
                vec![(&*LONG, None, Some(60))],
                None,
                (300, 310),
                Ok((debit(310), -275)),
            ),
            (
                "a leg asking nothing",
                None,
                true,
                vec![(&*LONG, Some(50), None)],
                None,
                (300, 310),
                Err(format!("no net quote: {}: no ask", *LONG)),
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let nets = Arc::new(Nets::default());
            let tranches = vec![tranche(take, 240)];
            let (root, id) =
                credit_vertical(dir.path(), &nets, &journal(), tranches, Clock::Wall).await;
            let exits = root.exits();
            if afresh {
                reopened(&nets);
            }
            for (leg, bid, ask) in before {
                sided(exits, &nets, leg, bid, ask).await;
            }
            let held = row(&root, id);
            assert_eq!(held.state, TrancheState::Supervised, "{held:?}");
            if let Some(mid) = held_mid {
                assert_eq!(held.net.map(|n| n.mid), Some(Decimal::new(mid, 2)));
            }
            assert!(exits_sent(&root, "SIM").is_empty(), "short of its exits");

            quote(exits, &nets, &SHORT, bid, ask).await;
            match want {
                Ok((natural, mid)) => {
                    let close = the_close(&root, id).await;
                    assert_closes(&close, &OrderSource::Human, natural);
                    let net = row(&root, id).net;
                    assert_eq!(net.map(|n| n.mid), Some(Decimal::new(mid, 2)));
                    quote(exits, &nets, &LONG, 40, 50).await;
                    assert_eq!(exits_sent(&root, "SIM").len(), 1, "sent once");
                }
                Err(note) => {
                    let noted = row(&root, id);
                    assert_eq!(noted.state, TrancheState::Supervised, "{noted:?}");
                    assert_eq!(noted.note, Some(note));
                    assert!(
                        exits_sent(&root, "SIM").is_empty(),
                        "judged with a leg unpriced"
                    );
                }
            }
        }
    }

    /// A [`sim_root`] over [`PartFills`] on the gated double, and a vertical
    /// sold on it carrying `exits`, the long leg quoted 0.50 by 0.60.
    struct Watched {
        dir: tempfile::TempDir,
        nets: Arc<Nets>,
        journal: Arc<crate::journal::NotifyingJournal>,
        gate: Arc<crate::arms::Gate>,
        venue: Arc<PartFills>,
        root: Arc<TradingRoot>,
        id: Uuid,
        /// What its rows are dated from.
        from: jiff::Timestamp,
    }

    impl Watched {
        async fn new(refuses: crate::arms::Refuses, exits: Vec<Tranche>) -> Self {
            let (dir, nets, journal) = (tempfile::tempdir().unwrap(), Arc::default(), journal());
            let sim = stadium::sim::SimBroker::with_marks(Clock::Wall, Arc::clone(&nets) as _);
            let (gate, ops) = crate::arms::Refusing::gated_on(Arc::new(sim), refuses);
            let venue = PartFills::over(ops);
            let root = Self::launch(dir.path(), &nets, &journal, &venue).await;
            let id = sold_vertical(&root, &nets, OrderSource::Human, exits).await;
            quote(root.exits(), &nets, &LONG, 50, 60).await;
            Self {
                dir,
                nets,
                journal,
                gate,
                venue,
                root,
                id,
                from: taji_types::clock::now(),
            }
        }

        async fn launch(
            dir: &Path,
            nets: &Arc<Nets>,
            journal: &Arc<crate::journal::NotifyingJournal>,
            venue: &Arc<PartFills>,
        ) -> Arc<TradingRoot> {
            let (reads, hub) = (BTreeMap::new(), hub_over(FakeStream::new()));
            sim_root_on(dir, nets, journal, venue.clone(), reads, hub, Clock::Wall).await
        }

        /// The same venue, book and disk under a new root.
        async fn relaunched(self) -> Self {
            drop(self.root);
            let root = Self::launch(self.dir.path(), &self.nets, &self.journal, &self.venue).await;
            Self { root, ..self }
        }

        /// The stop tripped by a row at 3.00 by 3.10, the market at 4.00 by
        /// 4.10 before the venue has its close, which rests at 2.60.
        async fn outrun(&self) -> Uuid {
            self.row(300, 400, 0).await;
            let close = the_close(&self.root, self.id).await;
            assert_closes(&close, &OrderSource::Human, debit(260));
            drained(&self.root, "SIM").await;
            close.intent_id
        }

        /// The short leg's quote, `after` seconds on, the market with it.
        async fn quote(&self, bid: i64, after: i64) {
            self.row(bid, bid, after).await;
            drained(&self.root, "SIM").await;
        }

        /// The short leg's quote, `after` seconds on, the sim's market gone on
        /// to `market` before the venue has what the row trips.
        async fn row(&self, bid: i64, market: i64, after: i64) {
            let at = self.from + jiff::SignedDuration::from_secs(after);
            let long = self.nets.0.lock().unwrap()[&*LONG];
            composed(&self.nets, &LONG, Some(long.0), Some(long.1), at);
            let row = composed(&self.nets, &SHORT, Some(bid), Some(bid + 10), at);
            self.nets.quote(&SHORT, market, market + 10);
            judge(self.root.exits(), row).await;
        }

        async fn until(&self, state: TrancheState) -> SpreadTranche {
            settle(&format!("the tranche {state:?}"), || {
                row(&self.root, self.id).state == state
            })
            .await;
            row(&self.root, self.id)
        }

        fn sent(&self) -> usize {
            exits_sent(&self.root, "SIM").len()
        }

        /// The combos still held, the short leg's.
        fn held(&self) -> Decimal {
            (self.root.read_model().book("SIM").iter())
                .find(|row| row.symbol() == *SHORT)
                .map_or(Decimal::ZERO, |row| -row.net)
        }
    }

    fn debit(cents: i64) -> NetPrice {
        NetPrice::Debit(Decimal::new(cents, 2))
    }

    fn combos(qty: i64, tranche: Tranche) -> Tranche {
        Tranche {
            qty: Decimal::new(qty, 0),
            ..tranche
        }
    }

    #[tokio::test]
    async fn attack_full_journal() {
        let w = Watched::new(crate::arms::Refuses::Nothing, vec![tranche(None, 240)]).await;
        let mut heard = w.root.exits().subscribe();
        let posts = w.gate.sent.lock().unwrap().len();
        w.journal.drain().await;
        w.row(300, 400, 0).await;
        w.row(300, 400, 20).await;
        eprintln!(
            "posts {} {:?} {:?}",
            w.gate.sent.lock().unwrap().len() - posts,
            row(&w.root, w.id),
            failures(&mut heard)
        );
        assert_eq!(w.gate.sent.lock().unwrap().len(), posts);
        assert_eq!(row(&w.root, w.id).state, TrancheState::Supervised);
    }

    /// A close the market outran, one of its three combos filled: the first
    /// row past the stop that its price no longer crosses cancels it, once, and
    /// the next sends the two left at the natural then, never the other
    /// tranche's; none while the venue's positions tell of a fill its orders do
    /// not yet. A take's close rests until the stop is past.
    #[tokio::test]
    async fn a_spreads_close_the_market_outruns_is_cancelled_and_sent_at_the_price_now() {
        use std::sync::atomic::Ordering;
        // The long leg's bid; the short's that trips, the one the market goes on
        // to and one past the stop; the nets asked, first and last.
        for (case, long, [trips, market, past], [first, last]) in [
            ("a stop", 50, [300, 400, 400], [260, 460]),
            (
                "a stop, the fill told late",
                50,
                [300, 400, 400],
                [260, 460],
            ),
            ("a take", 10, [70, 150, 300], [70, 500]),
        ] {
            eprintln!("case: {case}");
            let exits = vec![
                combos(3, tranche(Some(60), 240)),
                combos(2, tranche(None, 900)),
            ];
            let w = Watched::new(crate::arms::Refuses::Nothing, exits).await;
            let late = case.ends_with("late");
            w.venue.late.store(late, Ordering::SeqCst);
            let exits = w.root.exits();
            quote(exits, &w.nets, &LONG, long, long + 10).await;
            w.row(trips, market, 0).await;
            let close = the_close(&w.root, w.id).await;
            assert_closes(&close, &OrderSource::Human, debit(first));
            drained(&w.root, "SIM").await;
            if market != past {
                w.quote(market, 0).await;
                assert_eq!((w.venue.cancels(), w.sent()), (0, 1), "not chased");
            }

            w.quote(past, 0).await;
            let left = w.until(TrancheState::Supervised).await.qty;
            assert_eq!(left, Decimal::new(if late { 3 } else { 2 }, 0));
            if late {
                settle("its positions tell first", || {
                    let listed = w.root.read_model().venue_held().seated("SIM");
                    (listed.iter().flatten()).any(|p| {
                        p.instrument_id == *SHORT && p.side_quantity == Decimal::new(-4, 0)
                    })
                })
                .await;
                w.quote(past, 0).await;
            }
            assert_eq!((w.venue.cancels(), w.sent()), (1, 1));
            w.venue.told.add_permits(1);
            settle("one of three filled", || w.held() == Decimal::new(4, 0)).await;

            w.quote(500, 1).await;
            let again = the_close(&w.root, w.id).await;
            assert_closes(&again, &OrderSource::Human, debit(last));
            assert_eq!(again.kind.qty(), Decimal::TWO);
            settle("closed whole", || {
                let close = w.root.read_model().order("SIM", again.intent_id);
                Closing::of(close.as_ref()) == Closing::Filled
            })
            .await;
            assert_eq!(w.held(), Decimal::TWO, "the other tranche's");
            let rows = exits.spread_tranches(w.id).unwrap();
            assert_eq!(rows[1].state, TrancheState::Supervised, "{rows:?}");
        }
    }

    /// How a resting close ended decides its tranche: expired, what it left is
    /// supervised and sent again; cancelled by a person or by the venue, it is
    /// suspended and nothing more goes; rejected, it is asked once more, and
    /// the second fails it.
    #[tokio::test]
    async fn how_a_spreads_close_ended_decides_its_tranche() {
        use TrancheState::{Failed, Supervised, Suspended};
        // The combos asked, the venue's word, the tranche after; then, past the
        // next row beyond the stop, the closes sent and the tranche.
        for (case, qty, word, ended, sent, last) in [
            (
                "expired",
                3,
                Some("expired"),
                (Supervised, 2),
                2,
                (Supervised, 1),
            ),
            (
                "a person's cancel",
                3,
                None,
                (Suspended, 3),
                1,
                (Suspended, 3),
            ),
            (
                "the venue's",
                3,
                Some("canceled"),
                (Suspended, 3),
                1,
                (Suspended, 3),
            ),
            (
                "rejected",
                1,
                Some("rejected"),
                (Supervised, 1),
                2,
                (Failed, 1),
            ),
        ] {
            eprintln!("case: {case}");
            let exits = vec![combos(qty, tranche(None, 240))];
            let w = Watched::new(crate::arms::Refuses::Nothing, exits).await;
            let mut heard = w.root.exits().subscribe();
            let close = w.outrun().await;
            *w.venue.ended.lock().unwrap() = word;
            if word.is_none() {
                (w.root
                    .cancel_as(&OrderSource::Human, "SIM", close, "cancel")
                    .await)
                    .expect("the venue cancels it");
            }
            let after = w.until(ended.0).await;
            assert_eq!(after.qty, Decimal::new(ended.1, 0));
            let by = "was cancelled, not by Taji";
            assert_eq!(
                after.note.is_some_and(|n| n.ends_with(by)),
                ended.0 == Suspended
            );
            assert_eq!(failures(&mut heard).len(), 1, "said once");

            w.row(300, 400, 0).await;
            assert_eq!(w.sent(), sent);
            settle("the last of it", || {
                let row = row(&w.root, w.id);
                (row.state, row.qty) == (last.0, Decimal::new(last.1, 0))
            })
            .await;
        }
    }

    /// A spread's close that never reached the venue leaves its tranche
    /// supervised however often, said once, asked again as a level's is; one
    /// the venue refuses does once, and the second fails it.
    #[tokio::test]
    async fn a_spreads_close_the_venue_never_had_is_asked_again_and_one_refused_twice_fails() {
        let w = Watched::new(crate::arms::Refuses::Nothing, vec![tranche(None, 240)]).await;
        let mut heard = w.root.exits().subscribe();
        let asked = |w: &Watched| w.gate.sent.lock().unwrap().len() - 1;
        for (after, asks) in [(0, 1), (0, 1), (2, 2), (3, 2), (9, 3)] {
            *w.gate.next_place.lock().unwrap() = Some((
                false,
                BrokerageError::RateLimited {
                    retry_after_ms: 9_000,
                },
            ));
            w.quote(300, after).await;
            assert_eq!(asked(&w), asks, "asks by {after} s");
            assert_eq!(row(&w.root, w.id).state, TrancheState::Supervised);
        }
        let said = failures(&mut heard);
        assert!(
            matches!(&said[..], [one] if one.contains(" did not close: ") && one.ends_with("; still watching")),
            "{said:?}"
        );
        for (after, state) in [(20, TrancheState::Supervised), (21, TrancheState::Failed)] {
            *w.gate.next_place.lock().unwrap() =
                Some((false, BrokerageError::OrderRejected("no".into())));
            w.quote(300, after).await;
            assert_eq!(row(&w.root, w.id).state, state);
        }
        assert_eq!(row(&w.root, w.id).note.as_deref(), Some("no"));
        assert_eq!(asked(&w), 5);
    }

    /// No second close goes while the first may still fill: its answer lost,
    /// until the venue's orders show it, which is then cancelled and sent
    /// again, or reconcile loses it, which suspends the tranche.
    #[tokio::test]
    async fn a_spreads_close_whose_answer_was_lost_sends_no_other_until_the_venue_says() {
        use stadium::event::NewEvent;
        for taken in [true, false] {
            eprintln!("case: the venue took it: {taken}");
            let w = Watched::new(crate::arms::Refuses::Nothing, vec![tranche(None, 240)]).await;
            let mut heard = w.root.exits().subscribe();
            let passes = w.gate.passes.write().await;
            let lost = BrokerageError::AckedUnconfirmed("timed out after the request left".into());
            *w.gate.next_place.lock().unwrap() = Some((taken, lost));
            let close = w.outrun().await;
            let said = failures(&mut heard);
            assert!(
                matches!(&said[..], [one] if one.contains(&format!("its close {close} is not confirmed"))),
                "{said:?}"
            );
            w.quote(400, 0).await;
            assert_eq!(
                (w.venue.cancels(), w.sent()),
                (0, 1),
                "not on file at the venue"
            );
            drop(passes);
            if taken {
                settle("adopted", || {
                    (w.root.read_model().order("SIM", close))
                        .is_some_and(|order| order.lifecycle.order_id().is_some())
                })
                .await;
                w.quote(400, 0).await;
                w.until(TrancheState::Supervised).await;
                continue;
            }
            let lost = EventKind::OrderTerminated {
                intent_id: close,
                order_id: close.to_string(),
                state: TerminalState::Unknown,
                terminal_source: TerminalSource::ReconcilerLostIntent,
                broker: "sim".into(),
                why: None,
            };
            let lost = NewEvent::new("SIM", taji_types::clock::now(), lost);
            (w.journal.append_money(&[lost]).await).expect("the journal takes it");
            let note = w.until(TrancheState::Suspended).await.note.unwrap();
            assert!(note.ends_with("was lost and may still fill"), "{note}");
            w.quote(500, 0).await;
            assert_eq!(w.sent(), 1, "nothing more");
        }
    }

    /// The cancel of an outrun close: not taken by the venue, it is asked again
    /// by a row 5 s on, said once; taken and not yet landed, neither another
    /// cancel nor another close goes. A person's beside it, the close is theirs.
    #[tokio::test]
    async fn a_spreads_close_is_cancelled_until_the_venue_takes_it_and_no_more() {
        use std::sync::atomic::Ordering;
        for (theirs, after) in [
            (false, TrancheState::Supervised),
            (true, TrancheState::Suspended),
        ] {
            eprintln!("case: a person cancels too: {theirs}");
            let refuses = crate::arms::Refuses::PendingCancel;
            let w = Watched::new(refuses, vec![tranche(None, 240)]).await;
            let close = w.outrun().await;
            let mut heard = w.root.exits().subscribe();
            w.gate.cancels_limited.store(true, Ordering::SeqCst);
            for (after, asks) in [(1, 1), (5, 1), (6, 2)] {
                w.quote(400, after).await;
                assert_eq!(w.venue.cancels(), asks, "asks by {after} s");
            }
            let said = failures(&mut heard);
            assert!(
                matches!(&said[..], [one] if one.contains(" was not cancelled: ")),
                "{said:?}"
            );

            w.gate.cancels_limited.store(false, Ordering::SeqCst);
            let pending = w.quote(400, 20);
            let person = async {
                settle("the cancel is out", || w.venue.cancels() == 3).await;
                for after in [30, 40] {
                    w.quote(400, after).await;
                }
                assert_eq!((w.venue.cancels(), w.sent()), (3, 1));
                assert_eq!(row(&w.root, w.id).state, TrancheState::Sent);
                if theirs {
                    let cancel = w
                        .root
                        .cancel_as(&OrderSource::Human, "SIM", close, "cancel");
                    cancel.await.expect("cancelled");
                }
            };
            let lands = async {
                let asked = if theirs { 4 } else { 3 };
                settle("every cancel is out", || w.venue.cancels() == asked).await;
                w.gate.cancels_land.store(true, Ordering::SeqCst);
            };
            tokio::join!(pending, person, lands);
            w.until(after).await;
        }
    }

    /// A relaunch over a close still resting takes up its watch; one whose
    /// cancel, Taji's own, landed while Taji was closed is supervised again;
    /// and another keeps the combo it filled off its tranche.
    #[tokio::test]
    async fn a_relaunch_takes_up_the_watch_of_a_spreads_close() {
        for landed in [false, true] {
            eprintln!("case: its cancel landed while closed: {landed}");
            let exits = vec![combos(3, tranche(None, 240)), combos(2, tranche(None, 900))];
            let w = Watched::new(crate::arms::Refuses::Nothing, exits).await;
            let close = w.outrun().await;
            w.root.exits().quiesce();
            if landed {
                let handle = w.root.handle("SIM").expect("bound");
                handle.cancel_and_resolve(close, OUTRUN).await.unwrap();
            }
            let w = w.relaunched().await;
            if !landed {
                assert_eq!(row(&w.root, w.id).state, TrancheState::Sent);
                quote(w.root.exits(), &w.nets, &LONG, 50, 60).await;
                w.quote(400, 0).await;
            }
            assert_eq!(w.until(TrancheState::Supervised).await.qty, Decimal::TWO);
            assert_eq!((w.venue.cancels(), w.sent()), (1, 1));

            let w = w.relaunched().await;
            assert_eq!(row(&w.root, w.id).qty, Decimal::TWO);
            quote(w.root.exits(), &w.nets, &LONG, 50, 60).await;
            w.quote(200, 0).await;
            w.quote(500, 0).await;
            let again = the_close(&w.root, w.id).await;
            assert_closes(&again, &OrderSource::Human, debit(460));
            assert_eq!(again.kind.qty(), Decimal::TWO);
        }
    }

    /// A net past the stop while a close of a leg's position is out sends
    /// nothing: the tranche goes on the first net after it ends.
    #[tokio::test]
    async fn a_spread_tranche_waits_for_a_close_of_its_leg() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let exits = vec![tranche(None, 240)];
        let (root, id) = credit_vertical(dir.path(), &nets, &journal(), exits, Clock::Wall).await;
        let close = root.exits().clearances().close("SIM", &LONG, Side::Sell);
        quote(root.exits(), &nets, &LONG, 50, 60).await;
        quote(root.exits(), &nets, &SHORT, 300, 310).await;
        drained(&root, "SIM").await;
        assert_eq!(row(&root, id).state, TrancheState::Supervised);
        assert!(exits_sent(&root, "SIM").is_empty());
        drop(close);

        quote(root.exits(), &nets, &SHORT, 301, 311).await;
        the_close(&root, id).await;
    }

    /// A seat's vertical under a person's hold on the seat: the seat's own
    /// close of its short leg alone is refused, and the stop Taji holds for
    /// the spread closes both legs as one reversed spread, filled.
    #[tokio::test]
    async fn a_halted_spread_cannot_close_one_leg_alone() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let root = sim_root(dir.path(), &nets, &journal(), Clock::Wall).await;
        root.set_rows(vec![bot_row()])
            .await
            .expect("the row is set");
        let seat = OrderSource::Seat(BOT.into());
        let id = sold_vertical(&root, &nets, seat.clone(), vec![tranche(None, 240)]).await;
        (root.hold(BOT, stadium::halt::Holder::Person, "stop"))
            .await
            .expect("held");

        let short = intent::Instrument::of_symbol(&SHORT).expect("OCC");
        let (closing, ask) = (Some(PositionIntentEffect::Close), Decimal::new(210, 2));
        let one_leg = one_of(
            &root,
            short,
            Side::Buy,
            intent::Exec::Limit(ask),
            closing,
            ask,
        );
        let refused = bot_places(&root, one_leg).await;
        assert!(held_back(&refused), "{refused:?}");

        quote(root.exits(), &nets, &LONG, 50, 60).await;
        quote(root.exits(), &nets, &SHORT, 300, 310).await;
        let close = the_close(&root, id).await;
        assert_closes(&close, &seat, NetPrice::Debit(Decimal::new(260, 2)));
        settle("the reversed spread filled and both legs are flat", || {
            let filled = (root.read_model().order("SIM", close.intent_id)).is_some_and(|v| {
                matches!(v.terminal, Some((stadium::event::TerminalState::Filled, _)))
            });
            let open = (root.read_model().book("SIM").iter())
                .any(|row| [&*SHORT, &*LONG].contains(&&row.symbol()) && !row.net.is_zero());
            filled && !open
        })
        .await;
    }

    /// The sim, but a spread of several combos it reads back resting, or
    /// cancelled, has one combo of each of its legs filled.
    struct PartFills {
        ops: Arc<dyn ExecutionOps>,
        /// Each spread of several combos placed, by its venue id.
        several: std::sync::Mutex<BTreeMap<String, Vec<intent::Leg>>>,
        /// The venue's word for every spread still resting, once it ends them.
        ended: std::sync::Mutex<Option<&'static str>>,
        /// Set, that combo fills as the cancel lands: its positions count the
        /// short leg's fill at once, its orders and the long leg's position on
        /// the read after one that shows the cancel.
        late: std::sync::atomic::AtomicBool,
        /// Whether that read was served, and a permit to serve the next.
        hid: std::sync::atomic::AtomicBool,
        told: tokio::sync::Semaphore,
        /// The cancels asked of it.
        cancels: std::sync::atomic::AtomicUsize,
    }

    impl PartFills {
        fn over(ops: Arc<dyn ExecutionOps>) -> Arc<Self> {
            Arc::new(Self {
                ops,
                several: std::sync::Mutex::default(),
                ended: std::sync::Mutex::default(),
                late: std::sync::atomic::AtomicBool::default(),
                hid: std::sync::atomic::AtomicBool::default(),
                told: tokio::sync::Semaphore::new(0),
                cancels: std::sync::atomic::AtomicUsize::default(),
            })
        }

        fn cancels(&self) -> usize {
            self.cancels.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn part(&self, mut snap: OrderSnapshot, listed: bool) -> OrderSnapshot {
            let rests = snap.state == "confirmed";
            let one = |leg: &intent::Leg| taji_brokerage::execution::Execution {
                price: Decimal::ONE,
                quantity: Decimal::from(leg.ratio),
                timestamp: taji_types::clock::now().to_string(),
                execution_id: Some(format!("{}-{}-part", snap.order_id, leg.instrument.id())),
                fee: None,
                fee_in_kind: None,
                corrects: None,
            };
            let legs = self.several.lock().unwrap().get(&snap.order_id).cloned();
            let late = self.late.load(std::sync::atomic::Ordering::SeqCst);
            match (legs, &*snap.state) {
                (Some(_), "confirmed") if late => {}
                (Some(_), "canceled") if late && listed => {
                    self.hid.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                (Some(legs), "confirmed" | "canceled") => {
                    snap.legs = (legs.iter())
                        .map(|leg| taji_brokerage::execution::LegState {
                            instrument_id: leg.instrument.id(),
                            side: leg.side,
                            executions: vec![one(leg)],
                            role: None,
                            order_id: None,
                            state: None,
                            tranche: None,
                            price: None,
                            filled: None,
                            limit: None,
                        })
                        .collect();
                    if rests {
                        snap.state = "partially_filled".into();
                    }
                }
                // Filled whole, the first combo's fill stays the one told of.
                (Some(legs), "filled") => {
                    for state in &mut snap.legs {
                        let leg =
                            (legs.iter()).find(|leg| leg.instrument.id() == state.instrument_id);
                        let first = one(leg.expect("a leg of it"));
                        state.executions[0].quantity -= first.quantity;
                        state.executions.push(first);
                    }
                }
                _ => {}
            }
            if let Some(word) = self.ended.lock().unwrap().filter(|_| rests) {
                (snap.state, snap.cancelable) = (word.into(), false);
            }
            snap
        }
    }

    impl ExecutionOps for PartFills {
        fn broker_id(&self) -> &'static str {
            self.ops.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.ops.capabilities()
        }
        fn protection(&self) -> taji_brokerage::capabilities::ProtectionMatrix {
            self.ops.protection()
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.ops.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let placed = self.ops.place_order(token, intent);
            let legs = intent.kind.legs().to_vec();
            let several = intent.kind.qty() > Decimal::ONE;
            Box::pin(async move {
                let snap = placed.await?;
                if several {
                    (self.several.lock().unwrap()).insert(snap.order_id.clone(), legs);
                }
                Ok(snap)
            })
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let status = self.ops.order_status(token, order_id);
            Box::pin(async move { status.await.map(|snap| self.part(snap, true)) })
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            let listed = self.ops.orders_since(token, account, since);
            Box::pin(async move {
                if self.hid.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    self.told.acquire().await.expect("open").forget();
                    self.late.store(false, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(listed
                    .await?
                    .into_iter()
                    .map(|snap| self.part(snap, true))
                    .collect())
            })
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<taji_brokerage::execution::InstrumentPosition>,
                            BrokerageError,
                        >,
                    > + Send
                    + '_,
            >,
        > {
            let held = self.ops.positions(token, account);
            let listed = (self.ops).orders_since(token, account, jiff::Timestamp::UNIX_EPOCH);
            Box::pin(async move {
                let mut held = held.await?;
                let late = self.late.load(std::sync::atomic::Ordering::SeqCst);
                // The sim holds what it filled whole.
                let parts = (listed.await?.into_iter())
                    .filter(|snap| snap.state != "filled")
                    .flat_map(|snap| self.part(snap, false).legs)
                    .filter(|leg| !late || leg.instrument_id == *SHORT);
                for leg in parts {
                    let filled: Decimal = leg.executions.iter().map(|e| e.quantity).sum();
                    let signed = match leg.side {
                        Side::Buy => filled,
                        Side::Sell => -filled,
                    };
                    let id = &leg.instrument_id;
                    match held.iter_mut().find(|p| p.instrument_id == *id) {
                        Some(row) => row.side_quantity += signed,
                        None => held.push(taji_brokerage::execution::InstrumentPosition {
                            instrument_id: id.clone(),
                            side_quantity: signed,
                            avg_entry_price: None,
                            current_price: None,
                        }),
                    }
                }
                held.retain(|p| !p.side_quantity.is_zero());
                Ok(held)
            })
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            (self.cancels).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.ops.cancel_order(token, order_id)
        }
    }

    /// A seat's vertical of two, one combo filled and the other resting, under
    /// a person's hold on the seat: the hold leaves it working, so the stop
    /// Taji supervises for it stands and still closes it.
    #[tokio::test]
    async fn a_hold_leaves_a_partly_filled_spreads_supervised_exits() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let (_, sim) = crate::arms::sim_arm(Some(nets.clone()), Some(dir.path().join("sim.json")))
            .expect("the sim arm");
        let root = sim_root_on(
            dir.path(),
            &nets,
            &journal(),
            PartFills::over(sim),
            BTreeMap::new(),
            hub_over(FakeStream::new()),
            Clock::Wall,
        )
        .await;
        root.set_rows(vec![bot_row()])
            .await
            .expect("the row is set");
        let seat = OrderSource::Seat(BOT.into());
        // Short of the 1.20 credit asked: the sim leaves it resting.
        nets.quote(&SHORT, 150, 160);
        nets.quote(&LONG, 80, 90);
        let two = Tranche {
            qty: Decimal::TWO,
            ..tranche(None, 240)
        };
        let id = taji_types::ids::mint("intent");
        let (kind, cleared) = (vertical(vec![two]), &Clearance::exempt());
        let placed = (root.place_as(seat.clone(), id, kind, Track::Ack, cleared))
            .await
            .expect("the spread places");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        settle("one combo filled", || {
            !root.read_model().order_fills("SIM", id).is_empty()
        })
        .await;

        let held = (root.hold(BOT, stadium::halt::Holder::Person, "stop"))
            .await
            .expect("held");
        assert!(held.cancelled.is_empty(), "{:?}", held.cancelled);
        assert!(
            matches!(held.left.as_slice(), [(left, why)] if *left == id && why.contains("exits")),
            "{:?}",
            held.left
        );
        assert_eq!(row(&root, id).state, TrancheState::Supervised);

        quote(root.exits(), &nets, &LONG, 50, 60).await;
        quote(root.exits(), &nets, &SHORT, 300, 310).await;
        let close = the_close(&root, id).await;
        assert_closes(&close, &seat, NetPrice::Debit(Decimal::new(260, 2)));
    }

    /// The vertical sold for a 1.35 credit, walking 0.10 a second to 1.25
    /// under `then: cross`: over the 1.20 mid, so it rests until it crosses.
    fn crossing_vertical() -> HumanOrder {
        let mut order = vertical(vec![]);
        if let OrderKind::Spread {
            qty, net, chase, ..
        } = &mut order.kind
        {
            (*qty, *net) = (Decimal::ONE, NetPrice::Credit(Decimal::new(135, 2)));
            *chase = Some(intent::Chase {
                every_secs: 1,
                step: Decimal::new(10, 2),
                cap: Decimal::new(125, 2),
                then: intent::ChaseEnd::Cross,
            });
        }
        order
    }

    /// A crossing chase opens its spread's stream and drops it once
    /// cancelled; beside a spread exit on the same legs, its fill leaves the
    /// stream to the exit.
    #[tokio::test]
    async fn a_crossing_chase_holds_its_spread_stream_until_it_ends() {
        let key = spread_key(&vertical_legs());
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let root = sim_root(dir.path(), &nets, &journal(), Clock::Virtual(open_clock())).await;
        nets.quote(&SHORT, 200, 210);
        nets.quote(&LONG, 80, 90);
        let exits = root.exits();
        let id = (root.place_working(crossing_vertical().compose()).await)
            .expect("the spread places")
            .intent_id;
        settle("the chase crosses", || exits.streams().contains_key(&key)).await;
        root.cancel_as(&OrderSource::Human, "SIM", id, "cancel")
            .await
            .expect("cancels");
        settle("the stream dropped", || exits.streams().is_empty()).await;

        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let (root, _) = credit_vertical(
            dir.path(),
            &nets,
            &journal(),
            vec![tranche(None, 240)],
            Clock::Virtual(open_clock()),
        )
        .await;
        let exits = root.exits();
        let id = (root.place_working(crossing_vertical().compose()).await)
            .expect("the spread places")
            .intent_id;
        settle("the chase crosses", || exits.crossing().contains_key(&id)).await;
        settle("the cross fills", || {
            root.read_model()
                .order("SIM", id)
                .is_some_and(|v| v.terminal.is_some())
        })
        .await;
        settle("the chase ended", || exits.crossing().is_empty()).await;
        assert_eq!(
            exits.streams().keys().collect::<Vec<_>>(),
            vec![&key],
            "the exit keeps the stream"
        );
    }

    /// A step the walk has decided on lands before a reprice or not at all.
    /// The walk is held inside its cross, past its last await, while the
    /// reprice ends it and reaches the mailbox as `replace_as` does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_chase_step_in_flight_never_lands_after_a_reprice() {
        use futures_util::FutureExt;
        use stadium::actor::{CancelOutcome, ReplaceOutcome};
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        // The exit on the same legs keeps their stream open and quoted.
        let (root, _) = credit_vertical(
            dir.path(),
            &nets,
            &journal(),
            vec![tranche(None, 240)],
            Clock::Virtual(open_clock()),
        )
        .await;
        let exits = root.exits();
        let handle = root.handle("SIM").expect("the sim account");
        // Submitted past the chase's start, then resumed at its cap, its cross due.
        let intent = crossing_vertical().compose().intent().clone();
        let (id, kind) = (intent.intent_id, intent.kind.clone());
        let placed = handle.submit_working(intent).await.expect("submits");
        assert!(
            matches!(placed, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        drained(&root, "SIM").await;
        let cap = Decimal::new(125, 2);
        let due = crate::chase::ChaseState {
            price: cap,
            steps: 1,
            cap,
            next_at: Some(taji_types::clock::now()),
            state: crate::chase::ChaseStage::AtCap,
            note: None,
        };
        let to = Decimal::new(130, 2);
        let req = crate::commands::replace_request(&kind, None, to).unwrap();
        let mut reprice = {
            let _held = exits.streams();
            root.resume_chases(crate::config::Chased(vec![(id, "SIM".into(), due)]));
            taji_types::testing::until("the walk is in its cross", || {
                exits.crossing().contains_key(&id)
            });
            root.chases().end(id, "repriced");
            let sent = handle.replace_and_resolve(id, req, "reprice");
            let mut reprice = Box::pin(futures_util::future::maybe_done(sent));
            let _ = reprice.as_mut().now_or_never();
            reprice
        };
        reprice.as_mut().await;
        assert!(matches!(
            reprice.as_mut().take_output(),
            Some(Ok(ReplaceOutcome::Replaced { .. }))
        ));
        settle("the walk's task ended", || {
            !exits.crossing().contains_key(&id)
        })
        .await;
        // Behind any step in the mailbox, which would have filled it.
        let cancelled = root
            .cancel_as(&OrderSource::Human, "SIM", id, "cancel")
            .await;
        assert!(
            matches!(cancelled, Ok(CancelOutcome::Canceled)),
            "{cancelled:?}"
        );
        drained(&root, "SIM").await;
        let order = root.read_model().order("SIM", id).expect("the order");
        assert_eq!(order.limit_now, Some(-to), "a credit is signed");
        assert_eq!(root.chases().get(id).unwrap().steps, 1, "the walk stopped");
    }

    /// A leg's quotes lapse the spread's: no net, the row says why, nothing judged
    /// through the stop; the leg back live past it closes the tranche once,
    /// the span framed once.
    #[tokio::test]
    async fn a_lapsed_leg_judges_nothing_and_back_live_past_the_stop_fires_once() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let (root, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal(),
            vec![tranche(None, 240)],
            Clock::Wall,
        )
        .await;
        let exits = root.exits();
        let mut heard = exits.subscribe();
        let why = format!("{}: its quotes lapsed: closed", *LONG);
        exits.lapsed(&spread_key(&vertical_legs()), &why, "reopening");
        reopened(&nets);
        let noted = row(&root, id);
        assert_eq!(noted.state, TrancheState::Supervised, "{noted:?}");
        assert_eq!(noted.note, Some(format!("no net quote: {why}")));
        quote(exits, &nets, &SHORT, 300, 310).await;
        assert!(exits_sent(&root, "SIM").is_empty(), "judged with a leg out");
        assert_eq!(row(&root, id).note, noted.note);

        quote(exits, &nets, &LONG, 50, 60).await;
        let close = the_close(&root, id).await;
        assert_closes(
            &close,
            &OrderSource::Human,
            NetPrice::Debit(Decimal::new(260, 2)),
        );
        quote(exits, &nets, &LONG, 40, 50).await;
        assert_eq!(exits_sent(&root, "SIM").len(), 1, "sent once");
        let gaps: Vec<String> = (failures(&mut heard).into_iter())
            .filter(|f| f.contains("not judged from"))
            .collect();
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert!(
            gaps[0].starts_with(&format!("spread {id} on SIM: not judged from "))
                && gaps[0].ends_with(&format!(": {why}; a cross in it is not read back")),
            "{gaps:?}"
        );
    }

    /// A spread's close waiting on its answer. Its other leg's quote through
    /// the stop trips nothing (no second close, nothing refused), its lot
    /// already closed; a cancel ending the supervision aborts its stream's
    /// task, never the close. Once answered, its latch clears and its tranche
    /// reads what was sent.
    #[tokio::test]
    async fn a_spread_close_waiting_on_its_answer_is_neither_sent_twice_nor_stranded() {
        for (case, stops, cancelled) in [
            ("the other leg's quote", vec![240, 400], false),
            ("a cancel", vec![240], true),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let nets = Arc::new(Nets::default());
            let tranches = stops.into_iter().map(|at| tranche(None, at)).collect();
            let (root, id) =
                credit_vertical(dir.path(), &nets, &journal(), tranches, Clock::Wall).await;
            let gate = Arc::new(tokio::sync::Semaphore::new(0));
            *root.exits().close_gate.lock().unwrap() = Some(gate.clone());
            quote(root.exits(), &nets, &LONG, 50, 60).await;
            let mut heard = root.exits().subscribe();
            let judging = tokio::spawn({
                let (exits, nets) = (root.exits().clone(), nets.clone());
                async move { quote(&exits, &nets, &SHORT, 300, 310).await }
            });
            settle("the close is out", || exits_sent(&root, "SIM").len() == 1).await;

            if cancelled {
                root.exits().end_spread(id, "cancelled");
                // As the save's prune aborts the stream's task.
                judging.abort();
                gate.add_permits(1);
                settle("its latch cleared", || root.exits().fired().is_empty()).await;
            } else {
                quote(root.exits(), &nets, &LONG, 40, 50).await;
                drained(&root, "SIM").await;
                assert_eq!(exits_sent(&root, "SIM").len(), 1, "a second close");
                assert_eq!(row(&root, id).state, TrancheState::Supervised);
                assert_eq!(failures(&mut heard), Vec::<String>::new());
                gate.add_permits(1);
                judging.await.unwrap();
            }
            let sent = row(&root, id);
            assert_eq!(sent.state, TrancheState::Sent, "{sent:?}");
            assert_eq!(sent.sent, Some(exits_sent(&root, "SIM")[0].intent_id));
        }
    }

    /// A spread whose leg the hub streams no live quotes for (Alpaca's
    /// options seated delayed only) is refused before its submit: nothing
    /// sent or held.
    #[tokio::test]
    async fn a_spread_whose_leg_streams_no_live_quotes_is_refused_before_submit() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let hub = hub_over(FakeStream::new());
        hub.seat_grants(
            taji_alpaca::provider(),
            BTreeMap::from([(
                InstrumentClass::Option,
                Some(crate::hub::grants::ClassGrant {
                    access: Some(taji_brokerage::data_request::Access::Delayed { late_s: 900 }),
                    ..Default::default()
                }),
            )]),
        );
        let root = sim_root_over(
            dir.path(),
            &nets,
            &journal,
            BTreeMap::new(),
            hub,
            Clock::Wall,
        )
        .await;
        nets.quote(&SHORT, 200, 210);
        nets.quote(&LONG, 80, 90);
        let order = vertical(vec![tranche(None, 240)]).compose();
        let id = order.intent_id();
        let err = root
            .place_working(order)
            .await
            .expect_err("no live quotes to judge its exits on");
        assert!(
            matches!(err, TradingError::NoSource(_)) && err.to_string().contains(SHORT.as_str()),
            "{err}"
        );
        assert!(root.read_model().order("SIM", id).is_none(), "sent");
        assert_eq!(root.exits().spread_tranches(id), None);
        assert!(root.exits().streams().is_empty());
        assert!(exits_file(dir.path()).get("spreads").is_none());
    }

    fn exits_file(dir: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(dir.join("exits.json")).unwrap()).unwrap()
    }

    /// One tranche taken, one still supervised: a relaunch on the same
    /// journal re-holds the second and never re-sends the first; an unbound
    /// account's spread stays on disk.
    #[tokio::test]
    async fn a_supervised_spread_survives_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let (first, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(Some(60), 240), tranche(None, 400)],
            Clock::Wall,
        )
        .await;
        quote(first.exits(), &nets, &LONG, 10, 20).await;
        quote(first.exits(), &nets, &SHORT, 70, 80).await;
        settle("the take sent", || {
            first.exits().spread_tranches(id).expect("supervised")[0].state == TrancheState::Sent
        })
        .await;
        let before = first.exits().spread_tranches(id).unwrap();
        assert_eq!(before[1].state, TrancheState::Supervised, "{before:?}");
        drop(first);
        let gone = format!("GONE|{}", taji_types::ids::mint("test"));
        let mut file = exits_file(dir.path());
        file["spreads"][&gone] = json!({"owner": "human", "tranches": [{"state": "supervised", "sent": null, "note": null}]});
        std::fs::write(dir.path().join("exits.json"), file.to_string()).unwrap();

        let second = sim_root(dir.path(), &nets, &journal, Clock::Wall).await;
        let after = second.exits().spread_tranches(id).expect("held again");
        assert_eq!(after[0].state, TrancheState::Sent, "{after:?}");
        assert_eq!(after[0].sent, before[0].sent, "{after:?}");
        assert_eq!(after[1].state, TrancheState::Supervised, "{after:?}");
        quote(second.exits(), &nets, &LONG, 10, 20).await;
        quote(second.exits(), &nets, &SHORT, 70, 80).await;
        assert_eq!(exits_sent(&second, "SIM").len(), 1, "never re-sent");
        let file = exits_file(dir.path());
        assert!(file["spreads"][&gone].is_object(), "still on disk: {file}");
        assert!(file["spreads"][format!("SIM|{id}")].is_object(), "{file}");
    }

    /// A saved spread whose every tranche ended, and one the book does not
    /// hold, are off the disk after a relaunch, the second noticed.
    #[tokio::test]
    async fn a_saved_spread_that_ended_or_is_not_in_the_book_is_not_held_again() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let (first, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(None, 240)],
            Clock::Wall,
        )
        .await;
        drop(first);
        let gone = taji_types::ids::mint("test");
        let mut file = exits_file(dir.path());
        file["spreads"][format!("SIM|{id}")]["tranches"][0]["state"] = json!("ended");
        file["spreads"][format!("SIM|{gone}")] = json!({"owner": "human",
            "tranches": [{"state": "supervised", "sent": null, "note": null}]});
        std::fs::write(dir.path().join("exits.json"), file.to_string()).unwrap();

        let second = sim_root(dir.path(), &nets, &journal, Clock::Wall).await;
        assert_eq!(second.exits().spread_tranches(id), None);
        assert_eq!(second.exits().spread_tranches(gone), None);
        let said = second.exits().notices();
        assert!(
            said.contains(&format!("spread {gone} not in the book")),
            "{said:?}"
        );
        let file = exits_file(dir.path());
        assert!(file.get("spreads").is_none(), "{file}");
    }

    /// A reopen's gap read reads the stream's provider raw, as the tape it
    /// judges, else on that provider's own basis, the running minute
    /// included: its low noted once against a held stop, never fired nor
    /// suspended, whichever provider streams, raw, split-spinoff only or split.
    #[tokio::test(start_paused = true)]
    async fn a_gap_read_notes_a_cross_on_the_providers_basis() {
        use taji_types::Adjustment::{Raw, Split, SplitSpinoff};
        let (mut tripped, mut expected) = (Vec::new(), Vec::new());
        for (provider, basis) in [
            (taji_alpaca::provider(), Raw),
            (taji_massive::provider(), Raw),
            (taji_databento::provider(), Raw),
            (taji_tradestation::provider(), SplitSpinoff),
            (taji_ibkr::provider(), Split),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let forming = MINUTE;
            let store = crate::hub::store::Store::new(dir.path().join("store"));
            crate::hub::tests::stored_minutes_on(&store, "AMD", &[forming], provider, basis);
            // The store covers the gap: no vendor is asked.
            let hub = Hub::sourced(
                vec![(
                    taji_alpaca::provider(),
                    FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
                )],
                crate::hub::tests::alpaca_on("http://127.0.0.1:9"),
                tokio::runtime::Handle::current(),
                store,
            );
            hub.serve_ticks();
            crate::hub::tests::hold_in(&hub, forming);
            if provider == taji_massive::provider() {
                crate::hub::tests::linked_on(
                    &hub,
                    taji_massive::provider(),
                    BTreeMap::from([(
                        taji_brokerage::InstrumentClass::Equity,
                        Some(crate::hub::grants::ClassGrant {
                            access: Some(taji_brokerage::Access::History),
                            ..Default::default()
                        }),
                    )]),
                );
            }
            if provider != taji_alpaca::provider() {
                hub.seat(provider, Arc::new(crate::hub::tests::FakeHistory::new()));
            }
            let root = TradingRoot::boot(&config(dir.path(), &["SIM"], hub))
                .await
                .expect("the sim arms");
            hold_shares(&root, "SIM", 1).await;
            let exits = root.exits();
            exits
                .hold(
                    "SIM",
                    "AMD",
                    vec![stop(95)],
                    Bind::Fresh(OrderSource::Human),
                )
                .expect("the stream opens");
            held_since(exits, "AMD", MINUTE - 60);
            exits.lapsed(&amd_key(), "socket closed", "reopening");
            let mut heard = exits.subscribe();

            reopen(exits, provider).await;
            let said = until_noted(&mut heard).await;
            let notes = said.into_iter().filter(|f| f.contains("during a feed gap"));
            tripped.push((provider, notes.collect::<Vec<_>>()));
            expected.push((
                provider,
                vec![noted(&stop(95), &OrderSource::Human, forming)],
            ));
            assert!(
                exits_sent(&root, "SIM").is_empty(),
                "{provider:?}: the gap fired"
            );
            assert!(
                suspended(exits).is_empty(),
                "{provider:?}: the gap suspended"
            );
        }
        assert_eq!(tripped, expected, "one note each, at the window's open");
    }

    /// A stream's task that falls further behind than the hub keeps reads
    /// the rows it lost as a gap: a cross only they could show is noted,
    /// never fired.
    #[tokio::test]
    async fn a_lagged_stream_reads_what_it_lost_as_a_gap() {
        let dir = tempfile::tempdir().unwrap();
        let alpaca = taji_alpaca::provider();
        let forming = MINUTE;
        let store = crate::hub::store::Store::new(dir.path().join("store"));
        crate::hub::tests::stored_minutes_on(&store, "AMD", &[forming], alpaca, Adjustment::Raw);
        let hub = Hub::sourced(
            vec![(
                alpaca,
                FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
            )],
            crate::hub::tests::alpaca_on("http://127.0.0.1:9"),
            tokio::runtime::Handle::current(),
            store,
        );
        let slot = hub.serve_ticks();
        crate::hub::tests::hold_in(&hub, forming);
        let root = TradingRoot::boot(&config(dir.path(), &["SIM"], hub))
            .await
            .expect("the sim arms");
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        (exits.hold(
            "SIM",
            "AMD",
            vec![stop(95)],
            Bind::Fresh(OrderSource::Human),
        ))
        .expect("the stream opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();

        // Sent with no await between: the stream's task reads none of them yet.
        let tx = upstream(&slot).await;
        for _ in 0..200 {
            tx.send(amd_tick(alpaca, 100.0, forming + 1, Some(false)))
                .unwrap();
        }
        let said = until_noted(&mut heard).await;
        assert!(
            said.contains(&noted(&stop(95), &OrderSource::Human, forming)),
            "{said:?}"
        );
        assert!(exits_sent(&root, "SIM").is_empty(), "the gap fired");
    }

    /// The frames heard until one notes a cross in a feed gap.
    async fn until_noted(heard: &mut broadcast::Receiver<ModelEvent>) -> Vec<String> {
        let mut said = Vec::new();
        settle("a gap's cross noted", || {
            said.extend(failures(heard));
            said.iter().any(|s| s.contains(" during a feed gap at "))
        })
        .await;
        said
    }

    /// The note of `level`'s cross at `time`, read in a feed gap's bars.
    fn noted(level: &SupervisedLevel, owner: &OrderSource, time: i64) -> String {
        let what = level_latch("SIM", owner, "AMD", level).what;
        format!(
            "{what}'s prints crossed {} during a feed gap at {}; not fired, still watching",
            level.level,
            utc(time)
        )
    }

    /// `AMD` held on a root over a hub reading Databento off `vendor`, its
    /// stream lapsed since [`in_session`]: the next [`reopen`] buys the gap. A
    /// stop at `level`, held since before the gap.
    async fn lapsed_on_databento(
        dir: &Path,
        vendor: Arc<dyn taji_brokerage::traits::HistoricalData>,
        level: i64,
        ceiling: Decimal,
    ) -> (Arc<TradingRoot>, Arc<Hub>) {
        crate::hub::budget::set_device_at(dir, ceiling).expect("a ceiling");
        // Databento streams no equity trades: TradeStation's stream lapses,
        // its reopen's prints Databento's.
        let hub = crate::hub::tests::tiered(
            dir,
            [taji_databento::provider(), taji_tradestation::provider()],
            Some(taji_brokerage::Access::Realtime),
        );
        hub.serve_ticks();
        hub.seat(taji_databento::provider(), vendor);
        let root = TradingRoot::boot(&config(dir, &["SIM"], hub.clone()))
            .await
            .expect("the sim arms");
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(level)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        exits.lapsed(&amd_key(), "socket closed", "reopening");
        exits
            .streams()
            .get_mut(&amd_key())
            .expect("registered")
            .lapsed_at = Some((in_session(), "socket closed".into()));
        held_since(exits, "AMD", in_session() - 60);
        (root, hub)
    }

    /// Every level held on `symbol` as if first held, and watched, from `at`.
    fn held_since(exits: &Exits, symbol: &str, at: i64) {
        let mut held = exits.lock();
        let owners = &mut held.get_mut(symbol).expect("held").owners;
        for (_, levels, _) in owners.values_mut() {
            for held in levels {
                (held.at, held.from, held.first) = (at, at, false);
            }
        }
    }

    /// Ten minutes before the newest regular close already past: a gap read
    /// from there keeps its bars at any hour, a read cutting to the session.
    fn in_session() -> i64 {
        let now = taji_types::clock::now().as_second();
        (0..10)
            .find_map(|days| {
                crate::hub::equity_bounds(EquitySession::Regular, now - days * 86_400)
                    .filter(|&(_, close)| close <= now)
            })
            .map(|(_, close)| close - 600)
            .expect("a session in ten days")
    }

    /// A metered gap read is a real buy: its pull carries the vendor's quote,
    /// so spend moves.
    #[tokio::test]
    async fn a_metered_gap_read_records_its_cost() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = Arc::new(crate::hub::fake::FakeHistory::new());
        let (root, hub) = lapsed_on_databento(dir.path(), vendor.clone(), 1, Decimal::TEN).await;
        hold_shares(&root, "SIM", 1).await;
        let mut heard = root.exits().subscribe();

        reopen(root.exits(), taji_databento::provider()).await;

        settle("the gap was bought", || vendor.asked().len() == 1).await;
        assert_eq!(failures(&mut heard), Vec::<String>::new());
        assert_eq!(crate::hub::tests::spent(&hub), crate::hub::fake::FAKE_COST);
        assert_eq!(exits_sent(&root, "SIM").len(), 0);
    }

    type VendorAnswer<'a, T> = std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a,
        >,
    >;

    /// A vendor that refuses its first `refuse` quotes, then sells a gap that
    /// traded down to 90.
    #[derive(Default)]
    struct Flaky {
        refuse: std::sync::atomic::AtomicUsize,
        reads: std::sync::atomic::AtomicUsize,
        /// Each read answers once the test opens it.
        gate: Option<Arc<tokio::sync::Semaphore>>,
    }

    impl Flaky {
        fn refusing(refuse: usize) -> Arc<Self> {
            Arc::new(Self {
                refuse: refuse.into(),
                ..Self::default()
            })
        }

        fn gated(gate: Arc<tokio::sync::Semaphore>) -> Arc<Self> {
            Arc::new(Self {
                gate: Some(gate),
                ..Self::default()
            })
        }

        fn reads(&self) -> usize {
            self.reads.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl taji_brokerage::traits::HistoricalData for Flaky {
        fn get_bars(
            &self,
            _item: &taji_brokerage::Subject,
            _timeframe: Timeframe,
            start: i64,
            _end: i64,
        ) -> VendorAnswer<'_, Vec<OHLCV>> {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let gate = self.gate.clone();
            Box::pin(async move {
                if let Some(gate) = gate {
                    let _open = gate.acquire().await;
                }
                Ok(vec![OHLCV {
                    time: start - start % 60 + 60,
                    open: Decimal::new(100, 0),
                    high: Decimal::new(101, 0),
                    low: Decimal::new(90, 0),
                    close: Decimal::new(96, 0),
                    ..OHLCV::default()
                }])
            })
        }

        fn get_bars_adjusted(
            &self,
            item: &taji_brokerage::Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _adjustment: Adjustment,
        ) -> VendorAnswer<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }

        fn fetch_cost(
            &self,
            _item: &taji_brokerage::Subject,
            _timeframe: Timeframe,
            _start: i64,
            _end: i64,
        ) -> VendorAnswer<'_, Decimal> {
            use std::sync::atomic::Ordering::Relaxed;
            let refused = self
                .refuse
                .try_update(Relaxed, Relaxed, |left| left.checked_sub(1))
                .is_ok();
            Box::pin(async move {
                if refused {
                    return Err(taji_brokerage::BrokerageError::Provider("down".into()));
                }
                Ok(Decimal::ONE)
            })
        }
    }

    /// A gap read that fails is framed once and never asked again; a live
    /// print through the stop after it fires; nothing was bought unpriced.
    #[tokio::test]
    async fn a_failed_gap_read_is_framed_once_never_retried() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = Flaky::refusing(1);
        let (root, hub) = lapsed_on_databento(dir.path(), vendor.clone(), 95, Decimal::TEN).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let mut heard = exits.subscribe();
        let said = |heard: &mut broadcast::Receiver<ModelEvent>| {
            failures(heard)
                .iter()
                .filter(|err| err.contains("the gap on equity:AMD was not read"))
                .count()
        };

        reopen(exits, taji_databento::provider()).await;
        let mut heard_once = 0;
        settle("the failed read framed", || {
            heard_once += said(&mut heard);
            heard_once == 1
        })
        .await;
        exits
            .judged(
                &amd_key(),
                amd_print(taji_databento::provider(), 100.0, now()),
            )
            .await;
        drained(&root, "SIM").await;
        assert_eq!(said(&mut heard), 0, "said once, never asked again");
        assert_eq!(vendor.reads(), 0, "no unpriced buy");
        assert_eq!(crate::hub::tests::spent(&hub), Decimal::ZERO);
        assert!(exits_sent(&root, "SIM").is_empty());

        exits
            .judged(
                &amd_key(),
                amd_print(taji_databento::provider(), 90.5, live_second()),
            )
            .await;
        the_exit(&root, "SIM").await;
    }

    /// AMD's stream back on `provider`: its first update after the lapse, a
    /// print at 100 now, which reads the gap in a task of its own.
    async fn reopen(exits: &Exits, provider: ProviderId) {
        (exits.judged(&amd_key(), amd_print(provider, 100.0, now()))).await;
    }

    fn now() -> i64 {
        taji_types::clock::now().as_second()
    }

    /// A stop placed while the stream was down is noted only on the gap's
    /// bars from its hold: the minute that traded through before it existed
    /// spares it.
    #[tokio::test(start_paused = true)]
    async fn a_level_placed_during_a_lapse_spares_the_bars_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = Flaky::refusing(0);
        let (root, _hub) = lapsed_on_databento(dir.path(), vendor.clone(), 50, Decimal::TEN).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("moved");
        // The second the gap's one bar, its second minute, ended.
        held_since(exits, "AMD", in_session() + 2 * 60);

        let mut heard = exits.subscribe();
        reopen(exits, taji_databento::provider()).await;
        settle("the gap was read", || vendor.reads() == 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(exits_sent(&root, "SIM").is_empty());
        let said = failures(&mut heard);
        assert!(
            !said.iter().any(|s| s.contains("during a feed gap")),
            "{said:?}"
        );
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])]
        );
    }

    /// A reopen reads its gap in a task of its own: the stream's next live
    /// print never waits on the vendor. A stop re-held at a new quantity
    /// during the lapse is the same stop: its cross in the gap is noted.
    #[tokio::test]
    async fn a_reopen_reads_its_gap_apart_and_notes_the_cross_of_a_stop_re_held_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let vendor = Flaky::gated(gate.clone());
        let (root, _hub) = lapsed_on_databento(dir.path(), vendor.clone(), 95, Decimal::TEN).await;
        hold_shares(&root, "SIM", 2).await;
        let exits = root.exits();
        let mut heard = exits.subscribe();
        let two = SupervisedLevel {
            qty: Decimal::TWO,
            ..stop(95)
        };
        exits
            .hold("SIM", "AMD", vec![two], Bind::Keep)
            .expect("re-held");

        let reopened = tokio::time::timeout(HANG, reopen(exits, taji_databento::provider())).await;
        assert!(reopened.is_ok(), "the reopen waited on its gap read");
        gate.add_permits(1);
        settle("the gap was read", || vendor.reads() == 1).await;
        let said = until_noted(&mut heard).await;

        assert!(exits_sent(&root, "SIM").is_empty());
        assert!(suspended(exits).is_empty());
        assert!(
            said.iter()
                .any(|s| s.contains("'s prints crossed 95 during a feed gap")),
            "{said:?}"
        );
    }

    /// SIM holding one AMD under `owner`'s stop at 95.
    async fn one_under_a_stop(dir: &Path, owner: OrderSource) -> Arc<TradingRoot> {
        let root = root(dir, &["SIM"], &FakeStream::new()).await;
        hold_shares(&root, "SIM", 1).await;
        (root.exits())
            .hold("SIM", "AMD", vec![stop(95)], Bind::Fresh(owner))
            .expect("the feed opens");
        root
    }

    /// A replaced root's exits judged on while something still held it.
    /// Quiesced, a print through a held stop or a net through a spread's
    /// sends nothing, the level stays held and `exits.json` is not rewritten.
    #[tokio::test]
    async fn quiet_exits_judge_nothing_and_leave_their_file_as_saved() {
        let saved = |dir: &Path| std::fs::read(dir.join("exits.json")).expect("saved");
        {
            let dir = tempfile::tempdir().unwrap();
            let root = one_under_a_stop(dir.path(), OrderSource::Human).await;
            let exits = root.exits();
            held_since(exits, "AMD", MINUTE - 60);
            let before = saved(dir.path());

            exits.quiesce();
            print(exits, 94.0, MINUTE).await;
            drained(&root, "SIM").await;

            assert!(exits_sent(&root, "SIM").is_empty(), "nothing placed");
            assert_eq!(exits.held("SIM", "AMD").len(), 1, "the level stays held");
            assert_eq!(saved(dir.path()), before, "a level's");
        }
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let exits = vec![tranche(None, 240)];
        let (root, id) = credit_vertical(dir.path(), &nets, &journal(), exits, Clock::Wall).await;
        assert_eq!(row(&root, id).state, TrancheState::Supervised);
        let before = saved(dir.path());

        root.exits().quiesce();
        quote(root.exits(), &nets, &SHORT, 300, 310).await;
        quote(root.exits(), &nets, &LONG, 50, 60).await;

        assert!(exits_sent(&root, "SIM").is_empty(), "no close sent");
        assert_eq!(saved(dir.path()), before, "a spread's");
    }

    /// An activation whose rule passed as the root went quiet is framed
    /// failed and places nothing, and `exits.json` stays as it was.
    #[tokio::test]
    async fn a_quiet_exits_fires_no_held_activation() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let id = held_spy(&root, "SIM").await;
        let mut heard = root.exits().subscribe();
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *root.exits().fire_gate.lock().unwrap() = Some(gate.clone());
        let exits = root.exits().clone();
        let firing = tokio::spawn(async move { rule_print(&exits, 4_999.0, next_open()).await });
        settle("the rule passed", || {
            !root.exits().holds_activation("SIM", id)
        })
        .await;
        let saved = std::fs::read(dir.path().join("exits.json")).expect("saved");

        root.exits().quiesce();
        gate.add_permits(1);
        firing.await.unwrap();
        drained(&root, "SIM").await;

        assert!(sent_spy(&root, "SIM").is_empty(), "nothing sent");
        let failed = failures(&mut heard);
        assert!(
            failed.iter().any(|f| f
                == &format!(
                    "held activation {id} on SIM was not sent: its root is being replaced"
                )),
            "{failed:?}"
        );
        assert_eq!(std::fs::read(dir.path().join("exits.json")).unwrap(), saved);
    }

    /// A save of `exits.json` that fails is framed once, however often it fails
    /// again, and what Taji holds is written once the file takes it.
    #[tokio::test(start_paused = true)]
    async fn a_failed_save_is_said_once_and_written_once_the_file_takes_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let mut heard = root.exits().subscribe();
        let file = dir.path().join("exits.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).expect("a folder no file is renamed over");
        held_over_a_hundred(&root).await;
        tokio::time::sleep(Duration::from_secs(20)).await;
        let said = failures(&mut heard);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("exits.json did not save"), "{said:?}");

        std::fs::remove_dir(&file).expect("the folder is still empty");
        tokio::time::sleep(Duration::from_secs(10)).await;
        let levels = &exits_file(dir.path())["AMD"]["SIM|human"]["levels"];
        assert_eq!(levels.as_array().map(Vec::len), Some(1), "{levels}");
    }

    /// `account`'s AMD net moved by `qty` at market (a sell negative), once
    /// the book shows `to`.
    async fn trade_shares(root: &Arc<TradingRoot>, account: &str, qty: i64, to: i64) {
        let model = crate::model::TradingModel::boot(root, account);
        model.mark("AMD", Decimal::new(100, 0), taji_types::clock::now());
        let side = if qty < 0 { Side::Sell } else { Side::Buy };
        model
            .place_at_market(
                &"equity:AMD".parse().unwrap(),
                side,
                Decimal::new(qty.abs(), 0),
                false,
            )
            .await
            .expect("the sim fills at market");
        settle("the book moved", || {
            let net = root
                .read_model()
                .book(account)
                .iter()
                .find(|row| row.symbol() == "AMD")
                .map_or(Decimal::ZERO, |row| row.net);
            net == Decimal::new(to, 0)
        })
        .await;
    }

    /// A sell limit of `qty` AMD far above the market, resting on `account`:
    /// its id.
    async fn rest_sell(root: &Arc<TradingRoot>, account: &str, qty: i64) -> Uuid {
        let placed = root
            .place_working(
                HumanOrder {
                    hedge_ref: None,
                    account: account.to_string(),
                    ref_price: Decimal::new(100, 0),
                    ref_price_asof: taji_types::clock::now(),
                    kind: OrderKind::Order {
                        instrument: intent::Instrument::Equity {
                            symbol: "AMD".into(),
                        },
                        side: Side::Sell,
                        qty: Decimal::new(qty, 0),
                        entry: Some(intent::Exec::Limit(Decimal::new(200, 0))),
                        exits: vec![],
                        tif: Tif::Day,
                        session: EquitySession::Regular,
                        notional: None,
                        effect: None,
                        constraints: None,
                        chase: None,
                    },
                }
                .compose(),
            )
            .await
            .expect("the root answers");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        placed.intent_id
    }

    /// Defect 1: a stop tripping while the user's own sell rests sells what
    /// that sell leaves and no more; both filling would leave the account
    /// short. What rests is its quantity less its own fills, no other sell's.
    #[tokio::test]
    async fn a_stop_never_sells_what_a_working_sell_covers() {
        // The shares bought, sold before, resting to sell and filled of those.
        for (case, bought, sold, rests, filled, sent) in [
            ("it covers all", 1, 0, 1, 0, None),
            ("another sell filled", 2, 1, 1, 0, None),
            ("it is partly filled", 3, 0, 2, 1, Some(Decimal::ONE)),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let vendor = FakeStream::new();
            let root = root(dir.path(), &["SIM"], &vendor).await;
            hold_shares(&root, "SIM", bought).await;
            if sold > 0 {
                trade_shares(&root, "SIM", -sold, bought - sold).await;
            }
            let resting = rest_sell(&root, "SIM", rests).await;
            if filled > 0 {
                fill_part(&root, resting, filled, bought - filled).await;
            }
            let exits = root.exits();
            let level = SupervisedLevel {
                qty: Decimal::new(bought, 0),
                ..stop(95)
            };
            exits
                .hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human))
                .expect("the feed opens");
            held_since(exits, "AMD", MINUTE - 60);
            let mut heard = exits.subscribe();

            print(exits, 94.0, MINUTE).await;
            drained(&root, "SIM").await;

            let qtys: Vec<Decimal> = (exits_sent(&root, "SIM").iter())
                .map(|exit| exit.kind.qty())
                .collect();
            assert_eq!(qtys, Vec::from_iter(sent), "{case}: never short");
            if sent.is_none() {
                let said = failures(&mut heard);
                assert!(
                    said.iter()
                        .any(|err| err.contains("nothing sent") && err.contains("working 1")),
                    "{case}: {said:?}"
                );
            }
        }
    }

    /// `qty` of SIM's resting AMD sell `id` filled at the venue, `left` still
    /// held there, once the book shows it.
    async fn fill_part(root: &Arc<TradingRoot>, id: Uuid, qty: i64, left: i64) {
        use stadium::event::{EventKind, NewEvent};

        let left = Decimal::new(left, 0);
        let sim = root.sim("SIM").expect("a sim-armed account");
        sim.set_positions(
            "SIM",
            vec![taji_brokerage::InstrumentPosition {
                instrument_id: "AMD".into(),
                side_quantity: left,
                avg_entry_price: None,
                current_price: None,
            }],
        );
        let fill = EventKind::LegFilled {
            intent_id: id,
            broker: "sim".into(),
            order_id: format!("seed-{id}"),
            instrument_id: "AMD".into(),
            side: Side::Sell,
            price: Decimal::new(200, 0),
            quantity: Decimal::new(qty, 0),
            fee: None,
            fee_in_kind: None,
            execution_id: "part".into(),
            fill_source: taji_brokerage::FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        (root.seed(&[NewEvent::new("SIM", root.now(), fill)]).await)
            .expect("the journal takes the fill");
        settle("the book holds the fill", || net(root, "SIM") == left).await;
    }

    /// A take's exit is still out (its POST answers late) when the other
    /// tranche's stop trips: the stop sends nothing over the share the take
    /// already sells.
    #[tokio::test]
    async fn a_stop_never_sells_what_an_in_flight_take_covers() {
        let dir = tempfile::tempdir().unwrap();
        let (gate, root) = slow_root(dir.path()).await;
        // The buy's answer alone goes through.
        gate.open.add_permits(1);
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits().clone();
        let take = SupervisedLevel {
            tranche_id: "a".into(),
            ..target(105)
        };
        let stop = SupervisedLevel {
            tranche_id: "b".into(),
            ..stop(95)
        };
        exits
            .hold(
                "SIM",
                "AMD",
                vec![take, stop],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(&exits, "AMD", MINUTE - 60);
        let taking = tokio::spawn({
            let exits = exits.clone();
            async move { print(&exits, 106.0, MINUTE).await }
        });
        settle("the take is out", || {
            exits.held("SIM", "AMD").iter().all(|(_, l)| l.len() == 1)
        })
        .await;
        print(&exits, 94.0, MINUTE + 60).await;
        gate.open.add_permits(tokio::sync::Semaphore::MAX_PERMITS);
        taking.await.unwrap();
        drained(&root, "SIM").await;

        let sent = exits_sent(&root, "SIM");
        assert_eq!(sent.len(), 1, "one exit for one share: {sent:?}");
        assert!(matches!(
            sent[0].kind,
            OrderKind::Order {
                side: Side::Sell,
                ..
            }
        ));
    }

    /// Two owners' stops on one share trip on two prints judged at once: one
    /// exit is sent.
    #[tokio::test]
    async fn two_owners_stops_tripping_on_concurrent_prints_send_once() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let agent = OrderSource::Agent("claude".into());
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        exits
            .hold("SIM", "AMD", vec![stop(94)], Bind::Fresh(agent))
            .expect("the same feed");
        held_since(exits, "AMD", MINUTE - 60);

        tokio::join!(print(exits, 94.5, MINUTE), print(exits, 93.0, MINUTE));
        drained(&root, "SIM").await;

        assert_eq!(exits_sent(&root, "SIM").len(), 1, "never short");
    }

    /// A stand-in for `caffeinate` or `systemd-inhibit` that records its
    /// arguments and pid, then waits.
    #[cfg(unix)]
    fn fake_caffeinate(dir: &Path) -> PathBuf {
        let program = dir.join("caffeinate");
        let script = format!(
            "#!/bin/sh\necho \"$@\" > {0}/args\necho $$ > {0}/pid\nexec sleep 60\n",
            dir.display()
        );
        taji_plugin::script::write_script(&program, &script);
        program
    }

    #[cfg(unix)]
    fn alive(pid: &str) -> bool {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    /// The kernel keeps the computer from idle sleep while it holds a level,
    /// with no window: `-i` (Linux: idle and sleep), tied to this process,
    /// taken on the first hold and dropped when the last is released.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_held_level_keeps_the_computer_awake_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let exits = root.exits();
        exits.keep_awake_with(&fake_caffeinate(scratch.path()));
        hold_shares(&root, "SIM", 1).await;
        assert!(!scratch.path().join("args").exists(), "nothing held yet");

        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        settle("the assertion is taken", || {
            std::fs::read_to_string(scratch.path().join("pid")).is_ok_and(|pid| !pid.is_empty())
        })
        .await;
        let args = std::fs::read_to_string(scratch.path().join("args")).unwrap();
        let me = std::process::id();
        #[cfg(target_os = "linux")]
        let want = format!(
            "--what=idle:sleep --who=Taji --why={WHY} --mode=block tail --pid={me} -f /dev/null"
        );
        #[cfg(not(target_os = "linux"))]
        let want = format!("-i -w {me}");
        assert_eq!(args.trim(), want);
        let pid = std::fs::read_to_string(scratch.path().join("pid"))
            .unwrap()
            .trim()
            .to_string();
        assert!(alive(&pid), "held while the level is");

        exits.release("SIM", &OrderSource::Human, "AMD");
        assert!(!alive(&pid), "dropped with the last level");
    }

    /// What Quit names as stopping with Taji: each level held, on its
    /// account's alias; nothing once released.
    #[tokio::test]
    async fn holding_names_each_level_on_its_alias() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let exits = root.exits();
        let alias = |account: &str| format!("{account}-main");
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), target(120)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        assert_eq!(
            root.holding(&alias),
            ["AMD stop 95 on SIM-main", "AMD take 120 on SIM-main"]
        );

        exits.release("SIM", &OrderSource::Human, "AMD");
        assert!(root.holding(&alias).is_empty());
    }

    /// A tranche closes the combos every leg holds clear of what the book
    /// works. A buy of the short put resting over its one contract, the legs
    /// no longer form the vertical: nothing is sent, the tranche fails naming
    /// the leg, and the position stays flagged. One worked on each leg, by an
    /// order on each or by one of the spread, one combo less is sent.
    #[tokio::test]
    async fn a_spread_close_sends_the_combos_every_leg_holds() {
        // A resting order's leg, side, limit and reference price, cents.
        let leg = |contract: &str, side, limit, ref_price| HumanOrder {
            hedge_ref: None,
            account: "SIM".into(),
            ref_price: Decimal::new(ref_price, 2),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: intent::Instrument::of_symbol(contract).expect("OCC"),
                side,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Limit(Decimal::new(limit, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Close),
                constraints: None,
                chase: None,
            },
        };
        // The vertical bought back at 0.05, under any price here.
        let mut back = vertical(vec![]);
        if let OrderKind::Spread { legs, qty, net, .. } = &mut back.kind {
            for leg in legs {
                leg.side = match leg.side {
                    Side::Buy => Side::Sell,
                    Side::Sell => Side::Buy,
                };
                leg.effect = Some(PositionIntentEffect::Close);
            }
            (*qty, *net) = (Decimal::ONE, NetPrice::Debit(Decimal::new(5, 2)));
        }
        for (case, qty, resting, sent) in [
            (
                "the short leg's one worked",
                Decimal::ONE,
                vec![leg(&SHORT, Side::Buy, 1, 2)],
                None,
            ),
            (
                "one of two worked on each leg",
                Decimal::TWO,
                vec![
                    leg(&SHORT, Side::Buy, 1, 1),
                    leg(&LONG, Side::Sell, 500, 500),
                ],
                Some(Decimal::ONE),
            ),
            (
                "one of three worked as the spread",
                Decimal::new(3, 0),
                vec![back],
                Some(Decimal::TWO),
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let nets = Arc::new(Nets::default());
            let exits = vec![Tranche {
                qty,
                ..tranche(None, 240)
            }];
            let (root, id) =
                credit_vertical(dir.path(), &nets, &journal(), exits, Clock::Wall).await;
            for order in resting {
                let placed = (root.place_working(order.compose()).await).expect("the root answers");
                assert!(
                    matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
                    "{placed:?}"
                );
            }
            quote(root.exits(), &nets, &LONG, 50, 60).await;
            quote(root.exits(), &nets, &SHORT, 300, 310).await;
            settle("the stop tripped", || {
                row(&root, id).state != TrancheState::Supervised
            })
            .await;

            if let Some(combos) = sent {
                let close = the_close(&root, id).await;
                let OrderKind::Spread { qty, .. } = close.kind else {
                    panic!("{close:?}");
                };
                assert_eq!(qty, combos, "the combos every leg holds");
            } else {
                let tripped = row(&root, id);
                assert_eq!(tripped.state, TrancheState::Failed, "{tripped:?}");
                let note = tripped.note.unwrap_or_default();
                assert!(note.contains(SHORT.as_str()), "{note}");
                assert!(exits_sent(&root, "SIM").is_empty(), "nothing sent");
            }
        }
    }

    /// An equity trades and quotes source of `facts`, streaming each as
    /// `facts.live_access` says.
    struct Relay(&'static crate::hub::plugin::Facts);

    #[async_trait::async_trait]
    impl crate::hub::plugin::Source for Relay {
        fn facts(&self) -> &'static crate::hub::plugin::Facts {
            self.0
        }

        fn seat(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Seated> {
            None
        }

        async fn probe(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &crate::hub::plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::NoSource(self.0.id.into()))
        }
    }

    /// A root over a hub whose only linked source is [`Relay`] of `facts`.
    async fn relay_root(dir: &Path, facts: &'static crate::hub::plugin::Facts) -> Arc<TradingRoot> {
        let (mut sources, _) = crate::hub::Vendors::builtin().seat();
        sources.push(Arc::new(Relay(facts)));
        let relay = ProviderId::register(facts.id).unwrap();
        let hub = Hub::sourced(
            vec![(relay, FakeStream::new())],
            sources,
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.serve_ticks();
        TradingRoot::boot(&config(dir, &["SIM"], hub))
            .await
            .expect("the sim arms")
    }

    /// A stop is refused, nothing held, where no live source an exit may ride
    /// streams what it reads: a feed seated delayed, of the position's symbol
    /// or another; the one linked source declaring its live reads 900 s late;
    /// or a plugin's process, though its manifest declares `delay_s = 0`.
    #[tokio::test]
    async fn a_hold_with_no_live_source_is_refused_and_holds_nothing() {
        use crate::hub::plugin::Facts;
        use crate::hub::products::Span;
        use taji_brokerage::data_request::Access;
        const LATE: Access = Access::Delayed { late_s: 900 };
        static LATE_RELAY: Facts = Facts {
            id: "exits-relay",
            reads: &[
                (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
                (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
            ],
            live_access: &[
                (InstrumentClass::Equity, DataProduct::Trades, LATE),
                (InstrumentClass::Equity, DataProduct::Quotes, LATE),
            ],
            permits: 2,
            ..Facts::NONE
        };
        static PROCESS_RELAY: Facts = Facts {
            id: "exits-process",
            reads: &[
                (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
                (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
            ],
            live_access: &[
                (
                    InstrumentClass::Equity,
                    DataProduct::Trades,
                    Access::Realtime,
                ),
                (
                    InstrumentClass::Equity,
                    DataProduct::Quotes,
                    Access::Realtime,
                ),
            ],
            permits: 2,
            process: true,
            ..Facts::NONE
        };
        let dirs: [_; 4] = std::array::from_fn(|_| tempfile::tempdir().unwrap());
        let delayed = root(dirs[0].path(), &["SIM"], &FakeStream::new()).await;
        delayed_equities(delayed.hub());
        let (on_spx, _slot) = spx_root(dirs[1].path(), &["SIM"]).await;
        on_spx.hub().seat_grants(
            taji_tradestation::provider(),
            BTreeMap::from([(
                InstrumentClass::Index,
                Some(crate::hub::grants::ClassGrant {
                    access: Some(LATE),
                    ..Default::default()
                }),
            )]),
        );
        let late = "only a delayed source streams it";
        for (case, root, level, words) in [
            ("a delayed feed", delayed, stop(95), vec!["AMD", "delayed"]),
            ("SPX's delayed", on_spx, le_tick(5800), vec![late]),
            (
                "a source declaring a delay",
                relay_root(dirs[2].path(), &LATE_RELAY).await,
                stop(95),
                vec![late],
            ),
            (
                "a plugin's process",
                relay_root(dirs[3].path(), &PROCESS_RELAY).await,
                stop(95),
                vec!["a plugin's process feeds no stream an order acts on"],
            ),
        ] {
            let exits = root.exits();
            let fresh = Bind::Fresh(OrderSource::Human);
            let held = exits.hold("SIM", "AMD", vec![level.clone()], fresh);
            let Err(TradingError::NoSource(why)) = held else {
                panic!("{case}: held with no live source: {held:?}");
            };
            assert!(words.iter().all(|w| why.contains(w)), "{case}: {why}");
            assert!(exits.held("SIM", "AMD").is_empty(), "{case}");
            assert!(exits.lock().is_empty(), "{case}: no entry");
            assert!(exits.bindings().is_empty(), "{case}: no binding");
            assert!(exits.streams().is_empty(), "{case}: no stream");
            let rows = exits.node()["rows"].clone();
            assert!(rows.as_array().is_some_and(Vec::is_empty), "{case}: {rows}");
            assert!(
                exits.feed_check("AMD", &[level]).is_err(),
                "{case}: the arm's check agrees"
            );
        }
    }

    /// Alpaca's equities seated delayed only, or live again.
    fn delayed_equities(hub: &Hub) {
        equities_on(
            hub,
            taji_brokerage::data_request::Access::Delayed { late_s: 900 },
        );
    }

    fn equities_on(hub: &Hub, access: taji_brokerage::data_request::Access) {
        hub.seat_grants(
            taji_alpaca::provider(),
            BTreeMap::from([(
                taji_brokerage::InstrumentClass::Equity,
                Some(crate::hub::grants::ClassGrant {
                    access: Some(access),
                    ..Default::default()
                }),
            )]),
        );
    }

    /// A stream whose only source turned delayed is never reopened onto it:
    /// it stays lapsed, nothing judged, until a live source answers a later
    /// reopen; then the first live print through fires.
    #[tokio::test(start_paused = true)]
    async fn a_reopen_onto_a_delayed_only_source_stays_lapsed_until_a_live_one() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        held_since(exits, "AMD", MINUTE - 60);
        let amd = upstream(&slot).await;

        delayed_equities(root.hub());
        *slot.lock().unwrap() = None;
        amd.send(amd_tick(taji_alpaca::provider(), 94.0, MINUTE, Some(true)))
            .unwrap();
        settle("lapsed", || {
            exits.streams()[&amd_key()].state != StreamState::Opening
        })
        .await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(
            slot.lock().unwrap().is_none(),
            "reopened onto a delayed source"
        );
        assert!(
            matches!(exits.streams()[&amd_key()].state, StreamState::Lapsed(_)),
            "still lapsed"
        );
        assert!(
            exits_sent(&root, "SIM").is_empty(),
            "a delayed print judged"
        );

        equities_on(root.hub(), taji_brokerage::data_request::Access::Realtime);
        // The next reopen waits out its doubled backoff.
        let mut live = None;
        settle("reopened onto the live source", || {
            live = slot.lock().unwrap().clone();
            live.is_some()
        })
        .await;
        let live = live.expect("reopened onto the live source");
        live.send(amd_tick(
            taji_alpaca::provider(),
            94.0,
            MINUTE + 120,
            Some(false),
        ))
        .unwrap();
        the_exit(&root, "SIM").await;
    }

    /// A crash after a trip's latch is written and before its submit: the
    /// relaunch frames it `unresolved`, sends nothing and holds its tranche
    /// again, the level suspended.
    #[tokio::test]
    async fn a_crash_between_latch_and_submit_is_unresolved_at_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&first, "SIM", 1).await;
        first
            .exits()
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(first.exits(), "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *first.exits().exit_gate.lock().unwrap() = Some(gate);
        let exits = first.exits().clone();
        let firing = tokio::spawn(async move { print(&exits, 94.0, MINUTE).await });
        settle("the latch is written", || {
            exits_file(dir.path())["fired"]
                .as_object()
                .is_some_and(|fired| !fired.is_empty())
        })
        .await;
        // The crash: nothing past the latch runs or is written.
        first.exits().quiesce();
        firing.abort();
        drop(first);

        let vendor = FakeStream::new();
        let second = root(dir.path(), &["SIM"], &vendor).await;
        let said = second.exits().notices();
        assert!(
            said.iter().any(|err| err
                .starts_with("unresolved: held run stop AMD on SIM for human was decided as")),
            "{said:?}"
        );
        drained(&second, "SIM").await;
        assert!(exits_sent(&second, "SIM").is_empty(), "never sent");
        assert_eq!(
            second.exits().held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])],
            "held again"
        );
        let why = (second.exits())
            .suspension("SIM", "AMD", "run", Leg::Stop)
            .expect("suspended");
        assert!(
            why.contains("was not confirmed when Taji closed; move or close it"),
            "{why}"
        );
        assert!(!second.exits().in_flight("SIM", "AMD"), "framed, so done");
    }

    /// A release that ends the symbol's feed while a trip's submit is out
    /// never drops that submit: its latch clears on the answer, so nothing
    /// waits on it for good.
    #[tokio::test(start_paused = true)]
    async fn a_release_mid_submit_never_strands_its_latch() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits().clone();
        let keep = SupervisedLevel {
            tranche_id: "keep".into(),
            ..stop(80)
        };
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), keep],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(&exits, "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *exits.exit_gate.lock().unwrap() = Some(gate.clone());
        (upstream(&slot).await)
            .send(amd_tick(taji_alpaca::provider(), 94.0, MINUTE, Some(false)))
            .unwrap();
        settle("tripped", || exits.in_flight("SIM", "AMD")).await;

        // The last level gone, the symbol's stream task is aborted.
        exits.release("SIM", &OrderSource::Human, "AMD");
        tokio::time::sleep(Duration::from_millis(100)).await;
        gate.add_permits(1);
        settle("answered", || !exits.in_flight("SIM", "AMD")).await;
        assert_eq!(exits_sent(&root, "SIM").len(), 1);
    }

    /// An exit is in flight from its trip to its submit's answer, on its own
    /// account and symbol alone.
    #[tokio::test]
    async fn an_exit_is_in_flight_from_its_trip_to_its_answer() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM", "SIM0000"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits().clone();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(&exits, "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *exits.exit_gate.lock().unwrap() = Some(gate.clone());
        assert!(!exits.in_flight("SIM", "AMD"));

        let firing = tokio::spawn({
            let exits = exits.clone();
            async move { print(&exits, 94.0, MINUTE).await }
        });
        settle("tripped", || exits.in_flight("SIM", "AMD")).await;
        assert!(!exits.in_flight("SIM0000", "AMD"));
        assert!(!exits.in_flight("SIM", "MSFT"));
        gate.add_permits(1);
        firing.await.expect("the print is worked");
        assert!(!exits.in_flight("SIM", "AMD"));
        assert_eq!(exits_sent(&root, "SIM").len(), 1);
    }

    /// One account's close waiting on its answer holds nothing else up on
    /// its feed: another account's stop there trips on the next print.
    #[tokio::test]
    async fn a_close_waiting_on_its_answer_never_holds_up_its_feed() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM", "SIM0000"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        hold_shares(&root, "SIM0000", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits().clone();
        for (account, level) in [("SIM", stop(95)), ("SIM0000", stop(90))] {
            (exits.hold(account, "AMD", vec![level], Bind::Fresh(OrderSource::Human)))
                .expect("the feed opens");
        }
        held_since(&exits, "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *exits.exit_gate.lock().unwrap() = Some(gate.clone());
        let tx = upstream(&slot).await;
        let alpaca = taji_alpaca::provider();
        tx.send(amd_tick(alpaca, 94.0, MINUTE, Some(false)))
            .unwrap();
        settle("the first tripped", || exits.in_flight("SIM", "AMD")).await;

        tx.send(amd_tick(alpaca, 89.0, MINUTE + 1, Some(false)))
            .unwrap();
        settle("the second tripped while the first waits", || {
            exits.in_flight("SIM0000", "AMD")
        })
        .await;
        gate.add_permits(2);
        settle("both answered", || {
            !exits.in_flight("SIM", "AMD") && !exits.in_flight("SIM0000", "AMD")
        })
        .await;
        assert_eq!(exits_sent(&root, "SIM").len(), 1);
        assert_eq!(exits_sent(&root, "SIM0000").len(), 1);
    }

    /// A refused close of the symbol's last level holds it again on a live
    /// stream: the next print through it is judged, and refused again,
    /// suspends it.
    #[tokio::test]
    async fn a_refused_close_of_the_last_level_is_watched_on() {
        let dir = tempfile::tempdir().unwrap();
        let root = double_root(dir.path(), crate::arms::Refuses::Exit).await;
        hold_shares(&root, "SIM", 1).await;
        let slot = root.hub().serve_ticks();
        let exits = root.exits().clone();
        (exits.hold(
            "SIM",
            "AMD",
            vec![stop(95)],
            Bind::Fresh(OrderSource::Human),
        ))
        .expect("the feed opens");
        held_since(&exits, "AMD", MINUTE - 60);
        let stopped = vec![(OrderSource::Human, vec![stop(95)])];
        let tx = upstream(&slot).await;
        let alpaca = taji_alpaca::provider();

        tx.send(amd_tick(alpaca, 94.0, MINUTE, Some(false)))
            .unwrap();
        settle("refused and held again", || {
            exits_sent(&root, "SIM").len() == 1
                && !exits.in_flight("SIM", "AMD")
                && exits.held("SIM", "AMD") == stopped
        })
        .await;
        assert!(exits.streams().contains_key(&amd_key()), "its stream ended");

        tx.send(amd_tick(alpaca, 94.0, MINUTE + 60, Some(false)))
            .unwrap();
        settle("refused twice", || {
            exits.suspension("SIM", "AMD", "run", Leg::Stop).is_some()
        })
        .await;
        assert_eq!(exits_sent(&root, "SIM").len(), 2);
    }

    /// An activation's end that empties what is held while a level's close
    /// is out never costs that level: refused, it is held again.
    #[tokio::test]
    async fn a_refused_close_is_held_again_though_its_symbol_emptied_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let root = double_root(dir.path(), crate::arms::Refuses::Exit).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits().clone();
        (exits.hold(
            "SIM",
            "AMD",
            vec![stop(95)],
            Bind::Fresh(OrderSource::Human),
        ))
        .expect("the feed opens");
        held_since(&exits, "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *exits.exit_gate.lock().unwrap() = Some(gate.clone());
        let firing = tokio::spawn({
            let exits = exits.clone();
            async move { print(&exits, 94.0, MINUTE).await }
        });
        settle("tripped", || exits.in_flight("SIM", "AMD")).await;

        let id = held_spy(&root, "SIM").await;
        exits.held_at(id, MINUTE - 30);
        settle("the wake ended it", || !exits.holds_activation("SIM", id)).await;
        assert!(!exits.lock().contains_key("AMD"), "AMD's entry is kept");
        gate.add_permits(1);
        firing.await.expect("the print is worked");
        settle("answered", || !exits.in_flight("SIM", "AMD")).await;
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])],
            "held again"
        );
    }

    /// Two levels trip on one print and Taji crashes while the first's submit
    /// is out: the relaunch holds both tranches again, suspended, the second
    /// never sized.
    #[tokio::test(start_paused = true)]
    async fn a_crash_holds_again_every_tranche_one_print_tripped() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&first, "SIM", 2).await;
        let two = SupervisedLevel {
            tranche_id: "two".into(),
            ..stop(96)
        };
        first
            .exits()
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), two],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(first.exits(), "AMD", MINUTE - 60);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *first.exits().exit_gate.lock().unwrap() = Some(gate);
        let exits = first.exits().clone();
        let firing = tokio::spawn(async move { print(&exits, 94.0, MINUTE).await });
        settle("both latches are written", || {
            exits_file(dir.path())["fired"]
                .as_object()
                .is_some_and(|fired| fired.len() == 2)
        })
        .await;
        // The first sizes and waits at the gate; the second is not sized.
        tokio::time::sleep(Duration::from_millis(200)).await;
        first.exits().quiesce();
        firing.abort();
        drop(first);

        let vendor = FakeStream::new();
        let second = root(dir.path(), &["SIM"], &vendor).await;
        for tranche in ["run", "two"] {
            let why = (second.exits()).suspension("SIM", "AMD", tranche, Leg::Stop);
            assert!(
                why.is_some_and(|why| why.contains("was not confirmed when Taji closed")),
                "{tranche}: {:?}",
                second.exits().held("SIM", "AMD")
            );
        }
    }

    /// What boot says of a latch left unanswered, whose exit it never sends
    /// again, of a level of an unbound account and of a saved entry that does
    /// not read is `notices` on the exits read, not a frame: a client that
    /// joins long after boot reads all of it.
    #[tokio::test(start_paused = true)]
    async fn boots_notices_are_read_after_the_boot_by_a_late_client() {
        let dir = tempfile::tempdir().unwrap();
        let id = taji_types::ids::mint("test");
        let saved = json!({
            "fired": {id.to_string(): {
                "account": "SIM",
                "what": "held run stop AMD on SIM for human",
                "legs": [["AMD", "Sell", "1"]],
                "spread": null,
            }},
            "AMD": {"GONE|human": {"since": 0, "seen": 0, "levels": [saved(stop(95))]}},
            "TSLA": {"SIM|human": [saved(stop(95))]},
        });
        std::fs::write(dir.path().join("exits.json"), saved.to_string()).unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        // Past any delay a broadcast of them could have had.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(exits_sent(&root, "SIM").is_empty(), "never re-sent");
        let mut late = root.exits().subscribe();
        assert!(failures(&mut late).is_empty(), "nothing is broadcast");

        let node = root.exits().node();
        let said: Vec<String> = serde_json::from_value(node["notices"].clone()).unwrap_or_default();
        let has = |words: &str| said.iter().any(|one| one.contains(words));
        assert!(
            has(&format!(
                "unresolved: held run stop AMD on SIM for human was decided as {id}"
            )),
            "{node}"
        );
        assert!(
            has("on GONE are not worked: the account is not bound"),
            "{node}"
        );
        assert!(has("dropped at boot"), "{node}");
        assert_eq!(
            root.exits().node()["notices"],
            node["notices"],
            "read twice, the same"
        );
        assert!(
            exits_file(dir.path()).get("fired").is_none(),
            "latch cleared once served"
        );
    }

    /// An AMD fill the venue reports that no journal of ours names.
    fn outside(side: Side, at: i64, id: &str) -> taji_brokerage::VenueFill {
        taji_brokerage::VenueFill {
            instrument: intent::Instrument::Equity {
                symbol: "AMD".into(),
            },
            side,
            qty: Decimal::ONE,
            price: Decimal::new(100, 0),
            at,
            order_id: format!("outside-{id}"),
            execution_id: id.into(),
        }
    }

    /// `fills` seated as SIM's day from `since`, polled at `asked` with AMD
    /// listed at `net`, and the book refolded over them.
    async fn read_outside(
        root: &TradingRoot,
        fills: Vec<taji_brokerage::VenueFill>,
        since: i64,
        asked: i64,
        net: i64,
    ) {
        let anchor = crate::read_model::FillsAnchor {
            since: crate::read_model::Since::At(since),
            asked_utc: asked,
            nets: BTreeMap::from([(
                intent::Instrument::Equity {
                    symbol: "AMD".into(),
                },
                (Decimal::new(net, 0), None),
            )]),
        };
        root.read_model()
            .money()
            .set_fills("SIM", Some(fills), Some(anchor));
        root.read_model().refolded("SIM").await;
    }

    /// SIM's reconcile pass has run with no order working, so the next is an
    /// hour away: what a test seats on the venue's side next is not
    /// overwritten. Twice, as a pass its timer began while the first asked
    /// leaves that ask to run after it.
    async fn passed(root: &TradingRoot) {
        for _ in 0..2 {
            root.sighted("SIM").await.expect("a pass");
        }
    }

    /// A venue whose fills read back to `since` answers `fills`, once `gate`
    /// opens; any other read, the day's, answers none, as a venue does whose
    /// fills fell before the day. `asked` is each read's `since`.
    struct VenueFills {
        since: Option<i64>,
        fills: Option<Vec<taji_brokerage::VenueFill>>,
        asked: Mutex<Vec<i64>>,
        gate: tokio::sync::Semaphore,
    }

    impl VenueFills {
        fn new(since: Option<i64>, fills: Option<Vec<taji_brokerage::VenueFill>>) -> Arc<Self> {
            Self::with(since, fills, tokio::sync::Semaphore::MAX_PERMITS)
        }

        fn gated(since: i64, fills: Vec<taji_brokerage::VenueFill>) -> Arc<Self> {
            Self::with(Some(since), Some(fills), 0)
        }

        fn with(
            since: Option<i64>,
            fills: Option<Vec<taji_brokerage::VenueFill>>,
            permits: usize,
        ) -> Arc<Self> {
            Arc::new(Self {
                since,
                fills,
                asked: Mutex::default(),
                gate: tokio::sync::Semaphore::new(permits),
            })
        }

        fn asked(&self, since: i64) -> bool {
            self.asked.lock().unwrap().contains(&since)
        }
    }

    impl VenueReads for VenueFills {
        fn money(
            &self,
            _: &str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<taji_brokerage::Money, taji_brokerage::BrokerageError>,
                    > + Send
                    + '_,
            >,
        > {
            Box::pin(async { Err(taji_brokerage::BrokerageError::Network("unused".into())) })
        }

        fn clock(
            &self,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<
                            Option<taji_brokerage::VenueClock>,
                            taji_brokerage::BrokerageError,
                        >,
                    > + Send
                    + '_,
            >,
        > {
            Box::pin(async { Ok(None) })
        }

        fn fills(
            &self,
            _: &str,
            since: i64,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<
                            Option<Vec<taji_brokerage::VenueFill>>,
                            taji_brokerage::BrokerageError,
                        >,
                    > + Send
                    + '_,
            >,
        > {
            self.asked.lock().unwrap().push(since);
            Box::pin(async move {
                if self.since.is_some_and(|at| at != since) {
                    return Ok(Some(Vec::new()));
                }
                let _open = self.gate.acquire().await;
                Ok(self.fills.clone())
            })
        }
    }

    /// A SIM root over `journal`, its book kept in `dir`, whose venue answers
    /// reads off `reads`.
    async fn reading_root(
        dir: &Path,
        journal: &Arc<crate::journal::NotifyingJournal>,
        reads: Option<Arc<VenueFills>>,
    ) -> Arc<TradingRoot> {
        let hub = hub_over(FakeStream::new());
        let (_, ops) = crate::arms::sim_arm(None, Some(dir.join("sim.json"))).expect("the sim arm");
        let reads = (reads.into_iter())
            .map(|reads| ("SIM".to_string(), reads as Arc<dyn VenueReads>))
            .collect();
        TradingRoot::boot_with(
            &config(dir, &["SIM"], hub),
            BTreeMap::from([("SIM".to_string(), ops)]),
            reads,
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .expect("the sim boots")
    }

    /// One AMD held on SIM under a human stop at 95, then a relaunch whose
    /// venue answers the read back to the stop's binding with `trip`'s
    /// fills, each seconds after it, made by then. The relaunched root, its
    /// venue, and the binding's second.
    async fn relaunched_over_a_stop(
        dir: &Path,
        trip: Option<&[(Side, i64)]>,
        gated: bool,
    ) -> (Arc<TradingRoot>, Arc<VenueFills>, i64) {
        relaunched_over(dir, vec![stop(95)], trip, gated).await
    }

    /// [`relaunched_over_a_stop`] over `levels`, none for an arm whose every
    /// pair the venue holds.
    async fn relaunched_over(
        dir: &Path,
        levels: Vec<SupervisedLevel>,
        trip: Option<&[(Side, i64)]>,
        gated: bool,
    ) -> (Arc<TradingRoot>, Arc<VenueFills>, i64) {
        let journal = journal();
        let first = reading_root(dir, &journal, None).await;
        hold_shares(&first, "SIM", 1).await;
        first
            .exits()
            .hold("SIM", "AMD", levels, Bind::Fresh(OrderSource::Human))
            .expect("the feed opens");
        let since = exits_file(dir)["bindings"]["SIM|AMD"]["since"]
            .as_i64()
            .expect("the binding's second");
        drop(first);
        let fills: Option<Vec<_>> = trip.map(|trip| {
            (trip.iter().enumerate())
                .map(|(n, (side, after))| outside(*side, since + after, &n.to_string()))
                .collect()
        });
        // Past the hold's second, so the relaunch's watching starts after it.
        let last = (fills.iter().flatten()).map(|f| f.at).fold(since, i64::max);
        while taji_types::clock::now().as_second() <= last {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let reads = match (gated, fills) {
            (true, Some(fills)) => VenueFills::gated(since, fills),
            (_, fills) => VenueFills::new(Some(since), fills),
        };
        let second = reading_root(dir, &journal, Some(reads.clone())).await;
        (second, reads, since)
    }

    /// Item 1, relaunch: a relaunch asks the venue's positions at once, not a
    /// cadence later, and its fills back to each binding, a level held over it
    /// or none (an arm whose every pair the venue holds). While Taji was down
    /// the user sold AMD and bought it back elsewhere, before the day the
    /// venue's day read covers: only the read back sees it. The stop is
    /// released, never fired on the new position, and an edit is refused.
    #[tokio::test(start_paused = true)]
    async fn a_relaunch_reads_the_venue_back_to_each_binding() {
        let trip = || vec![(Side::Sell, 1), (Side::Buy, 2)];
        for (case, levels, trip, released) in [
            ("no trade while down", vec![stop(95)], vec![], false),
            ("a stop over a round trip", vec![stop(95)], trip(), true),
            ("no level over a round trip", vec![], trip(), false),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let ended = !trip.is_empty();
            let (second, reads, since) =
                relaunched_over(dir.path(), levels, Some(&trip), false).await;
            settle("the listing read at boot", || {
                second.read_model().venue_held().as_of("SIM").is_some()
            })
            .await;
            settle("the fills read back at boot", || reads.asked(since)).await;
            let exits = second.exits();
            settle("the read back landed", || !exits.reading_back("SIM")).await;

            let mut heard = exits.subscribe();
            let live = live_second();
            if released {
                // Watched since before the print, so only the round trip keeps the stop from firing.
                held_since(exits, "AMD", live - 60);
            }
            print(exits, 94.0, live).await;
            drained(&second, "SIM").await;
            assert!(exits_sent(&second, "SIM").is_empty(), "the old stop fired");
            let said = failures(&mut heard);
            assert_eq!(
                said.iter()
                    .any(|err| err.starts_with("released: flat: AMD on SIM")),
                released,
                "{said:?}"
            );
            let moved = exits.keeps("SIM", "AMD");
            if ended {
                assert!(matches!(moved, Err(TradingError::Refused(_))), "{moved:?}");
            } else {
                assert!(moved.is_ok(), "{moved:?}");
            }
        }
    }

    /// No print through the stop fires while the relaunch's read back is out,
    /// nor the first after it lands, which restarts watching every level of
    /// its account. A round trip it read releases the stop. With none, the
    /// first print that crossed suspends the stop, flagged once, whether it
    /// came before the landing or after; one from before the hold never does.
    #[tokio::test(start_paused = true)]
    async fn a_print_while_the_read_back_is_out_never_fires_the_stop() {
        // A print's second is past the first live one, or `None` for one from
        // before the hold.
        for (case, trip, during, after, crosses) in [
            (
                "a round trip",
                vec![(Side::Sell, 1), (Side::Buy, 2)],
                vec![Some(0)],
                Some(60),
                None,
            ),
            (
                "two crosses before it lands",
                vec![],
                vec![Some(0), Some(60)],
                Some(120),
                Some(0),
            ),
            ("one from before the hold", vec![], vec![None], None, None),
            ("a cross after it lands", vec![], vec![], Some(60), Some(60)),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let (second, reads, since) =
                relaunched_over_a_stop(dir.path(), Some(&trip), true).await;
            settle("the read back is out", || reads.asked(since)).await;
            let exits = second.exits();
            let before = now();
            if during.is_empty() {
                // Watched since well before, so only the landing's restart moves `from`.
                held_since(exits, "AMD", before - 120);
            }
            let mut heard = exits.subscribe();
            let first = live_second();
            let second_of = |past: Option<i64>| past.map_or(MINUTE, |past| first + past);

            if during.contains(&Some(0)) {
                // Short of the stop: now only the read back keeps the next from firing.
                print(exits, 96.0, first).await;
            }
            for past in during {
                print(exits, 90.0, second_of(past)).await;
            }
            drained(&second, "SIM").await;
            assert!(
                exits_sent(&second, "SIM").is_empty(),
                "judged before the read"
            );
            assert_eq!(exits.held("SIM", "AMD").len(), 1, "still held");

            reads.gate.add_permits(1);
            settle("the read back landed", || !exits.reading_back("SIM")).await;
            let held = watched(exits);
            assert_eq!(held.len(), 1, "{held:?}");
            assert!(held.iter().all(|h| h.from >= before && h.first), "{held:?}");
            print(exits, 90.0, second_of(after)).await;
            drained(&second, "SIM").await;
            assert!(exits_sent(&second, "SIM").is_empty(), "the old stop fired");

            let said = failures(&mut heard);
            if !trip.is_empty() {
                assert!(
                    said.iter()
                        .any(|err| err.starts_with("released: flat: AMD on SIM")),
                    "{said:?}"
                );
                continue;
            }
            assert_eq!(exits.held("SIM", "AMD").len(), 1, "still held");
            let Some(past) = crosses else {
                assert_eq!(said, Vec::<String>::new());
                assert!(suspended(exits).is_empty());
                continue;
            };
            let at = first + past;
            assert_eq!(said, vec![flag(&stop(95), &OrderSource::Human, at)]);
            assert_eq!(suspended(exits), vec![stop(95)]);
            assert_eq!(
                exits_file(dir.path())["AMD"]["SIM|human"]["levels"][0]["suspended"],
                crossed(&stop(95), at, CLOSED)
            );
        }
    }

    /// SIM holding one AMD under a human stop at 95, the venue's listing then
    /// seated at `nets`, one pass a second after now.
    async fn listed_over_a_stop(nets: &[i64]) -> (tempfile::TempDir, Arc<TradingRoot>) {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        passed(&root).await;
        root.exits()
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(root.exits(), "AMD", MINUTE - 60);
        let now = taji_types::clock::now().as_second();
        let venue = root.read_model().venue_held();
        for (pass, net) in (2..).zip(nets) {
            let listed = (*net != 0).then(|| taji_brokerage::InstrumentPosition {
                instrument_id: "AMD".into(),
                side_quantity: Decimal::new(*net, 0),
                avg_entry_price: None,
                current_price: None,
            });
            venue.seat(
                "SIM",
                listed.into_iter().collect(),
                jiff::Timestamp::from_second(now + pass).unwrap(),
            );
        }
        (dir, root)
    }

    /// Item 1, in session: the user sells AMD and buys it back elsewhere
    /// after the hold, before the day's fills are read again. The venue's
    /// listing reading it flat on two passes in a row releases the stop; one
    /// flat pass between two that list it held is a transient answer, not a
    /// round trip: the stop stays bound and fires.
    #[tokio::test(start_paused = true)]
    async fn a_listing_flat_twice_in_a_row_releases_the_stop_and_once_never_does() {
        for (nets, released) in [(vec![1, 0, 0, 1], true), (vec![1, 0, 1], false)] {
            eprintln!("listed: {nets:?}");
            let (_dir, root) = listed_over_a_stop(&nets).await;
            let exits = root.exits();
            let mut heard = exits.subscribe();

            print(exits, 94.0, MINUTE).await;
            if !released {
                assert_eq!(the_exit(&root, "SIM").await.ref_price, d(94.0));
                continue;
            }
            drained(&root, "SIM").await;
            assert!(exits_sent(&root, "SIM").is_empty(), "the old stop fired");
            let said = failures(&mut heard);
            assert!(
                said.iter()
                    .any(|err| err.starts_with("released: flat: AMD on SIM")),
                "{said:?}"
            );
        }
    }

    /// The first regular-session open after now.
    fn next_open() -> i64 {
        let now = taji_types::clock::now().as_second();
        (0..10)
            .find_map(|days| {
                crate::hub::equity_bounds(EquitySession::Regular, now + days * 86_400)
                    .map(|(open, _)| open)
                    .filter(|open| *open > now)
            })
            .expect("a session in ten days")
    }

    /// The first regular-session second after now whose session outlasts it
    /// by [`LIVE_SPAN`]: a print Taji judges, as is every one a test stamps
    /// up to that far past it.
    fn live_second() -> i64 {
        let now = taji_types::clock::now().as_second() + 1;
        (0..10)
            .find_map(|days| {
                crate::hub::equity_bounds(EquitySession::Regular, now + days * 86_400)
                    .map(|(open, close)| (open.max(now), close))
                    .filter(|&(first, close)| close > first + LIVE_SPAN)
                    .map(|(first, _)| first)
            })
            .expect("a session in ten days")
    }

    /// `level` as `exits.json` keeps it, held since the epoch.
    fn saved(level: SupervisedLevel) -> Value {
        let (at, from, first, suspended, refused) = (0, 0, false, None, false);
        saved_level(&HeldLevel {
            level,
            at,
            from,
            behind: Behind::Unread,
            first,
            suspended,
            refused,
            unsent: None,
        })
    }

    /// Every level held on AMD, every owner's, as Taji watches it.
    fn watched(exits: &Exits) -> Vec<HeldLevel> {
        (exits.lock().get("AMD").into_iter())
            .flat_map(|entry| {
                entry
                    .owners
                    .values()
                    .flat_map(|(_, levels, _)| levels.clone())
            })
            .collect()
    }

    /// The levels suspended on AMD, every owner's.
    fn suspended(exits: &Exits) -> Vec<SupervisedLevel> {
        (watched(exits).into_iter())
            .filter(|h| h.suspended.is_some())
            .map(|h| h.level)
            .collect()
    }

    /// The frame of `level` suspended by a print at `time` while Taji was closed.
    fn flag(level: &SupervisedLevel, owner: &OrderSource, time: i64) -> String {
        let reason = crossed(level, time, CLOSED);
        flagged_frame("SIM", owner, "AMD", level, &reason)
    }

    /// A relaunch's first live print says what Taji missed. Past the stop, the
    /// cross while Taji was down is suspended and flagged, never sent, nor on
    /// the next; short of it, the next print past fires, once.
    #[tokio::test(start_paused = true)]
    async fn a_relaunchs_first_print_suspends_a_stop_it_is_past_and_no_other() {
        for (case, prints, fires) in [
            ("past the stop", vec![(90.0, 0), (90.0, 60)], None),
            (
                "short of the stop",
                vec![(96.0, 0), (94.0, 1), (93.0, 2)],
                Some(1),
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let (second, _, _) = relaunched_over_a_stop(dir.path(), Some(&[]), false).await;
            let exits = second.exits();
            settle("the read back landed", || !exits.reading_back("SIM")).await;
            let mut heard = exits.subscribe();
            let first = live_second();
            for (n, (price, past)) in prints.into_iter().enumerate() {
                print(exits, price, first + past).await;
                if fires == Some(n) {
                    the_exit(&second, "SIM").await;
                }
                drained(&second, "SIM").await;
                let sent = usize::from(fires.is_some_and(|at| n >= at));
                assert_eq!(exits_sent(&second, "SIM").len(), sent, "print {n}");
            }
            if fires.is_some() {
                assert!(suspended(exits).is_empty());
            } else {
                assert_eq!(
                    failures(&mut heard),
                    vec![flag(&stop(95), &OrderSource::Human, first)]
                );
                assert_eq!(suspended(exits), vec![stop(95)]);
            }
        }
    }

    /// A root built in place of another in a running Taji (`trading::retire`,
    /// then the boot), over the hub and arms [`TradingRoot::carry`] hands on or
    /// over a hub of its own, watches on: the first print after it is past the
    /// stop, and fires it as one after a feed's lapse does.
    #[tokio::test]
    async fn a_rebuild_in_a_running_taji_leaves_a_stop_live() {
        for carried in [true, false] {
            eprintln!("case: carried {carried}");
            let dir = tempfile::tempdir().unwrap();
            let first = root(dir.path(), &["SIM"], &FakeStream::new()).await;
            hold_shares(&first, "SIM", 100).await;
            let level = SupervisedLevel {
                qty: Decimal::ONE_HUNDRED,
                ..stop(95)
            };
            (first.exits())
                .hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human))
                .expect("the feed opens");
            print(first.exits(), 96.0, live_second()).await;
            assert!(suspended(first.exits()).is_empty() && exits_sent(&first, "SIM").is_empty());

            let hub = first.hub().clone();
            let carry = (first.carry()).arm("B", crate::config::Armed::sim(&hub));
            first.quiesce().await;
            drop(first);
            let mut config = config(dir.path(), &["SIM", "B"], hub_over(FakeStream::new()));
            if carried {
                config.carry = Some(carry);
            } else if let Some(own) = &mut config.carry {
                own.watch = carry.watch;
            }
            let second = TradingRoot::boot(&config).await.expect("both arms bind");
            let exits = second.exits();
            settle("the read back landed", || !exits.reading_back("SIM")).await;

            print(exits, 94.0, live_second()).await;
            drained(&second, "SIM").await;
            assert_eq!(
                (
                    exits_sent(&second, "SIM").len(),
                    exits.suspension("SIM", "AMD", "run", Leg::Stop)
                ),
                (1, None),
                "exits sent, and why the stop is suspended"
            );
        }
    }

    /// What the replaced root had not watched since the launch, its account not
    /// bound there or no print of it judged, a rebuild watches as a relaunch
    /// does: the first print past the stop suspends it.
    #[tokio::test]
    async fn a_rebuild_suspends_a_crossed_stop_no_print_was_judged_on_since_the_launch() {
        for between in [vec!["B"], vec!["SIM", "B"]] {
            eprintln!("case: {between:?} bound between");
            let dir = tempfile::tempdir().unwrap();
            drop(one_under_a_stop(dir.path(), OrderSource::Human).await);
            let launched = root(dir.path(), &between, &FakeStream::new()).await;
            settle("the read back landed", || {
                !launched.exits().reading_back("SIM")
            })
            .await;
            let watch = launched.carry().watch;
            launched.quiesce().await;
            drop(launched);

            let mut config = config(dir.path(), &["SIM", "B"], hub_over(FakeStream::new()));
            config.carry.as_mut().expect("a hub").watch = watch;
            let rebuilt = TradingRoot::boot(&config).await.expect("both arms bind");
            let exits = rebuilt.exits();
            settle("the read back landed", || !exits.reading_back("SIM")).await;
            print(exits, 94.0, live_second()).await;
            drained(&rebuilt, "SIM").await;
            assert!(exits_sent(&rebuilt, "SIM").is_empty(), "fired unwatched");
            assert_eq!(suspended(exits), vec![stop(95)]);
        }
    }

    /// A read back that failed at the launch is asked again by a rebuild, which
    /// watches on meanwhile: the user sold and bought back while Taji was
    /// closed, so the stop is released, never fired on the new position.
    #[tokio::test]
    async fn a_rebuild_asks_again_for_a_read_back_that_failed() {
        let dir = tempfile::tempdir().unwrap();
        let (launched, _, since) = relaunched_over_a_stop(dir.path(), None, false).await;
        settle("the read back failed", || {
            !launched.exits().reading_back("SIM")
        })
        .await;
        print(launched.exits(), 96.0, live_second()).await;
        // The buy is made by the time the rebuild asks.
        while taji_types::clock::now().as_second() <= since + 2 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (watch, journal) = (launched.carry().watch, launched.journal().clone());
        launched.exits().quiesce();
        drop(launched);

        let mut config = config(dir.path(), &["SIM"], hub_over(FakeStream::new()));
        config.carry.as_mut().expect("a hub").watch = watch;
        let trip = [(Side::Sell, 1), (Side::Buy, 2)];
        let fills = (trip.iter().enumerate())
            .map(|(n, (side, after))| outside(*side, since + after, &n.to_string()))
            .collect();
        let reads = VenueFills::gated(since, fills);
        let (_, ops) = crate::arms::sim_arm(None, Some(dir.path().join("sim.json"))).unwrap();
        let rebuilt = TradingRoot::boot_with(
            &config,
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::from([("SIM".to_string(), reads.clone() as Arc<dyn VenueReads>)]),
            BTreeMap::new(),
            journal,
        )
        .await
        .expect("the sim boots");
        let exits = rebuilt.exits();
        settle("the fills are asked for again", || reads.asked(since)).await;
        assert!(!exits.reading_back("SIM"), "watched on meanwhile");
        reads.gate.add_permits(1);
        settle("the read back landed", || {
            exits.back().get("SIM").is_some_and(Option::is_some)
        })
        .await;
        print(exits, 94.0, live_second()).await;
        drained(&rebuilt, "SIM").await;
        assert!(exits_sent(&rebuilt, "SIM").is_empty(), "never fired");
        assert!(exits.held("SIM", "AMD").is_empty(), "released");
    }

    /// A rebuild watches a spread's exits and an order held until its rule
    /// passes on as it does a level: the first net past the stop closes the
    /// spread, the first print past the rule places the order.
    #[tokio::test]
    async fn a_rebuild_in_a_running_taji_leaves_a_spread_and_a_held_order_live() {
        let dir = tempfile::tempdir().unwrap();
        let (nets, journal) = (Arc::new(Nets::default()), journal());
        let exits = vec![tranche(None, 240)];
        let (first, id) = credit_vertical(dir.path(), &nets, &journal, exits, Clock::Wall).await;
        let held = held_spy(&first, "SIM").await;
        let watch = first.carry().watch;
        first.exits().quiesce();
        drop(first);
        reopened(&nets);

        let mut config = config(dir.path(), &["SIM"], hub_over(FakeStream::new()));
        config.carry.as_mut().expect("a hub").watch = watch;
        let (_, ops) = crate::arms::sim_arm(Some(nets.clone()), Some(dir.path().join("sim.json")))
            .expect("the sim arm");
        let second = TradingRoot::boot_clocked(
            &config,
            BTreeMap::from([("SIM".to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal,
            Clock::Wall,
        )
        .await
        .expect("the sim boots");
        quote(second.exits(), &nets, &LONG, 50, 60).await;
        quote(second.exits(), &nets, &SHORT, 300, 310).await;
        assert_eq!(row(&second, id).state, TrancheState::Sent);

        assert!(second.exits().holds_activation("SIM", held));
        rule_print(second.exits(), 4_999.0, next_open() + 30).await;
        settle("the held order is placed", || {
            !sent_spy(&second, "SIM").is_empty()
        })
        .await;
    }

    /// The first print after a lapse is past the stop: a lapse while Taji
    /// runs restarts nothing, so it fires, as a venue's stop gapped through. A
    /// stop held during the lapse is watched from its hold, and a reopen
    /// restarts nothing: it alone fires on a print past it alone.
    #[tokio::test]
    async fn a_first_print_after_a_lapse_past_the_stop_fires_it() {
        for (case, during, price, past, left) in [
            ("the stop held before it", None, 90.0, 0, vec![]),
            (
                "another held during it",
                Some(stop(97)),
                96.0,
                60,
                vec![(OrderSource::Human, vec![stop(95)])],
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = one_under_a_stop(dir.path(), OrderSource::Human).await;
            let exits = root.exits();
            if during.is_none() {
                held_since(exits, "AMD", MINUTE - 60);
            }
            exits.lapsed(&amd_key(), "socket closed", "reopening");
            if let Some(level) = during {
                let agent = OrderSource::Agent("claude".into());
                exits
                    .hold("SIM", "AMD", vec![level], Bind::Fresh(agent))
                    .expect("held during the lapse");
                let before = watched(exits);
                reopen(exits, taji_alpaca::provider()).await;
                let held = watched(exits);
                assert!(
                    (held.iter().zip(&before))
                        .all(|(h, b)| (h.from, h.first) == (b.from, b.first) && !h.first),
                    "{held:?}"
                );
            }

            let mut heard = exits.subscribe();
            print(exits, price, live_second() + past).await;
            assert_eq!(the_exit(&root, "SIM").await.ref_price, d(price));
            assert!(suspended(exits).is_empty());
            let said = failures(&mut heard);
            assert!(!said.iter().any(|s| s.starts_with("flagged")), "{said:?}");
            assert_eq!(exits.held("SIM", "AMD"), left);
        }
    }

    /// `AMD` held under a stop at 95 that a first print after a relaunch,
    /// past it, suspended.
    async fn suspended_stop(dir: &Path) -> Arc<TradingRoot> {
        let vendor = FakeStream::new();
        let root = root(dir, &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        exits.watch_afresh();
        print(exits, 90.0, live_second()).await;
        assert_eq!(suspended(exits), vec![stop(95)]);
        root
    }

    /// A suspended stop stays suspended across a relaunch, an arm's fresh hold
    /// of it and an edit's move, a print through it sending nothing. Only the
    /// edit's lift, at the price it stands at, lifts it, and a print through
    /// the stop then fires it once.
    #[tokio::test]
    async fn a_suspended_stop_stays_suspended_until_lifted() {
        for (case, again, price) in [
            ("a relaunch", None, 90.0),
            (
                "a fresh hold",
                Some((stop(95), Bind::Fresh(OrderSource::Human))),
                90.0,
            ),
            ("a move", Some((stop(97), Bind::Keep)), 96.0),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let mut root = suspended_stop(dir.path()).await;
            let level = if let Some((level, bind)) = again {
                (root.exits())
                    .hold("SIM", "AMD", vec![level.clone()], bind)
                    .expect("held again");
                level
            } else {
                drop(root);
                root = self::root(dir.path(), &["SIM"], &FakeStream::new()).await;
                assert_eq!(net(&root, "SIM"), Decimal::ONE);
                stop(95)
            };
            let exits = root.exits();
            assert_eq!(suspended(exits), vec![level.clone()]);
            print(exits, price, live_second() + 120).await;
            drained(&root, "SIM").await;
            assert!(
                exits_sent(&root, "SIM").is_empty(),
                "the suspended stop fired"
            );
            assert_eq!(suspended(exits), vec![level.clone()]);

            settle("no read back is out", || !exits.reading_back("SIM")).await;
            assert!(!exits.lift("SIM", "AMD", "run", Leg::Stop, Decimal::new(98, 0)));
            assert_eq!(suspended(exits), vec![level.clone()]);
            assert!(exits.lift("SIM", "AMD", "run", Leg::Stop, level.level));
            assert!(suspended(exits).is_empty());
            print(exits, price, live_second() + 180).await;
            the_exit(&root, "SIM").await;
            drained(&root, "SIM").await;
            assert_eq!(exits_sent(&root, "SIM").len(), 1);
        }
    }

    /// SIM holding two AMD under a human stop at 95 for both.
    async fn two_under_a_stop() -> (tempfile::TempDir, Arc<TradingRoot>) {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 2).await;
        let level = SupervisedLevel {
            qty: Decimal::TWO,
            ..stop(95)
        };
        (root.exits())
            .hold("SIM", "AMD", vec![level], Bind::Fresh(OrderSource::Human))
            .expect("the feed opens");
        held_since(root.exits(), "AMD", MINUTE - 60);
        (dir, root)
    }

    /// Two AMD under a stop for both, the user having sold one or both outside
    /// Taji before Taji read the fill. The venue's listing read after the
    /// book's own fill bounds the stop: it sends the one listed, never a short
    /// of the other; one read before that fill bounds nothing. Listed flat
    /// once, which the next pass may list held again, or an open break on AMD,
    /// the book and the venue disagreeing, it sends nothing: the stop is held
    /// suspended naming why, so the position keeps it once that resolves.
    #[tokio::test]
    async fn a_stop_sends_no_more_than_the_venue_holds_and_is_suspended_in_doubt() {
        // The net listed and its second past now, none an open break; what the
        // stop sends.
        for (case, listing, sent) in [
            ("listed after the fill", Some((1, 2)), Some(Decimal::ONE)),
            ("listed before it", Some((1, -60)), Some(Decimal::TWO)),
            ("listed flat", Some((0, 2)), None),
            ("a break is open", None, None),
        ] {
            eprintln!("case: {case}");
            let (_dir, root) = two_under_a_stop().await;
            let doubt = if let Some((net, past)) = listing {
                listed_at(&root, net, now() + past, None).await;
                "the venue lists 0".to_string()
            } else {
                format!("break {} is open", open_break(&root).await)
            };
            let mut heard = root.exits().subscribe();

            print(root.exits(), 94.0, MINUTE).await;
            if let Some(qty) = sent {
                assert_eq!(the_exit(&root, "SIM").await.kind.qty(), qty);
                continue;
            }
            drained(&root, "SIM").await;
            assert!(exits_sent(&root, "SIM").is_empty(), "nothing sent");
            let stopped = SupervisedLevel {
                qty: Decimal::TWO,
                ..stop(95)
            };
            assert_eq!(
                root.exits().held("SIM", "AMD"),
                vec![(OrderSource::Human, vec![stopped])],
                "still held"
            );
            let why = (root.exits())
                .suspension("SIM", "AMD", "run", Leg::Stop)
                .expect("suspended");
            assert!(why.contains(&doubt), "{why}");
            let said = failures(&mut heard);
            assert!(
                said.iter()
                    .any(|s| s.starts_with("flagged: ") && s.contains(&why)),
                "{said:?}"
            );
        }
    }

    /// A break opened on AMD on SIM, the venue short one, once the book
    /// holds it open: its id.
    async fn open_break(root: &TradingRoot) -> Uuid {
        use stadium::discrepancy::{Discrepancy, DiscrepancyKind, QuietMark};
        use stadium::event::{EventKind, NewEvent};
        use stadium::journal::Journal;

        // A refresh pass still owed (a fill asks one) would find the venue
        // agreeing with the book and resolve this break before a read sees it.
        root.sighted("SIM").await.expect("a pass");
        let break_id = taji_types::ids::mint("break");
        let opened = EventKind::DiscrepancyOpened {
            discrepancy: Discrepancy {
                break_id,
                account: "SIM".into(),
                instrument: "AMD".into(),
                owner: None,
                kind: DiscrepancyKind::QuantityShort,
                expected: Decimal::TWO,
                actual: Decimal::ONE,
                structure: Vec::new(),
            },
            quiet: QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
        };
        (root.journal())
            .append_money(&[NewEvent::new("SIM", taji_types::clock::now(), opened)])
            .await
            .expect("the journal takes it");
        settle("the break is open", || {
            !root.read_model().breaks("SIM").is_empty()
        })
        .await;
        break_id
    }

    /// AMD listed held at `net` on SIM as of `at`, marked `mark`, after the pass.
    async fn listed_at(root: &TradingRoot, net: i64, at: i64, mark: Option<Decimal>) {
        passed(root).await;
        let listed = taji_brokerage::InstrumentPosition {
            instrument_id: "AMD".into(),
            side_quantity: Decimal::new(net, 0),
            avg_entry_price: None,
            current_price: mark,
        };
        root.read_model().venue_held().seat(
            "SIM",
            vec![listed],
            jiff::Timestamp::from_second(at).unwrap(),
        );
    }

    /// A venue that serves no fills back to a
    /// level's binding frames that level once, and it stays held.
    #[tokio::test]
    async fn a_level_bound_before_what_the_venue_serves_is_framed_at_boot() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), target(110)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        let now = taji_types::clock::now().as_second();
        listed_at(&root, 1, now + 100, None).await;
        let mut heard = exits.subscribe();
        exits
            .read_back("SIM", VenueFills::new(None, None).as_ref())
            .await;

        let said = failures(&mut heard);
        assert_eq!(said.len(), 2, "{said:?}");
        for (frame, leg) in said.iter().zip(["stop", "take"]) {
            assert!(
                frame.starts_with(&format!(
                    "held run {leg} AMD on SIM for human: outside trades before "
                )) && frame.ends_with(" not readable; bound as held"),
                "{said:?}"
            );
        }
        assert_eq!(exits.held("SIM", "AMD")[0].1.len(), 2, "held");
    }

    /// Item 2: a sell limit placed outside Taji rests over the share; the
    /// stop sends nothing.
    #[tokio::test(start_paused = true)]
    async fn a_stop_never_sells_what_an_outside_sell_covers() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        passed(&root).await;
        let resting = taji_brokerage::OrderSnapshot {
            order_id: "outside-1".into(),
            native_id: None,
            ref_id: None,
            state: "new".into(),
            cancelable: true,
            legs: Vec::new(),
            asked: Some(taji_brokerage::Asked {
                symbol: "AMD".into(),
                side: Side::Sell,
                qty: Decimal::ONE,
                limit: Some(Decimal::new(200, 0)),
                stop: None,
                tif: Some(Tif::Gtc),
                group: Vec::new(),
                algo: None,
                volatility: None,
                effect: None,
                legs: Vec::new(),
                net: None,
                fixed: None,
            }),
            why: None,
        };
        root.read_model()
            .venue_held()
            .set_orders("SIM", vec![resting]);
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();

        print(exits, 94.0, MINUTE).await;
        drained(&root, "SIM").await;

        assert!(exits_sent(&root, "SIM").is_empty(), "never short");
        let said = failures(&mut heard);
        assert!(
            said.iter()
                .any(|err| err.contains("nothing sent") && err.contains("working 1")),
            "{said:?}"
        );
    }

    /// Items 3 and 8: what boot cannot read of `exits.json`, one entry (a
    /// format since replaced) or the whole file, is not held and is noticed
    /// rather than dropped silently; the file as read is kept beside the fresh
    /// one, a notice naming where.
    #[tokio::test]
    async fn what_boot_cannot_read_of_exits_json_is_noticed_and_kept_aside() {
        let entry = json!({"AMD": {"SIM|human": [saved(stop(95))]}}).to_string();
        for (file, words) in [
            (entry.as_str(), vec!["SIM|human", "AMD"]),
            ("{not json", vec!["the whole file"]),
        ] {
            eprintln!("file: {file}");
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("exits.json"), file).unwrap();
            let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;

            let said = root.exits().notices();
            assert!(
                said.iter().any(|err| err.starts_with("dropped at boot")
                    && words.iter().all(|word| err.contains(word))),
                "{said:?}"
            );
            assert!(root.exits().held("SIM", "AMD").is_empty());
            let aside: Vec<PathBuf> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| {
                    path.file_name().is_some_and(|name| {
                        name.to_string_lossy().starts_with("exits.json.unread-")
                    })
                })
                .collect();
            assert_eq!(aside.len(), 1, "{aside:?}");
            assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), file);
            assert!(
                said.iter()
                    .any(|err| err.contains(&format!("kept as {}", aside[0].display()))),
                "{said:?}"
            );
        }
    }

    /// A one-share AMD runner stopped at `stop`, over the position.
    fn runner_plan(stop: i64) -> taji_brokerage::fsm::PlanState {
        let plan = taji_brokerage::order::ExitPlan::from_tranches(
            taji_brokerage::order::PlanAnchor::Position { qty: Decimal::ONE },
            Side::Buy,
            Decimal::ONE,
            vec![taji_brokerage::order::Tranche::runner(
                "run",
                Decimal::ONE,
                Decimal::new(stop, 0),
            )],
        )
        .expect("the runner conserves");
        let binding = taji_brokerage::fsm::PlanBinding::mint(&plan, None);
        taji_brokerage::fsm::PlanState::attach(plan, binding)
    }

    /// A trip whose send finds the position ended releases its
    /// owner's whole binding at once: one frame naming every tranche, none
    /// again on the next print.
    #[tokio::test]
    async fn a_release_at_the_send_is_framed_once_per_binding() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let two = SupervisedLevel {
            tranche_id: "two".into(),
            ..stop(90)
        };
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95), two],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        // Seated unfolded: the print's check reads the book as it was, the
        // send's refold reads the round trip.
        let now = taji_types::clock::now().as_second();
        let anchor = crate::read_model::FillsAnchor {
            since: crate::read_model::Since::At(now - 100),
            asked_utc: now + 30,
            nets: BTreeMap::from([(
                intent::Instrument::Equity {
                    symbol: "AMD".into(),
                },
                (Decimal::ONE, None),
            )]),
        };
        root.read_model().money().set_fills(
            "SIM",
            Some(vec![
                outside(Side::Sell, now + 10, "a"),
                outside(Side::Buy, now + 20, "b"),
            ]),
            Some(anchor),
        );
        let mut heard = exits.subscribe();

        print(exits, 94.0, MINUTE).await;
        print(exits, 89.0, MINUTE).await;
        drained(&root, "SIM").await;

        assert!(exits_sent(&root, "SIM").is_empty(), "a stop fired");
        let released: Vec<String> = failures(&mut heard)
            .into_iter()
            .filter(|err| err.starts_with("released: flat"))
            .collect();
        assert_eq!(
            released,
            vec![
                "released: flat: AMD on SIM is flat or was closed since; held run, two for human released"
                    .to_string()
            ]
        );
        assert!(exits.held("SIM", "AMD").is_empty());
    }

    /// Item 5: a position flattened and opened again between two updates is a
    /// new position. The human's edit of the stop, whoever armed it, is
    /// refused, never rebound; the old stop is released on the next print,
    /// never fired on the new position, and an edit after that is refused too.
    #[tokio::test]
    async fn a_stop_never_moves_to_a_position_opened_after_its_own_closed() {
        let agent = OrderSource::Agent("claude".into());
        for (case, owner, edited) in [
            ("a human's", OrderSource::Human, false),
            ("a human's, edited", OrderSource::Human, true),
            ("an agent's, edited", agent, true),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = one_under_a_stop(dir.path(), owner).await;
            let exits = root.exits();
            trade_shares(&root, "SIM", -1, 0).await;
            trade_shares(&root, "SIM", 1, 1).await;
            if edited {
                let moved = exits.hold("SIM", "AMD", vec![stop(96)], Bind::Keep);
                assert!(
                    matches!(&moved, Err(TradingError::Refused(why)) if why == "released: flat; arm again"),
                    "{moved:?}"
                );
            }

            held_since(exits, "AMD", MINUTE - 60);
            print(exits, 94.0, MINUTE).await;
            drained(&root, "SIM").await;

            assert!(exits_sent(&root, "SIM").is_empty(), "the old stop fired");
            assert!(exits.held("SIM", "AMD").is_empty(), "released");
            let again = exits.hold("SIM", "AMD", vec![stop(96)], Bind::Keep);
            assert!(matches!(again, Err(TradingError::Refused(_))), "{again:?}");
            assert!(exits.held("SIM", "AMD").is_empty(), "rebound");
        }
    }

    /// `account`'s AMD net as the book holds it.
    fn net(root: &TradingRoot, account: &str) -> Decimal {
        (root.read_model().book(account).iter())
            .find(|row| row.symbol() == "AMD")
            .map_or(Decimal::ZERO, |row| row.net)
    }

    /// The human's edit of a stop the agent armed edits the
    /// agent's levels in place, under the agent.
    #[tokio::test]
    async fn a_keep_by_the_human_edits_the_agents_levels() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let agent = OrderSource::Agent("claude".into());
        exits
            .hold("SIM", "AMD", vec![stop(95)], Bind::Fresh(agent.clone()))
            .expect("the feed opens");

        exits
            .hold("SIM", "AMD", vec![stop(96)], Bind::Keep)
            .expect("kept");
        assert_eq!(exits.held("SIM", "AMD"), vec![(agent, vec![stop(96)])]);
    }

    /// Defect 2: a hand flatten releases the levels held over the position,
    /// framed, on the next update, and on disk, so across a crash; the stop's
    /// trip uses its last level and closes the position. Either ends the
    /// binding: an edit on a new position is refused.
    #[tokio::test]
    async fn a_binding_ended_by_a_flatten_or_its_last_trip_takes_no_edit() {
        for tripped in [false, true] {
            eprintln!("tripped: {tripped}");
            let dir = tempfile::tempdir().unwrap();
            let mut root = one_under_a_stop(dir.path(), OrderSource::Human).await;
            let exits = root.exits();
            if tripped {
                held_since(exits, "AMD", MINUTE - 60);
                print(exits, 94.0, MINUTE).await;
                the_exit(&root, "SIM").await;
                settle("the exit filled", || net(&root, "SIM").is_zero()).await;
                assert!(exits.held("SIM", "AMD").is_empty(), "every level used");
            } else {
                trade_shares(&root, "SIM", -1, 0).await;
                let mut heard = exits.subscribe();
                print(exits, 99.0, MINUTE).await;
                assert!(exits.held("SIM", "AMD").is_empty(), "released flat");
                let said = failures(&mut heard);
                assert!(
                    said.iter().any(|err| err.starts_with("released: flat")),
                    "{said:?}"
                );
                let file = exits_file(dir.path());
                assert!(file.get("AMD").is_none(), "released on disk: {file}");
                assert!(
                    file["bindings"]["SIM|AMD"].is_null(),
                    "the release is on disk"
                );
                drop(root);
                root = self::root(dir.path(), &["SIM"], &FakeStream::new()).await;
            }

            trade_shares(&root, "SIM", 1, 1).await;
            let exits = root.exits();
            let moved = exits.hold("SIM", "AMD", vec![stop(96)], Bind::Keep);
            assert!(matches!(moved, Err(TradingError::Refused(_))), "{moved:?}");
            assert!(exits.held("SIM", "AMD").is_empty(), "rebound");
        }
    }

    /// A position closed and entered again, its stop armed afresh before any
    /// print saw the close: a new bracket, or the rules driver's re-arm, which
    /// replaces the plan whole. The new stop is held over the new position and
    /// fires on it.
    #[tokio::test]
    async fn a_stop_armed_afresh_after_a_round_trip_fires_on_the_new_position() {
        for (case, driven, first, then) in [
            ("a new bracket", false, 95, 96),
            ("the rules driver", true, 90, 95),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
            hold_shares(&root, "SIM", 1).await;
            let exits = root.exits();
            let mut driver = driven.then(|| {
                crate::RulesDriver::new(
                    &root,
                    "SIM",
                    "AMD",
                    taji_brokerage::capabilities::ProtectionCapability::default(),
                    taji_brokerage::capabilities::Tri::Unverified,
                    taji_brokerage::residency::ResidencyCtx {
                        class: taji_brokerage::InstrumentClass::Equity,
                        structure: taji_brokerage::residency::PositionStructure::SingleLeg,
                        placement_et_min: None,
                    },
                )
                .expect("SIM is bound")
            });
            let mut arm = |at: i64| {
                if let Some(driver) = &mut driver {
                    driver.arm_plan(runner_plan(at), Vec::new());
                } else {
                    let fresh = Bind::Fresh(OrderSource::Human);
                    (exits.hold("SIM", "AMD", vec![stop(at)], fresh)).expect("the feed opens");
                }
                let held = exits.held("SIM", "AMD");
                assert_eq!(held.len(), 1, "{held:?}");
                assert_eq!(held[0].1[0].level, Decimal::new(at, 0), "{held:?}");
            };
            arm(first);
            trade_shares(&root, "SIM", -1, 0).await;
            trade_shares(&root, "SIM", 1, 1).await;
            arm(then);
            held_since(exits, "AMD", MINUTE - 60);

            print(exits, 94.0, MINUTE).await;
            assert_eq!(the_exit(&root, "SIM").await.ref_price, d(94.0));
            assert!(exits.held("SIM", "AMD").is_empty(), "fired");
        }
    }

    /// Item 5, a late fold: a round trip the venue made before the hold,
    /// read after it, does not end the position the stop was held over; the
    /// stop still fires.
    #[tokio::test]
    async fn a_round_trip_read_after_the_hold_never_releases_it() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        let now = taji_types::clock::now().as_second();
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        exits
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let before = vec![
            outside(Side::Buy, now - 40, "a"),
            outside(Side::Sell, now - 30, "b"),
        ];
        read_outside(&root, before, now - 100, now + 5, 1).await;

        print(exits, 94.0, MINUTE).await;
        assert_eq!(the_exit(&root, "SIM").await.ref_price, d(94.0));
    }

    /// Item 4: a spread close answered, the crash before its tranche is
    /// marked sent: the relaunch frames it unresolved and never sends it again.
    #[tokio::test(start_paused = true)]
    async fn a_crash_after_a_spread_close_never_sends_it_twice() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let (first, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(None, 240)],
            Clock::Wall,
        )
        .await;
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *first.exits().close_gate.lock().unwrap() = Some(gate);
        quote(first.exits(), &nets, &LONG, 50, 60).await;
        tokio::spawn({
            let (exits, nets) = (first.exits().clone(), nets.clone());
            async move { quote(&exits, &nets, &SHORT, 300, 310).await }
        });
        settle("the close is out", || exits_sent(&first, "SIM").len() == 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The crash: nothing past the answer runs or is written.
        first.exits().quiesce();
        drop(first);

        let second = sim_root(dir.path(), &nets, &journal, Clock::Wall).await;
        let said = second.exits().notices();
        assert!(
            said.iter().any(|err| err.starts_with(&format!(
                "unresolved: spread {id} tranche 0 on SIM was decided as"
            ))),
            "{said:?}"
        );
        quote(second.exits(), &nets, &SHORT, 300, 310).await;
        assert_eq!(exits_sent(&second, "SIM").len(), 1, "never sent twice");
        assert_eq!(second.exits().spread_tranches(id), None, "never held again");
    }

    #[test]
    fn the_seen_rule_table() {
        use Seen::{Fire, Skip, Suspend};
        let at = MINUTE + 30;
        let held = |first: bool, from: i64, suspended: Option<&str>| HeldLevel {
            level: stop(95),
            at,
            from,
            behind: Behind::Unread,
            first,
            suspended: suspended.map(str::to_string),
            refused: false,
            unsent: None,
        };
        // (why, held, price, print's second, watching) → (seen, first after)
        #[rustfmt::skip] // one row per case reads as the rule's table
        let rows = [
            ("suspended", held(false, at, Some("why")), 90, at + 60, true, Skip, false),
            ("before the hold", held(false, at, None), 90, at - 1, true, Skip, false),
            ("before the hold, the read back out", held(false, i64::MAX, None), 90, at - 1, false, Skip, false),
            ("while the read back is out, past", held(false, i64::MAX, None), 90, at + 60, false, Suspend, false),
            ("while the read back is out, short", held(false, i64::MAX, None), 96, at + 60, false, Skip, false),
            ("before watching began, past", held(true, at + 90, None), 90, at + 60, true, Suspend, true),
            ("the first print past", held(true, at + 90, None), 90, at + 90, true, Suspend, false),
            ("the first print short", held(true, at + 90, None), 96, at + 90, true, Skip, false),
            ("a later print past", held(false, at, None), 90, at + 120, true, Fire, false),
            ("a later print short", held(false, at, None), 96, at + 120, true, Skip, false),
        ];
        for (why, mut held, price, print_at, watching, seen_as, first) in rows {
            let price = Decimal::new(price, 0);
            assert_eq!(
                seen_print(&mut held, price, print_at, 0, watching),
                seen_as,
                "{why}"
            );
            assert_eq!(held.first, first, "{why}: first");
        }
        let mut hold = held(true, at, None);
        assert_eq!(
            seen_print(&mut hold, Decimal::new(96, 0), at, 0, true),
            Skip
        );
        assert_eq!(
            seen_print(&mut hold, Decimal::new(94, 0), at + 1, 0, true),
            Fire,
            "short, then past"
        );
    }

    /// The position a level was held over ends at the first step past the
    /// hold's second, or in it past those the book showed when it was held:
    /// one it had seen, the flat a position bought again came from, never
    /// ends the new one.
    #[test]
    fn a_binding_ends_at_the_first_step_the_hold_had_not_seen() {
        for (why, steps, seen, ended) in [
            ("before the hold", vec![(MINUTE - 1, "a")], 0, None),
            ("seen in its second", vec![(MINUTE, "a")], 1, None),
            (
                "one more in it",
                vec![(MINUTE, "a"), (MINUTE, "b")],
                1,
                Some("b"),
            ),
            (
                "a later one",
                vec![(MINUTE, "a"), (MINUTE + 1, "b")],
                1,
                Some("b"),
            ),
        ] {
            let steps: Vec<Step> = (steps.into_iter())
                .map(|(at, id)| Step {
                    instrument: intent::Instrument::Equity {
                        symbol: "AMD".into(),
                    },
                    at,
                    execution_id: Some(id.into()),
                    price: None,
                    before: Decimal::ONE,
                    after: Decimal::ZERO,
                    closed: Decimal::ONE,
                    basis: None,
                    multiplier: None,
                })
                .collect();
            let bound = Bound {
                since: MINUTE,
                seen,
            };
            let step = ended_by(&steps, "AMD", bound);
            assert_eq!(step.and_then(|s| s.execution_id.as_deref()), ended, "{why}");
        }
    }

    /// While its account's close is out, a cross neither fires a level nor
    /// suspends it, and a re-arm keeps the park; once the close is over, the
    /// next print through it fires.
    #[tokio::test]
    async fn a_parked_level_never_fires_and_fires_once_its_close_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&root, "SIM", 2).await;
        let exits = root.exits();
        let two = SupervisedLevel {
            tranche_id: "two".into(),
            ..stop(90)
        };
        let levels = vec![stop(95), two.clone()];
        exits
            .hold(
                "SIM",
                "AMD",
                levels.clone(),
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the feed opens");
        let close = exits.clearances().close("SIM", "AMD", Side::Sell);
        let mut heard = exits.subscribe();
        print(exits, 94.0, live_second() + 60).await;
        drained(&root, "SIM").await;
        assert!(exits_sent(&root, "SIM").is_empty(), "a parked stop fired");
        assert!(suspended(exits).is_empty(), "a parked stop suspended");
        assert_eq!(failures(&mut heard), Vec::<String>::new());

        exits
            .hold("SIM", "AMD", levels, Bind::Fresh(OrderSource::Human))
            .expect("re-armed");
        assert!(exits.clearances().closing("SIM", "AMD"), "still out");

        let held = watched(exits);
        drop(close);
        let watching: Vec<_> = watched(exits).iter().map(|h| (h.from, h.first)).collect();
        assert_eq!(
            watching,
            held.iter().map(|h| (h.from, h.first)).collect::<Vec<_>>()
        );
        print(exits, 94.0, live_second() + 120).await;
        assert_eq!(the_exit(&root, "SIM").await.ref_price, d(94.0));
        assert!(suspended(exits).is_empty());
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![two])]
        );
    }

    /// `trading/exits` names a suspended leg's reason, null on the rest;
    /// `exits.json` keeps the same words.
    #[tokio::test]
    async fn the_exits_node_names_a_suspended_level_and_why() {
        let dir = tempfile::tempdir().unwrap();
        let root = suspended_stop(dir.path()).await;
        let exits = root.exits();
        exits
            .hold("SIM", "AMD", vec![stop(95), target(120)], Bind::Keep)
            .expect("a target added");
        let why = exits
            .suspension("SIM", "AMD", "run", Leg::Stop)
            .expect("suspended");
        assert!(
            why.starts_with("crossed 95 at ") && why.ends_with(" while Taji was closed"),
            "{why}"
        );
        assert_eq!(exits.suspension("SIM", "AMD", "run", Leg::Take), None);

        let node = exits.node()["rows"].clone();
        let legs = &node[0]["owners"][0]["legs"];
        assert_eq!(legs[0]["suspended"], why.as_str(), "{node}");
        assert_eq!(legs[1]["suspended"], Value::Null, "{node}");
        let saved = &exits_file(dir.path())["AMD"]["SIM|human"]["levels"];
        assert_eq!(saved[0]["suspended"], why.as_str(), "{saved}");
        assert_eq!(saved[1].get("suspended"), None, "{saved}");
    }

    /// A relaunch's first net past a spread's stop suspends the tranche,
    /// noted and flagged once, never closed; it stays suspended across the
    /// next quote and another relaunch.
    #[tokio::test]
    async fn a_spreads_first_net_after_a_relaunch_beyond_its_stop_is_suspended() {
        let dir = tempfile::tempdir().unwrap();
        let nets = Arc::new(Nets::default());
        let journal = journal();
        let (first, id) = credit_vertical(
            dir.path(),
            &nets,
            &journal,
            vec![tranche(None, 240)],
            Clock::Wall,
        )
        .await;
        // The crash: nothing more is judged or written.
        first.exits().quiesce();
        drop(first);

        let second = sim_root(dir.path(), &nets, &journal, Clock::Wall).await;
        let mut heard = second.exits().subscribe();
        quote(second.exits(), &nets, &LONG, 50, 60).await;
        assert_eq!(
            row(&second, id).state,
            TrancheState::Supervised,
            "one leg quoted"
        );
        quote(second.exits(), &nets, &SHORT, 300, 310).await;
        assert_eq!(row(&second, id).state, TrancheState::Suspended);
        let note = row(&second, id).note.expect("its reason");
        assert!(
            note.starts_with("crossed its stop 2.40 at ")
                && note.ends_with(" while Taji was closed"),
            "{note}"
        );
        quote(second.exits(), &nets, &LONG, 40, 50).await;
        drained(&second, "SIM").await;
        assert!(
            exits_sent(&second, "SIM").is_empty(),
            "the first net closed it"
        );
        assert_eq!(
            failures(&mut heard),
            vec![format!(
                "flagged: spread {id} tranche 0 on SIM {note}; not sent: close it"
            )]
        );
        second.exits().quiesce();
        drop(second);

        let third = sim_root(dir.path(), &nets, &journal, Clock::Wall).await;
        quote(third.exits(), &nets, &LONG, 40, 50).await;
        quote(third.exits(), &nets, &SHORT, 300, 310).await;
        assert_eq!(row(&third, id).state, TrancheState::Suspended);
        assert_eq!(row(&third, id).note, Some(note));
        assert!(exits_sent(&third, "SIM").is_empty(), "a relaunch closed it");
    }

    /// A print past the stop from before it was held, or at 07:00 ET, before
    /// its equity's open, is not the stop's: it never fires, suspends nor
    /// frames it. The next past it, held and at the 09:30 ET open, fires, once.
    #[tokio::test]
    async fn a_print_from_before_the_hold_or_the_open_is_not_judged() {
        for (case, since, early, price, at) in [
            ("before the hold", MINUTE, MINUTE - 1, 94.0, MINUTE),
            ("before the open", SEVEN_ET - 60, SEVEN_ET, 90.0, OPEN_ET),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let root = one_under_a_stop(dir.path(), OrderSource::Human).await;
            let exits = root.exits();
            held_since(exits, "AMD", since);
            let mut heard = exits.subscribe();

            print(exits, 90.0, early).await;
            drained(&root, "SIM").await;
            assert!(exits_sent(&root, "SIM").is_empty(), "judged {case}");
            assert!(suspended(exits).is_empty(), "flagged");
            assert_eq!(failures(&mut heard), Vec::<String>::new());

            print(exits, price, at).await;
            assert_eq!(the_exit(&root, "SIM").await.ref_price, d(price));
            print(exits, 89.0, at + 1).await;
            drained(&root, "SIM").await;
            assert_eq!(exits_sent(&root, "SIM").len(), 1, "fired once");
        }
    }

    /// The computer's clock runs ten minutes ahead of the feed's. Prints that
    /// arrive after the stop was held, stamped ten minutes back by the feed,
    /// fall through it: it fires.
    #[tokio::test]
    async fn a_stop_held_on_a_fast_clock_fires_on_the_feeds_prints() {
        let dir = tempfile::tempdir().unwrap();
        let root = one_under_a_stop(dir.path(), OrderSource::Human).await;
        let exits = root.exits();
        let held = MINUTE + 3_600;
        held_since(exits, "AMD", held);
        let mut heard = exits.subscribe();
        for (n, price) in [(1, 96.0), (2, 94.0), (3, 90.0)] {
            let stamped = amd_print(taji_alpaca::provider(), price, held + n - 600);
            let Update::Trade(print) = stamped else {
                unreachable!()
            };
            let arrives = Update::Trade(taji_brokerage::TradeTick {
                ts_init: (held + n) * 1_000_000_000,
                ..print
            });
            exits.judged(&amd_key(), arrives).await;
        }
        drained(&root, "SIM").await;
        assert_eq!(
            (exits_sent(&root, "SIM").len(), failures(&mut heard)),
            (1, Vec::<String>::new()),
            "exits sent, and what the trader is told"
        );
    }

    /// A feed runs behind the clock only as two prints a second or more apart,
    /// as late as each other, show it: never one, nor old ones sent again.
    #[test]
    fn a_feed_is_behind_the_clock_as_live_prints_show() {
        /// A print's stamp and when it was taken, in ms.
        type Taken = (Option<i64>, i64);
        // (why, its prints) → behind, in s
        #[rustfmt::skip] // one row per case reads as the rule's table
        let rows: [(&str, &[Taken], i64); 9] = [
            ("one print", &[(Some(-600_000), 0)], 0),
            ("two as late", &[(Some(-600_000), 0), (Some(-599_000), 1_000)], 598),
            ("and kept", &[(Some(-600_000), 0), (Some(-599_000), 1_000), (Some(1_900), 2_000)], 598),
            ("old ones in a burst", &[(Some(-600_000), 0), (Some(-599_500), 10), (Some(-599_100), 20)], 0),
            ("a backlog catching up", &[(Some(-600_000), 0), (Some(-300_000), 1_000), (Some(1_900), 2_000)], 0),
            ("one old one again", &[(Some(-600_000), 0), (Some(-600_000), 1_000), (Some(-600_000), 5_000)], 0),
            ("an old one, then live", &[(Some(-600_000), 0), (Some(900), 1_000), (Some(2_900), 3_000)], 0),
            ("late on its way alone", &[(Some(-1_500), 0), (Some(-500), 1_000)], 0),
            ("a slow clock", &[(Some(600_000), 0), (Some(601_000), 1_000)], 0),
        ];
        for (why, prints, behind) in rows {
            let mut shown = Behind::default();
            let mut last = 0;
            for &(stamped, taken) in prints {
                let mut update = amd_print(taji_alpaca::provider(), 96.0, MINUTE);
                let Update::Trade(print) = &mut update else {
                    unreachable!()
                };
                print.ts_event = stamped.map(|ms| ms * 1_000_000);
                print.ts_init = taken * 1_000_000;
                last = shown.read(&update);
            }
            assert_eq!(last, behind, "{why}");
        }
    }

    /// An order held on a clock ten minutes ahead of the feed's fires on the
    /// feed's prints from after its hold, and on none from before it.
    #[tokio::test]
    async fn an_order_held_on_a_fast_clock_fires_on_the_feeds_prints() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path(), &["SIM"], &FakeStream::new()).await;
        let id = held_spy(&root, "SIM").await;
        let at = next_open() + 1_200;
        root.exits().held_at(id, at);
        for (price, after, sent) in [(5_001.0, -2, 0), (4_999.0, -1, 0), (4_999.0, 2, 1)] {
            let mut update = update_of(equity_print("SPX", price, at + after - 600));
            let Update::Trade(print) = &mut update else {
                unreachable!()
            };
            print.ts_init = (at + after) * 1_000_000_000;
            root.exits().judged(&spx_key(), update).await;
            drained(&root, "SIM").await;
            assert_eq!(sent_spy(&root, "SIM").len(), sent, "taken {after} s after");
        }
    }

    /// A root on a TradeStation hub whose tick upstreams the test drives
    /// through the returned slot.
    async fn spx_root(
        dir: &Path,
        accounts: &[&str],
    ) -> (Arc<TradingRoot>, crate::hub::tests::TickSender) {
        let (hub, slot) = crate::hub::tests::hub_serving_ticks(taji_tradestation::provider());
        let root = TradingRoot::boot(&config(dir, accounts, hub))
            .await
            .expect("the sim arms");
        (root, slot)
    }

    fn spx_on(predicate: supervisor::Predicate, judge: Judge) -> On {
        On {
            symbol: "index:SPX".parse().unwrap(),
            judge,
            predicate,
        }
    }

    /// AMD's stop at SPX `at`, judged on `judge`'s side of `predicate`.
    fn spx_stop(at: i64, predicate: supervisor::Predicate, judge: Judge) -> SupervisedLevel {
        let on = spx_on(predicate, judge);
        SupervisedLevel {
            direction: on.direction(),
            on: Some(on),
            ..stop(at)
        }
    }

    fn le_tick(at: i64) -> SupervisedLevel {
        spx_stop(at, supervisor::Predicate::Le, Judge::Tick)
    }

    /// An SPX print at `price` stamped `at`, `delayed` as its vendor marks it.
    fn spx_print(price: i64, at: i64, delayed: Option<bool>) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: "SPX".into(),
            class: taji_brokerage::InstrumentClass::Index,
            provider: taji_tradestation::provider(),
            price: Decimal::new(price, 0),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    }

    /// An SPX quote, `bid` by `ask`, stamped `at`.
    fn spx_quote(bid: i64, ask: i64, at: i64) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            symbol: "SPX".into(),
            class: taji_brokerage::InstrumentClass::Index,
            provider: taji_tradestation::provider(),
            bid_price: Some(Decimal::new(bid, 0)),
            ask_price: Some(Decimal::new(ask, 0)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed: Some(false),
            halted: None,
            session: None,
        })
    }

    /// The tick upstream opened since `slot` was last emptied.
    async fn upstream(slot: &crate::hub::tests::TickSender) -> crate::hub::TickTx {
        let mut tx = None;
        settle("a tick upstream opened", || {
            tx = slot.lock().unwrap().clone();
            tx.is_some()
        })
        .await;
        tx.expect("opened")
    }

    /// `levels` held on `account`'s AMD as a human's, judged from
    /// [`MINUTE`] on; the SPX upstream they opened.
    async fn hold_on_spx(
        root: &Arc<TradingRoot>,
        slot: &crate::hub::tests::TickSender,
        account: &str,
        levels: Vec<SupervisedLevel>,
    ) -> crate::hub::TickTx {
        *slot.lock().unwrap() = None;
        root.exits()
            .hold(account, "AMD", levels, Bind::Fresh(OrderSource::Human))
            .expect("the stream opens");
        held_since(root.exits(), "AMD", MINUTE - 60);
        upstream(slot).await
    }

    /// AMD's stop at SPX 5800: what its judge does not read, or not at the
    /// level, or stamped outside AMD's own session, is neither judged nor
    /// flagged; the next that crosses closes AMD as the human's exit, once.
    #[tokio::test(start_paused = true)]
    async fn a_stop_on_another_symbol_closes_the_position_once_on_what_its_judge_reads() {
        let bid = spx_stop(
            5800,
            supervisor::Predicate::Le,
            Judge::Quote(QuoteSide::Bid),
        );
        for (case, level, shares, quiet, crossing) in [
            (
                "a print above the level",
                le_tick(5800),
                3,
                vec![spx_print(5801, MINUTE, Some(false))],
                spx_print(5800, MINUTE + 1, Some(false)),
            ),
            (
                "a print and the ask, judged on the bid",
                bid,
                1,
                vec![
                    spx_print(5790, MINUTE, Some(false)),
                    spx_quote(5801, 5799, MINUTE + 1),
                ],
                spx_quote(5800, 5802, MINUTE + 2),
            ),
            (
                "a print before the position's open",
                le_tick(5800),
                1,
                vec![spx_print(5790, MINUTE - 3600, Some(false))],
                spx_print(5790, MINUTE, Some(false)),
            ),
        ] {
            eprintln!("case: {case}");
            let dir = tempfile::tempdir().unwrap();
            let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
            hold_shares(&root, "SIM", shares).await;
            let shares = Decimal::new(shares, 0);
            let level = SupervisedLevel {
                qty: shares,
                ..level
            };
            let spx = hold_on_spx(&root, &slot, "SIM", vec![level]).await;
            let exits = root.exits();
            held_since(exits, "AMD", MINUTE - 7200);
            let mut heard = exits.subscribe();

            for tick in quiet {
                spx.send(tick).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert!(exits_sent(&root, "SIM").is_empty(), "judged {case}");
            assert!(suspended(exits).is_empty(), "flagged");
            assert_eq!(failures(&mut heard), Vec::<String>::new());

            spx.send(crossing).unwrap();
            let exit = the_exit(&root, "SIM").await;
            assert_eq!(exit.source, OrderSource::Exit(Box::new(OrderSource::Human)));
            let OrderKind::Order { side, qty, .. } = exit.kind else {
                panic!("a market close: {:?}", exit.kind);
            };
            assert_eq!((side, qty), (Side::Sell, shares));
            assert!(exits.held("SIM", "AMD").is_empty());

            let _ = spx.send(spx_print(5790, MINUTE + 2, Some(false)));
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(exits_sent(&root, "SIM").len(), 1, "fired once");
        }
    }

    /// AMD's own stop and one on SPX: an AMD print trips AMD's alone, and what
    /// is left reads SPX's stream alone.
    #[tokio::test]
    async fn a_stop_on_another_symbol_reads_that_symbols_stream_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        hold_shares(&root, "SIM", 2).await;
        let exits = root.exits();
        let spx = SupervisedLevel {
            tranche_id: "spx".into(),
            ..le_tick(5800)
        };
        hold_on_spx(&root, &slot, "SIM", vec![stop(95), spx.clone()]).await;

        print(exits, 1.0, MINUTE).await;
        the_exit(&root, "SIM").await;
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![spx])],
            "the print tripped its own stop only"
        );
        settle("AMD's stream ended", || {
            !exits.streams().contains_key(&amd_key())
        })
        .await;
        assert_eq!(
            exits.streams().keys().cloned().collect::<Vec<_>>(),
            [("index:SPX".parse().unwrap(), DataProduct::Quotes)],
            "one tick stream: an index's prints ride its quotes"
        );
        let node = exits.node()["rows"].clone();
        let on = &node[0]["owners"][0]["legs"][0]["on"];
        assert_eq!(on["symbol"], "index:$SPX", "{node}");
        assert_eq!(on["predicate"], "le", "{node}");
        let feed = &node[0]["owners"][0]["legs"][0]["feed"];
        assert_eq!(feed["product"], "quotes", "{node}");
    }

    #[tokio::test(start_paused = true)]
    async fn two_accounts_share_one_stream() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM", "SIM0000"]).await;
        hold_shares(&root, "SIM", 1).await;
        hold_shares(&root, "SIM0000", 1).await;
        let spx = hold_on_spx(&root, &slot, "SIM", vec![le_tick(5800)]).await;
        *slot.lock().unwrap() = None;
        root.exits()
            .hold(
                "SIM0000",
                "AMD",
                vec![le_tick(5790)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the same stream");
        held_since(root.exits(), "AMD", MINUTE - 60);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(slot.lock().unwrap().is_none(), "no second upstream");
        assert_eq!(root.exits().streams().len(), 1);

        spx.send(spx_print(5785, MINUTE, Some(false))).unwrap();
        the_exit(&root, "SIM").await;
        the_exit(&root, "SIM0000").await;
    }

    #[tokio::test]
    async fn a_cross_while_taji_was_closed_is_flagged_never_fired() {
        let dir = tempfile::tempdir().unwrap();
        let (first, slot) = spx_root(dir.path(), &["SIM"]).await;
        hold_shares(&first, "SIM", 1).await;
        hold_on_spx(&first, &slot, "SIM", vec![le_tick(5800)]).await;
        drop(first);

        let (second, slot) = spx_root(dir.path(), &["SIM"]).await;
        let exits = second.exits();
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![le_tick(5800)])]
        );
        let spx = upstream(&slot).await;
        spx.send(spx_print(5790, live_second(), Some(false)))
            .unwrap();
        settle("the cross is flagged", || {
            exits.suspension("SIM", "AMD", "run", Leg::Stop).is_some()
        })
        .await;
        let why = exits.suspension("SIM", "AMD", "run", Leg::Stop).unwrap();
        assert!(why.starts_with("index:$SPX crossed 5800 at "), "{why}");
        assert!(why.ends_with("while Taji was closed"), "{why}");
        drained(&second, "SIM").await;
        assert!(exits_sent(&second, "SIM").is_empty(), "never fired");
        let saved = &exits_file(dir.path())["AMD"];
        assert!(saved.to_string().contains("index:$SPX"), "{saved}");
        assert!(
            saved.to_string().contains("while Taji was closed"),
            "{saved}"
        );
    }

    #[tokio::test]
    async fn a_flat_position_releases_the_stop_on_the_next_print() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let spx = hold_on_spx(&root, &slot, "SIM", vec![le_tick(5800)]).await;
        let model = crate::model::TradingModel::boot(&root, "SIM");
        model.mark("AMD", Decimal::new(100, 0), taji_types::clock::now());
        model
            .place_at_market(
                &"equity:AMD".parse().unwrap(),
                Side::Sell,
                Decimal::ONE,
                false,
            )
            .await
            .expect("the sim fills at market");
        settle("flat", || {
            !root
                .read_model()
                .book("SIM")
                .iter()
                .any(|row| row.symbol() == "AMD" && !row.net.is_zero())
        })
        .await;
        let mut heard = exits.subscribe();

        spx.send(spx_print(5805, MINUTE, Some(false))).unwrap();
        settle("released", || exits.held("SIM", "AMD").is_empty()).await;
        assert!(failures(&mut heard).iter().any(|f| f.contains("released")));
        assert!(exits.streams().is_empty(), "its stream aborted");
        assert!(exits_sent(&root, "SIM").is_empty());
    }

    /// The live price is what the stream last printed. A silent feed, a tick
    /// whose quotes give no print within [`PROBE_WAIT`] (in the frame's words)
    /// and a feed streamed only delayed are each refused.
    #[tokio::test]
    async fn current_reads_the_live_price_or_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let spx = hold_on_spx(&root, &slot, "SIM", vec![le_tick(5800)]).await;
        // In SPX's session, not the clock's: the hub drops a print outside it.
        spx.send(spx_print(5805, MINUTE, Some(false))).unwrap();
        let on = spx_on(supervisor::Predicate::Le, Judge::Tick);
        settle("live", || {
            exits
                .streams()
                .values()
                .any(|s| s.state == StreamState::Live)
        })
        .await;
        assert_eq!(
            exits.current(&on).await.unwrap(),
            (Decimal::new(5805, 0), MINUTE)
        );

        let ndx = On {
            symbol: "index:NDX".parse().unwrap(),
            ..on.clone()
        };
        let Err(TradingError::NoSource(why)) = exits.current(&ndx).await else {
            panic!("a silent feed priced");
        };
        assert_eq!(why, "index:$NDX: no live tick price yet");

        *slot.lock().unwrap() = None;
        let quoting = tokio::spawn({
            let slot = slot.clone();
            async move {
                let tx = upstream(&slot).await;
                tx.send(ts_quote(CALL, InstrumentClass::Option, 90, 91, MINUTE))
                    .unwrap();
                tx
            }
        });
        let checked = exits.current(&call_on()).await;
        let _held = quoting.await;
        let item = crate::hub::untyped_item(CALL).unwrap();
        let Err(TradingError::NoSource(why)) = checked else {
            panic!("priced on quotes alone: {checked:?}");
        };
        assert_eq!(
            why,
            unpriced_words(&item, Some(taji_tradestation::provider()))
        );

        root.hub().seat_grants(
            taji_tradestation::provider(),
            BTreeMap::from([(
                taji_brokerage::InstrumentClass::Index,
                Some(crate::hub::grants::ClassGrant {
                    access: Some(taji_brokerage::data_request::Access::Delayed { late_s: 900 }),
                    ..Default::default()
                }),
            )]),
        );
        let Err(TradingError::NoSource(why)) = exits.current(&ndx).await else {
            panic!("a delayed-only feed priced");
        };
        assert!(why.contains("only a delayed source streams it"), "{why}");
    }

    /// 07:00 and 09:30 ET on [`MINUTE`]'s day.
    const SEVEN_ET: i64 = MINUTE - 9_060;
    const OPEN_ET: i64 = MINUTE - 60;

    /// A TradeStation print of `symbol` at `price`, stamped `at`.
    fn ts_print(
        symbol: &str,
        class: InstrumentClass,
        price: i64,
        at: i64,
    ) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: symbol.into(),
            class,
            provider: taji_tradestation::provider(),
            price: Decimal::new(price, 0),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    }

    /// A TradeStation quote of `symbol`, `bid` by `ask`, stamped `at`.
    fn ts_quote(
        symbol: &str,
        class: InstrumentClass,
        bid: i64,
        ask: i64,
        at: i64,
    ) -> crate::hub::TickEvent {
        crate::hub::TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            symbol: symbol.into(),
            class,
            provider: taji_tradestation::provider(),
            bid_price: Some(Decimal::new(bid, 0)),
            ask_price: Some(Decimal::new(ask, 0)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(at * 1_000_000_000),
            ts_init: at * 1_000_000_000,
            delayed: Some(false),
            halted: None,
            session: None,
        })
    }

    const CALL: &str = "SPXW261106C07700000";

    /// `levels` held on one CALL on SIM as a human's, judged from
    /// [`MINUTE`] on; the upstream they opened.
    async fn hold_a_call(
        root: &Arc<TradingRoot>,
        slot: &crate::hub::tests::TickSender,
        levels: Vec<SupervisedLevel>,
    ) -> crate::hub::TickTx {
        hold_in(root, "SIM", CALL, 1).await;
        *slot.lock().unwrap() = None;
        (root.exits())
            .hold("SIM", CALL, levels, Bind::Fresh(OrderSource::Human))
            .expect("the stream opens");
        held_since(root.exits(), CALL, MINUTE - 60);
        upstream(slot).await
    }

    /// An option's own stop is judged on its quotes, none of which pairs a
    /// print: a bid alone through it judges nothing, the whole quote through
    /// it (the ask) fires.
    #[tokio::test(start_paused = true)]
    async fn an_option_stop_fires_when_its_whole_quote_crosses() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        let call = hold_a_call(&root, &slot, vec![stop(95)]).await;
        let item = crate::hub::untyped_item(CALL).unwrap();
        assert_eq!(
            root.exits().streams().keys().cloned().collect::<Vec<_>>(),
            [(item, DataProduct::Quotes)]
        );

        call.send(ts_quote(CALL, InstrumentClass::Option, 94, 96, MINUTE))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(exits_sent(&root, "SIM").is_empty(), "the bid alone judged");
        call.send(ts_quote(CALL, InstrumentClass::Option, 93, 95, MINUTE + 1))
            .unwrap();
        assert_eq!(
            the_exit(&root, "SIM").await.ref_price_asof.as_second(),
            MINUTE + 1
        );
    }

    /// An index's quotes carry its last and no bid or ask: a level or rule on
    /// one naming no judge reads its prints, as an option's reads its sides.
    #[test]
    fn an_index_rule_naming_no_judge_reads_its_prints() {
        let spx: Subject = "index:SPX".parse().unwrap();
        assert_eq!(own_judge(&spx, true), Judge::Tick);
        assert_eq!(own_judge(&spx, false), Judge::Tick);
        let call = crate::hub::untyped_item(CALL).unwrap();
        assert_eq!(own_judge(&call, true), Judge::Quote(QuoteSide::Ask));
    }

    /// An MNQ buy held until a call's price is at or below 95, naming no
    /// judge, is judged on the call's ask: it fires on quotes with no print.
    #[tokio::test]
    async fn an_activation_on_a_call_fires_on_its_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let (root, _slot) = spx_root(dir.path(), &["SIM"]).await;
        let key = judged_key(CALL, Judge::Quote(QuoteSide::Ask));
        let order = when(mnq_buy(), CALL, intent::Predicate::Lte, 95, None);
        let quote = |bid, ask, at| ts_quote(CALL, InstrumentClass::Option, bid, ask, at);
        let id = held_order(&root, order, &key, quote(95, 96, now())).await;
        root.exits().held_at(id, MINUTE - 60);

        (root.exits())
            .judged(&key, update_of(quote(94, 95, MINUTE)))
            .await;
        settle("the order was sent", || {
            !sent_in(&root, "SIM", "MNQZ26").is_empty()
        })
        .await;
        assert_eq!(sent_in(&root, "SIM", "MNQZ26")[0].intent_id, id);
    }

    /// A CALL stop judged on its own prints, `tick` named.
    fn call_tick(at: i64) -> SupervisedLevel {
        SupervisedLevel {
            on: Some(call_on()),
            ..stop(at)
        }
    }

    fn call_on() -> On {
        On {
            symbol: crate::hub::untyped_item(CALL).unwrap(),
            judge: Judge::Tick,
            predicate: supervisor::Predicate::Le,
        }
    }

    /// Guard 4: a tick level's quote stream that carried no print for
    /// [`PROBE_WAIT`] is framed once; nothing is judged.
    #[tokio::test(start_paused = true)]
    async fn quotes_with_no_print_under_a_tick_level_are_framed_once() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        let call = hold_a_call(&root, &slot, vec![call_tick(95)]).await;
        let exits = root.exits();
        let key = (crate::hub::untyped_item(CALL).unwrap(), DataProduct::Quotes);
        let mut heard = exits.subscribe();
        let quote = |at| ts_quote(CALL, InstrumentClass::Option, 90, 91, at);

        call.send(quote(MINUTE)).unwrap();
        settle("quoted", || exits.streams()[&key].quoted.is_some()).await;
        exits.streams().get_mut(&key).unwrap().quoted =
            Some(tokio::time::Instant::now() - PROBE_WAIT);
        for at in [MINUTE + 1, MINUTE + 2] {
            call.send(quote(at)).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let said = unpriced_words(&key.0, Some(taji_tradestation::provider()));
        assert_eq!(failures(&mut heard), vec![said]);
        assert!(exits_sent(&root, "SIM").is_empty());
    }

    /// A stream whose source shuts for its hours is lapsed in the read, its
    /// feed kept: a price ask, a held activation and an arm on a shut source
    /// are refused at once in its words, and the first live print through
    /// the level after it fires.
    #[tokio::test]
    async fn a_shut_stream_reads_lapsed_refuses_in_its_words_and_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let (root, slot) = spx_root(dir.path(), &["SIM"]).await;
        hold_shares(&root, "SIM", 1).await;
        let exits = root.exits();
        let spx = hold_on_spx(&root, &slot, "SIM", vec![le_tick(5800)]).await;
        spx.send(spx_print(5805, MINUTE, Some(false))).unwrap();
        let key = ("index:SPX".parse().unwrap(), DataProduct::Quotes);
        settle("live", || exits.streams()[&key].state == StreamState::Live).await;
        let mut heard = exits.subscribe();

        let said = "tradestation: index quotes publish 09:30 to 16:00 ET";
        root.hub().shut_ticks(Some(said));
        spx.send(crate::hub::TickEvent::Shut(said.into())).unwrap();
        settle("shut", || exits.streams()[&key].state != StreamState::Live).await;
        let feed = &exits.node()["rows"][0]["owners"][0]["legs"][0]["feed"];
        assert_eq!(
            (&feed["state"], &feed["reason"]),
            (&json!("lapsed"), &json!(said))
        );
        assert_eq!(
            failures(&mut heard),
            [format!(
                "feed for index:$SPX quotes lapsed: {said}; resumes with its next row"
            )]
        );

        let Err(TradingError::NoSource(why)) = exits
            .current(&spx_on(supervisor::Predicate::Le, Judge::Tick))
            .await
        else {
            panic!("priced while shut");
        };
        assert_eq!(why, format!("index:$SPX: {said}"));
        let intent = spy_when_spx_below("SIM").compose().intent().clone();
        let Err(TradingError::NoSource(why)) = exits.activate(intent, Track::Ack).await else {
            panic!("held while shut");
        };
        assert_eq!(why, format!("equity:SPX: {said}"));

        root.hub().shut_ticks(None);
        spx.send(spx_print(5790, MINUTE + 1, Some(false))).unwrap();
        assert_eq!(
            the_exit(&root, "SIM").await.ref_price_asof.as_second(),
            MINUTE + 1
        );
    }

    /// A future's own stop is judged on its whole Globex tape, read off its
    /// prints alone: a print past it at 16:30 ET, after RTH's close, at 20:00
    /// ET or at 20:30 ET fires.
    #[tokio::test]
    async fn a_future_stop_fires_outside_rth() {
        for (future, at) in [
            ("MNQZ26", MINUTE + 37_740),
            ("ESZ26", MINUTE + 25_140),
            ("ESZ26", MINUTE + 39_540),
        ] {
            eprintln!("case: {future} at {at}");
            let dir = tempfile::tempdir().unwrap();
            let (hub, slot) = crate::hub::tests::hub_serving_ticks(taji_tradestation::provider());
            // Still, so the hold's mark never ages past what fills it.
            let root = TradingRoot::boot_on(
                &config(dir.path(), &["SIM"], hub),
                Clock::Virtual(open_clock()),
            )
            .await
            .expect("the sim arms");
            hold_in(&root, "SIM", future, 1).await;
            *slot.lock().unwrap() = None;
            (root.exits())
                .hold(
                    "SIM",
                    future,
                    vec![stop(95)],
                    Bind::Fresh(OrderSource::Human),
                )
                .expect("the stream opens");
            held_since(root.exits(), future, MINUTE);
            let prints = upstream(&slot).await;
            assert_eq!(
                root.exits()
                    .streams()
                    .keys()
                    .map(|k| k.1)
                    .collect::<Vec<_>>(),
                [DataProduct::Trades]
            );
            prints
                .send(ts_print(future, InstrumentClass::Future, 94, at))
                .unwrap();
            assert_eq!(the_exit(&root, "SIM").await.ref_price_asof.as_second(), at);
        }
    }

    /// A stop whose close is refused before its submit (a future whose point
    /// value no one states) stays held, said once: more prints through it in
    /// that second send and say nothing; once the point value is known, a
    /// print in a later second sends the close.
    #[tokio::test]
    async fn a_level_refused_unsent_is_said_once() {
        const XY: &str = "XYZ26";
        let dir = tempfile::tempdir().unwrap();
        let (root, _slot) = spx_root(dir.path(), &["SIM"]).await;
        let model = crate::model::TradingModel::boot(&root, "SIM");
        settle("the boot's pass seated the venue", || {
            root.read_model().venue_held().as_of("SIM").is_some()
        })
        .await;
        (model.seed_fill(
            taji_types::ids::mint("intent"),
            XY,
            Decimal::ONE,
            Decimal::new(100, 0),
            "x-open",
        ))
        .await;
        settle("the book holds it", || {
            (root.read_model().book("SIM").iter()).any(|row| row.symbol() == XY)
        })
        .await;
        let exits = root.exits();
        (exits.hold("SIM", XY, vec![stop(95)], Bind::Fresh(OrderSource::Human)))
            .expect("the stream opens");
        held_since(exits, XY, MINUTE);
        let key = key_of(XY, &stop(95)).unwrap();
        let print = |at| {
            let crate::hub::TickEvent::Trade(trade) = ts_print(XY, InstrumentClass::Future, 94, at)
            else {
                unreachable!()
            };
            Update::Trade(trade)
        };
        let mut heard = exits.subscribe();

        for _ in 0..3 {
            exits.judged(&key, print(MINUTE + 60)).await;
        }
        drained(&root, "SIM").await;
        assert!(exits_sent(&root, "SIM").is_empty(), "refused unsent");
        let said = failures(&mut heard);
        let unsent: Vec<&String> = (said.iter())
            .filter(|s| s.contains("did not fire"))
            .collect();
        assert_eq!(unsent.len(), 1, "{said:?}");
        assert!(
            unsent[0].contains("has not stated its point value")
                && unsent[0].ends_with("; still watching"),
            "{said:?}"
        );
        assert_eq!(
            exits.held("SIM", XY),
            vec![(OrderSource::Human, vec![stop(95)])],
            "still held"
        );

        root.read_model().set_multiplier(XY, Decimal::new(50, 0));
        exits.judged(&key, print(MINUTE + 120)).await;
        assert_eq!(the_exit(&root, "SIM").await.ref_price, Decimal::new(94, 0));
    }

    /// A saved level whose stream will not open at boot is held lapsed,
    /// framed, and reopened once a live source answers: its first print past
    /// the stop then suspends it, as any first print after a relaunch.
    #[tokio::test]
    async fn a_boot_holds_a_level_whose_stream_is_refused_lapsed_and_reopens_it() {
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let first = root(dir.path(), &["SIM"], &vendor).await;
        hold_shares(&first, "SIM", 1).await;
        (first.exits())
            .hold(
                "SIM",
                "AMD",
                vec![stop(95)],
                Bind::Fresh(OrderSource::Human),
            )
            .expect("the stream opens");
        drop(first);

        let hub = hub_over(FakeStream::new());
        let slot = hub.serve_ticks();
        delayed_equities(&hub);
        let second = TradingRoot::boot(&config(dir.path(), &["SIM"], hub.clone()))
            .await
            .expect("the sim arms");
        let exits = second.exits();
        assert_eq!(
            exits.held("SIM", "AMD"),
            vec![(OrderSource::Human, vec![stop(95)])]
        );
        let StreamState::Lapsed(why) = exits.streams()[&amd_key()].state.clone() else {
            panic!("opened on a delayed source");
        };
        assert!(why.contains("only a delayed source streams it"), "{why}");

        equities_on(&hub, taji_brokerage::data_request::Access::Realtime);
        let mut live = None;
        settle("reopened onto the live source", || {
            live = slot.lock().unwrap().clone();
            live.is_some()
        })
        .await;
        let live = live.expect("reopened onto the live source");
        settle("the read back landed", || !exits.reading_back("SIM")).await;
        live.send(amd_tick(
            taji_alpaca::provider(),
            90.0,
            live_second(),
            Some(false),
        ))
        .unwrap();
        settle("suspended", || !suspended(exits).is_empty()).await;
        assert!(exits_sent(&second, "SIM").is_empty());
    }

    /// A broker holding 4 AMD off one filled order, which it lists as it was before the fill
    /// while `0` is set; its positions are never old.
    struct OldList(std::sync::atomic::AtomicBool);

    impl ExecutionOps for OldList {
        fn broker_id(&self) -> &'static str {
            "sim"
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            taji_brokerage::capabilities::CapabilityMatrix::default()
        }
        fn expected_ref(&self, _: &OrderIntent) -> Option<String> {
            None
        }
        fn place_order(
            &self,
            _: &str,
            _: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Unsupported("unused".into())) })
        }
        fn order_status(
            &self,
            _: &str,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Unsupported("unused".into())) })
        }
        fn orders_since(
            &self,
            _: &str,
            _: &str,
            _: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            let old = self.0.load(std::sync::atomic::Ordering::SeqCst);
            let four = Decimal::new(4, 0);
            let fill = taji_brokerage::execution::Execution {
                price: Decimal::ONE_HUNDRED,
                quantity: four,
                timestamp: "2026-11-18T17:00:00Z".into(),
                execution_id: Some("e1".into()),
                fee: None,
                fee_in_kind: None,
                corrects: None,
            };
            let order = OrderSnapshot {
                order_id: "o1".into(),
                native_id: Some("o1".into()),
                ref_id: None,
                state: if old { "new" } else { "filled" }.into(),
                cancelable: old,
                legs: vec![taji_brokerage::execution::LegState {
                    instrument_id: "AMD".into(),
                    side: Side::Buy,
                    executions: (!old).then_some(fill).into_iter().collect(),
                    role: None,
                    order_id: None,
                    state: None,
                    tranche: None,
                    price: None,
                    filled: Some(if old { Decimal::ZERO } else { four }),
                    limit: None,
                }],
                asked: None,
                why: None,
            };
            Box::pin(async move { Ok(vec![order]) })
        }
        fn positions(
            &self,
            _: &str,
            _: &str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<taji_brokerage::execution::InstrumentPosition>,
                            BrokerageError,
                        >,
                    > + Send
                    + '_,
            >,
        > {
            Box::pin(async {
                Ok(vec![taji_brokerage::execution::InstrumentPosition {
                    instrument_id: "AMD".into(),
                    side_quantity: Decimal::new(4, 0),
                    avg_entry_price: Some(Decimal::ONE_HUNDRED),
                    current_price: None,
                }])
            })
        }
        fn cancel_order(
            &self,
            _: &str,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            Box::pin(async { Err(BrokerageError::Unsupported("unused".into())) })
        }
    }

    /// One order list older than a fill already booked, the positions beside it still holding
    /// the shares, and a trade printing above the stop meanwhile: the stop is still held.
    #[tokio::test(start_paused = true)]
    async fn an_older_order_list_never_drops_a_held_stop() {
        use crate::root::tests::{ACCOUNT, holds};
        use stadium::journal::Journal;
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().unwrap();
        let (clock, journal, four) = (open_clock(), journal(), Decimal::new(4, 0));
        let bought = holds(
            &OrderSource::Human,
            "AMD",
            four,
            Decimal::ONE_HUNDRED,
            clock.now(),
        );
        journal.append_money(&bought).await.unwrap();
        let venue = Arc::new(OldList(false.into()));
        let ops: Arc<dyn ExecutionOps> = venue.clone();
        let root = TradingRoot::boot_clocked(
            &config(dir.path(), &[ACCOUNT], hub_over(FakeStream::new())),
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal,
            Clock::Virtual(clock.clone()),
        )
        .await
        .expect("the venue arms");
        let pass = || async {
            clock.advance(1);
            root.sighted(ACCOUNT).await.expect("a pass");
            drained(&root, ACCOUNT).await;
        };
        pass().await;
        let exits = root.exits();
        let level = SupervisedLevel {
            qty: four,
            ..stop(95)
        };
        let owner = OrderSource::Human;
        (exits.hold(ACCOUNT, "AMD", vec![level.clone()], Bind::Fresh(owner)))
            .expect("the feed opens");
        held_since(exits, "AMD", MINUTE - 60);
        let mut heard = exits.subscribe();

        venue.0.store(true, Ordering::SeqCst);
        pass().await;
        print(exits, 100.0, MINUTE).await;
        venue.0.store(false, Ordering::SeqCst);
        pass().await;
        print(exits, 100.0, MINUTE + 1).await;

        let nets: Vec<Decimal> = (root.read_model().book(ACCOUNT).iter())
            .map(|row| row.net)
            .collect();
        assert_eq!(nets, [four], "the shares are held throughout");
        assert_eq!(
            exits.held(ACCOUNT, "AMD"),
            vec![(OrderSource::Human, vec![level])],
            "{:?}",
            failures(&mut heard)
        );
    }
}
