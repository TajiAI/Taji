//! Deterministic in-crate `ExecutionOps` broker: the `taji_sim` row and
//! stadium's test double. No wall-clock sleeps: time is an injected
//! [`Clock`], prices an injected [`Marks`] (1m bars, a live quote, a print).
//! Every resting order fills by [`taji_brokerage::fill::judge`], the
//! backtest's rule. A resting equity order fills whole off its quote stream,
//! delayed or not, and is refused where none streams. An equity fill's `why`
//! names the provider, kind and instant of the price it took, and `delayed`
//! where that tick says so. Each read judges one price, its side of a usable
//! quote (newer than the order, not crossed, at most [`QUOTE_STALE`] old, in
//! its session), else the newest print newer than the order in its session,
//! as a flat bar; the backtest judges closed bars by the same `judge`. With
//! no quote stream and no forming frames the print moves only as each minute
//! closes. Every other class rests on bars: it fills whole off the first bar
//! `judge` fills it on, opened at or after the order was placed (never the
//! bar it was placed in, as the backtest never judges it), before its TIF
//! expires, judged against every bar closed since the order's last read.
//!
//! - Options: a 4-leg condor under the scripted behaviours ([`Script`]); an
//!   unscripted spread on a clocked sim with marks rests until its net
//!   ([`Marks::net`], sampled at the read) fills it by `NetMid` on the minute
//!   at or after its placement, each leg at its mid with the residual on the
//!   first leg so the fill's net is the resting net, its legs at one expiry
//!   or several; with no net it rests
//!   `confirmed`, and one whose net has no time is refused at its placement.
//!   `replace_order` moves the resting net, the id kept. A
//!   scripted leg leaves `positions()` once its expiry has settled.
//! - Futures: a Market fills one leg at the intent's `ref_price`, at the
//!   placing instant on a clocked sim, else after `default_fill_after_polls`
//!   polls; a clocked sim refuses it outside the contract's Globex session
//!   ([`taji_brokerage::calendar::trades_at`]), as a close is. Limit, Stop and
//!   StopLimit rest on bars, in any hour, a Day order working to 17:00 ET,
//!   watched from placement (`Marks::watch`) and judged off the minute still
//!   forming (`Marks::forming`, never the minute it was placed in) as well as
//!   the closed ones: a fill the backtest's closed bar would give a minute
//!   later.
//! - Crypto: Market fills as an equity's does, in any hour (at its
//!   `ref_price` on a sim without marks); Limit, Stop and StopLimit rest on
//!   bars, in any hour, Gtc, Ioc or Fok, and are refused where no live 1m
//!   bars stream (`Marks::live_source`). A notional order is sized as an
//!   equity one is. A sell past what the account holds, less what its
//!   working sells offer, is refused at place: a spot pair never goes short.
//! - Single-leg option: Limit, Stop and StopLimit rest on bars, in RTH, off
//!   the marks of the contract's OCC symbol (`SPY260717C00500000`). Where the
//!   marks hold no bars for that contract the order never fills; the sim
//!   prices no option itself, so a Market is refused.
//! - Equity: Market fills on the poll gate at the side of a usable quote
//!   standing when it arrives (a buy the ask, a sell the bid), else the
//!   newest print newer than it, both in its session, its `why` saying
//!   which; with neither it rests until one comes
//!   (on a sim without marks at its `ref_price`, at the placing instant on a
//!   clocked sim, as a future does); Moc/Moo
//!   at the auction the submit joins, Loo/Loc there too where the limit
//!   admits `ref_price` (else `expired`). Limit, Stop,
//!   StopLimit and TrailingStop rest on a sim with marks (`with_marks`), in
//!   their session (RTH; 04:00-20:00 ET of a session day off it; or, in
//!   `24h`, the 24/5 day of a session day, 20:00 ET the evening before to its
//!   extended close, 20:00 or 17:00 on a half day) and before their TIF
//!   expires; Ioc/Fok cancel on the first price they do not fill on. A
//!   resting fill lands on the next `order_status` or reconcile pass
//!   (`reconcile_cadence`, woken by each live quote, print and bar). Past its
//!   close an unfilled Day or Gtd order answers `expired`. A notional order
//!   is sized at place, `notional / ref_price` truncated to six places; the
//!   book is signed, so a sell from flat opens a short. A `Script` on the ref
//!   always wins.
//! - Equity groups (clocked sims only): a bracket or OTO mints its exits at
//!   the entry's fill, an OCO rests both exits at place, and the first exit
//!   to fill cancels its sibling; cancelling the parent takes its unfilled
//!   children; a replaced member's successor takes its place in the group.
//!   `orders_since` lists parents only, as a ref-staking venue does.
//! - Refused at place, as a venue refuses them: a contract off its step, a
//!   price off its tick (`Facts::table`), an option past its expiry, and a
//!   stop already at or through its side of a fresh quote, else the newest
//!   bar's close.
//! - `set_auction_shortfall` is a test fabrication; its caller announces it.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use taji_brokerage::amend::{ReplaceAck, ReplaceRequest};
use taji_brokerage::capabilities::{
    AssetCapability, CapabilityMatrix, DirectionScope, NativeBracket, OrderCoverage,
    ProtectionCapability, ProtectionMatrix, ProtectiveScope, RestingProtective, SessionSet,
    StructureScope, Tri,
};
use taji_brokerage::error::BrokerageError;
use taji_brokerage::execution::{
    Asked, Execution, InstrumentPosition, LegRole, LegState, OrderSnapshot, fan_out,
};
use taji_brokerage::facts::Facts;
use taji_brokerage::fill::{self, Model, Resting, Verdict};
use taji_brokerage::intent::{
    self as intent, Exec, Instrument, NetPrice, OrderIntent, OrderKind, Side, Stop, Trail,
    occ_symbol,
};
use taji_brokerage::intent::{ConstraintWord, GoodTill, OrderWord, Tif, TifWord};
use taji_brokerage::order::Leg;
use taji_brokerage::spread::NetQuote;
use taji_brokerage::traits::ExecutionOps;
use taji_brokerage::{EquitySession, InstrumentClass, ProviderId};

use crate::auction::{AuctionAssignment, AuctionSide, assign_auction};
use crate::clock::Clock;

/// One 1m bar: what a resting future, pair or option is judged against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub open_at: jiff::Timestamp,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
}

/// One top of book: what an equity order fills at, its side of it. `source`
/// and `delayed` (the tick's own word) are what the fill's `why` says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub at: jiff::Timestamp,
    pub bid: Decimal,
    pub ask: Decimal,
    pub source: ProviderId,
    pub delayed: bool,
}

/// One trade print: what a resting equity order is judged by without a
/// usable quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Print {
    pub at: jiff::Timestamp,
    pub price: Decimal,
    pub source: ProviderId,
    pub delayed: bool,
}

/// A spread's net now, and each leg's mid in its legs' order; one with no `ts`
/// fills nothing, and a spread placed on it is refused.
pub type SpreadMark = (NetQuote, Vec<Decimal>);

/// The sim's price source: the closed 1m bars held for `symbol`, and its live
/// quote and last print where they stream. It runs inside `order_status`,
/// outside the sim's lock.
pub trait Marks: Send + Sync + std::fmt::Debug {
    fn last(&self, symbol: &str) -> Option<Mark>;

    /// The newest quote for `symbol`; `None` rests an equity Market until a
    /// print.
    fn quote(&self, _symbol: &str) -> Option<Quote> {
        None
    }

    /// `symbol`'s newest trade print.
    fn print(&self, _symbol: &str) -> Option<Print> {
        None
    }

    /// The bars that closed strictly after `after`, oldest first. The default
    /// sees the newest bar alone.
    fn since(&self, symbol: &str, after: jiff::Timestamp) -> Vec<Mark> {
        self.last(symbol)
            .filter(|mark| mark.open_at + jiff::SignedDuration::from_secs(BAR_SECS) > after)
            .into_iter()
            .collect()
    }

    /// Hold `symbol`'s live bars and quotes from now on: asked when a resting
    /// order is accepted, so what arrives before its first read is still seen.
    fn watch(&self, _symbol: &str) {}

    /// Whether `symbol` streams live 1m bars; `Err` names why not, and a
    /// resting option or pair, which fills off bars, is refused.
    fn live_source(&self, _symbol: &str) -> Result<(), String> {
        Ok(())
    }

    /// Whether `symbol` streams the quotes and prints a resting equity order
    /// fills off; `Err` names why not.
    fn quote_source(&self, _symbol: &str) -> Result<(), String> {
        Ok(())
    }

    /// `symbol`'s bar still forming, newer than every bar `since` answers.
    fn forming(&self, _symbol: &str) -> Option<Mark> {
        None
    }

    /// A spread's net now, and each leg's mid in `legs`' order; `None`
    /// rests it.
    fn net<'a>(
        &'a self,
        _legs: &'a [intent::Leg],
    ) -> Pin<Box<dyn Future<Output = Option<SpreadMark>> + Send + 'a>> {
        Box::pin(async { None })
    }
}

/// A bar's span: the bar opening at `open_at` has closed at `open_at + 60s`.
const BAR_SECS: i64 = 60;

/// A quote older than this fills nothing: a polled venue's quotes land about twice
/// a second.
pub const QUOTE_STALE: jiff::SignedDuration = jiff::SignedDuration::from_secs(5);

/// 7 scripted OPTIONS behaviors plus `ForeignOrder` (injected via
/// `orders_since`, never placed). Futures reuse `FillAfterPolls`/`RejectDelayed`
/// and otherwise default to `FillAfterPolls(1)`.
#[derive(Debug, Clone)]
pub enum Script {
    FillAfterPolls(u32),
    PerLegPartials {
        tranches: u32,
    },
    RejectImmediate,
    RejectDelayed(u32),
    CancelVsFillRace,
    UnknownThenResolve {
        fail_polls: u32,
    },
    DuplicateExecution,
    ForeignOrder, // injected into orders_since, never placed
    /// The cancel POST itself ERRORS (network/5xx). The venue
    /// never receives the cancel, so the order stays working — `cancel_order`
    /// returns `Err` WITHOUT setting the `canceled` flag, and the resolve loop
    /// exhausts to `Unresolved` (the ambiguity path). Options only.
    CancelPostFails,
    /// The venue answers the next cancel 429 and acts on nothing: the order
    /// stays working, and a later cancel lands.
    CancelRateLimited,
}

/// Broker-truth metadata for a placed MULTI-LEG OPTION order, so a scripted
/// fill can post its legs, dated by their expiry, into the book.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct OptionMeta {
    underlying: String,
    legs: Vec<intent::Leg>,
    qty: Decimal,
    net: NetPrice,
    /// The account the order was placed for, so a scripted fill can post
    /// itself into `positions_by_account` -- the same map `positions()` serves
    /// to reconcile as broker truth.
    account: String,
    /// On a clocked sim, the instant it was placed: no net before it fills it.
    #[serde(default)]
    placed_at: Option<jiff::Timestamp>,
    #[serde(default = "day")]
    tif: Tif,
    /// The net fill, sticky: its instant and each leg's price.
    #[serde(default)]
    filled: Option<(jiff::Timestamp, Vec<Decimal>)>,
}

fn day() -> Tif {
    Tif::Day
}

/// Broker-truth metadata for a placed FUTURES order, so `order_status` can
/// reproduce the fill (contract/side/qty at the intent's `ref_price`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FutureMeta {
    contract: String,
    side: Side,
    qty: Decimal,
    ref_price: Decimal,
    /// `Some(clock.now() at place)` on a clocked sim: the instant a market
    /// order fills, so a status read needs no poll to project it. `None` on a
    /// clockless sim, which stays poll-gated and unlisted.
    fill_at: Option<jiff::Timestamp>,
    /// The account the order was placed for, so a filled leg can post
    /// itself into `positions_by_account` -- the same map `positions()` serves
    /// to reconcile as broker truth. Sibling of `OptionMeta::account`.
    account: String,
}

/// The equity execution modes SimBroker serves. `Market` fills on the poll
/// gate, `Moc`/`Moo`/`Loc`/`Loo` on the venue clock crossing the auction
/// instant; the resting four fill off [`Marks`] (a Limit also off an explicit
/// `Script`), and `replace_order` reprices a Limit, Stop or StopLimit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum EquityExecKind {
    Moc,
    Moo,
    Market,
    Limit(Decimal),
    Stop(Decimal),
    StopLimit {
        stop: Decimal,
        limit: Decimal,
    },
    /// `by` dollars off the extreme, or `by` percent of it.
    Trailing {
        by: Decimal,
        percent: bool,
    },
    Loo(Decimal),
    Loc(Decimal),
}

/// Broker-truth metadata for a placed EQUITY order. Sibling of
/// `FutureMeta`. For `Moc`/`Moo` the auction instant is computed at PLACE from
/// the injected `Clock`'s `now()` (NEVER `intent.ref_price_asof`) and the
/// calendar (`auction::assign_auction`); `Market` has no auction (`auction_at`
/// is `None`) and fills on the futures-shaped poll path.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct EquityMeta {
    symbol: String,
    side: Side,
    qty: Decimal,
    ref_price: Decimal,
    exec: EquityExecKind,
    /// `Some` for `Moc`/`Moo` (the auction cross instant, computed at place);
    /// `None` for `Market`.
    auction_at: Option<jiff::Timestamp>,
    /// See [`FutureMeta::account`].
    account: String,
    /// `clock.now()` at place; `None` on a clockless sim.
    placed_at: Option<jiff::Timestamp>,
    tif: Tif,
    /// Its session; `Regular` off equity.
    session: EquitySession,
    /// A resting word's fill state on a clocked sim ([`resting`]), what
    /// [`fill::judge`] folds each bar or live price into.
    #[serde(default)]
    resting: Option<Resting>,
    /// The close of the newest bar already judged; `placed_at` before the
    /// first. An equity's stays `None`: it reads no bar.
    looked: Option<jiff::Timestamp>,
    /// What the order trades. An equity or option trades in its session; a
    /// future or crypto pair in any hour, a future's Day order ending at 17:00
    /// ET. Only an equity is repriced by `replace_order`.
    class: InstrumentClass,
    /// A bracket or OTO entry's exits, minted when it fills.
    exits: Option<Exits>,
    /// A minted exit's group: the order it hangs off, and the orders a fill
    /// on it cancels. Unlisted by `orders_since`, as a venue lists a group by
    /// its parent alone.
    parent: Option<String>,
    siblings: Vec<String>,
}

/// The exits a group entry carries until it fills: a take limit (a
/// bracket's) and a stop or stop-limit, both on the other side.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Exits {
    take: Option<Decimal>,
    stop: EquityExecKind,
}

/// A resting order's fill off a bar, kept so every later read re-delivers it
/// verbatim whatever the marks have moved to since, with its `why`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct BarFill {
    price: Decimal,
    at: jiff::Timestamp,
    #[serde(default)]
    why: Option<String>,
}

/// One row of the sim's broker-truth position book.
///
/// `expiry` is `Some` ONLY for a row a scripted OPTION fill posted -- the sim then
/// knows when the contract's life ends and stops listing it, exactly as a real
/// venue stops listing a cash-settled expired leg. A `set_positions` row (the
/// reconcile-test seam) carries `None` and is served verbatim forever: seeded
/// broker truth is undated by construction, and dating it would silently change
/// every existing reconcile battery.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct SimPosition {
    pos: InstrumentPosition,
    expiry: Option<jiff::civil::Date>,
}

/// How long AFTER the expiry session's close the sim keeps listing a
/// cash-settled leg before dropping it.
///
/// A strictly POSITIVE lag, for a reason that is not cosmetic. `reconcile_pass`
/// captures its `now` before it reads anything, then
/// folds the journal (a durable journal read in production), and
/// only then calls `positions()` (`reconcile.rs:1575`) -- where this sim reads
/// its clock a SECOND time. So `pass_now <= venue_read_now` always. Dropping
/// exactly at the close therefore admitted a straddle: a pass whose `now` landed
/// microseconds before the close, whose position read landed after it, would see
/// a flat venue with the settlement window NOT yet open, fail the Phase E
/// suppression predicate (`reconcile.rs:1342-1358`), and synthesize a
/// `TerminalSource::HumanReported` leg offset plus a `HumanFlatten` halt --
/// a fabricated money-reporting fact with the wrong provenance.
///
/// A lag longer than any single in-process read makes that straddle
/// unrepresentable rather than merely improbable. 60s is also the more faithful
/// model: a real venue does not drop an expired contract on the closing bell
/// either. It costs nothing downstream -- a settlement driver's first read at
/// `settlement_ts + 120s` comes after it, so the
/// drop still precedes the first pass that cares by a full minute, and it lands
/// well inside the suppression window `[settlement_ts, deadline_ts)`.
/// Public so a composition test pins the REAL value rather than a duplicated
/// literal that could silently drift away from it.
pub const SETTLED_DROP_LAG_SECS: i64 = 60;

/// The word a refusal names the sim by: the in-process row's handle.
const SIM_VENUE: &str = "taji_sim";

/// The five TIFs the sim fills and every session are honoured (a Gtd through
/// a non-session date is refused at place); `declaration_matches_place` holds
/// each word to what `place_order` does.
fn sim_orders(kinds: &[OrderWord]) -> OrderCoverage {
    OrderCoverage {
        kinds: kinds.to_vec(),
        tifs: vec![
            TifWord::Day,
            TifWord::Gtc,
            TifWord::Gtd,
            TifWord::Ioc,
            TifWord::Fok,
        ],
        sessions: SessionSet::all(),
        fractional: true,
        ..OrderCoverage::default()
    }
}

/// Has this row's contract expired AND been dropped by the venue as of
/// venue time `now`?
///
/// The cutoff is the expiry date's NYSE close plus [`SETTLED_DROP_LAG_SECS`].
/// `settlement::SettlementWindow` derives `settlement_ts` from exactly the same
/// `session_end_utc` call, so the drop lands strictly inside the window in which
/// `reconcile`'s Phase E guard suppresses a venue-flat expiry-attributable leg,
/// and strictly before the first settlement pass that could care.
///
/// Three `false` arms, all deliberately fail-CLOSED (keep listing -> settlement
/// stalls loudly -> `Overdue` halt, rather than silently releasing a position
/// the venue may still hold):
///   - no venue clock (a scripted fill on `new()`): no instant to settle
///     against. Encoded as a branch rather than an assertion because a broker
///     double must not panic a refresh pass.
///   - no calendar session for that date (a weekend/holiday expiry). No listed
///     option expires on a non-session date; if one ever appears the sim refuses
///     to guess when it settled.
///   - the lag arithmetic overflows. Only reachable at the edge of the
///     representable timestamp range, which no trading date approaches.
fn settled_away(row: &SimPosition, now: Option<jiff::Timestamp>) -> bool {
    let (Some(expiry), Some(now)) = (row.expiry, now) else {
        return false;
    };
    let Some(close) = taji_brokerage::calendar::session_end_utc(expiry) else {
        return false;
    };
    close
        .checked_add(jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS))
        .is_ok_and(|dropped_at| now >= dropped_at)
}

/// The sim's book: what a relaunch reads back (`SimBroker::with_book`), less
/// the test knobs and doubles.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct State {
    #[serde(skip)]
    scripts: HashMap<String, Script>, // keyed by intent ref_id
    polls: HashMap<String, u32>,     // order_id -> poll count
    ref_of: HashMap<String, String>, // order_id -> ref_id
    canceled: HashMap<String, bool>, // order_id -> cancel requested
    /// The venue instant a cancel was GRANTED, when a `Clock` was present
    /// at grant time. Distinct from `canceled` (a bool) because the auction race
    /// must be decided by WHEN the cancel landed relative to the cross, not by
    /// when someone happened to poll.
    ///
    /// Without this, `equity_status_for` compared `now < auction_at` on every
    /// poll: a cancel granted at 15:50 for a 16:00 MOC reported "canceled"
    /// (terminal-journaled by a pass), and then the SAME order re-projected
    /// as "filled" on any post-close poll -- `orders_since` re-projects every
    /// stored `equity_meta` row, so a post-close reconcile does exactly that.
    /// That fabricated fill POSTS into the venue book, and
    /// Phase E either escalates a per-leg mismatch to a false GLOBAL halt or
    /// leaves a permanent phantom foreign leg.
    ///
    /// Comparing the GRANT instant to the auction instant makes the outcome a
    /// property of the two events rather than of poll timing, so it is stable
    /// across re-polls by construction.
    canceled_at: HashMap<String, jiff::Timestamp>,
    #[serde(skip)]
    foreign: Vec<OrderSnapshot>, // rows this venue did not place (test injections)
    next_order: u64,
    // Settable broker-truth for reconcile
    // tests -- a test double's positions/orders for an account, keyed by
    // account. Neutral over asset class (`InstrumentPosition` holds an options
    // leg id OR a futures contract). Default empty preserves every caller's
    // behavior.
    positions_by_account: HashMap<String, Vec<SimPosition>>,
    #[serde(skip)]
    own_orders: HashMap<String, Vec<OrderSnapshot>>,
    // order_id -> futures metadata (present iff the placed order was a Future).
    future_meta: HashMap<String, FutureMeta>,
    // order_id -> equity metadata (present iff the placed order was an
    // Equity Moc/Moo/Market). Empty for a futures/options flow, so the equity
    // dispatch + orders_since projection are inert there.
    equity_meta: HashMap<String, EquityMeta>,
    // order_id -> the declared option shape (present iff the placed order
    // was an option `Spread`).
    option_meta: HashMap<String, OptionMeta>,
    // order_ids whose FUTURES/EQUITY fill has already been posted into
    // `positions_by_account`. The futures and equity fills are PURE
    // PROJECTIONS of poll count (and, for an auction, the venue clock), so they
    // are recomputed on every status read. Without an explicit guard the same
    // fill's signed delta would re-apply on every read and the "venue" would
    // report a position growing without bound.
    posted_single_leg_fills: std::collections::HashSet<String>,
    // The execution ids of a SCRIPTED option order already posted into
    // `positions_by_account`, for the same reason.
    posted_option_executions: std::collections::HashSet<String>,
    /// The replace lineage: the id that was retired -> the id that succeeded it.
    /// A retired id answers `replaced` and nothing else, which is the state word
    /// the live adapter emits.
    replaced_by: HashMap<String, String>,
    /// Test knob: symbol -> the shares its auction cross will NOT deliver.
    /// Keyed by SYMBOL because that is the name an operator knows; the intent id
    /// `scripts` keys on is minted at runtime.
    #[serde(skip)]
    auction_shortfalls: HashMap<String, Decimal>,
    /// order_id -> the bar or quote fill an equity order took (sticky).
    bar_fills: HashMap<String, BarFill>,
    /// A group parent's id -> the children the sim minted for it.
    children: HashMap<String, Vec<String>>,
    /// A fan-out's parent id (`fan_out::parent_id`) -> the ref it stakes.
    fanned: HashMap<String, String>,
}

pub struct SimBroker {
    st: Mutex<State>,
    // No-script fill latency (in polls; a listing is one) applied at every spot that
    // has no per-order `Script` override -- currently the futures fill path
    // (`future_status_for`'s clockless arm). `SimBroker::new()` fixes this at
    // `1` (every existing test depends on it). `with_fill_after_polls` overrides it for a soak leg that
    // needs to exercise elevated async-timing latency. A per-order `Script`
    // (set via `script()`) always takes precedence over this default. A CLOCKED
    // sim's unscripted futures order fills on the clock and never consults it.
    default_fill_after_polls: u32,
    // Optional VENUE clock, read-only, consulted ONLY by the equity
    // auction path (place-time auction assignment + status-time fill
    // visibility). `None` == no auction clock (`new()` /
    // `with_fill_after_polls()` set it `None`); `Some` only via `with_clock`.
    // Held as read-only `Clock` (never `Arc<VirtualClock>`), so even the broker
    // double cannot advance time -- an auction fill becomes visible only when
    // the driver that OWNS the write handle moves the clock past the auction
    // instant. No lookahead is possible through this seam.
    clock: Option<Clock>,
    // The ref convention this sim STAKES at place time -- the value it
    // stamps into `OrderSnapshot.ref_id` AND returns from `expected_ref`, so
    // prediction == wire echo by construction. `new()`/`with_fill_after_polls()`/
    // `with_clock()` all use `default_ref_convention` (= `intent_id.to_string()`,
    // which every existing test relies on). Only
    // `with_ref_convention` overrides it, so a restart test can drive a
    // coid-shaped convention (ref != intent_id) through the full lifecycle.
    ref_convention: fn(&OrderIntent) -> String,
    /// The prices a resting equity order fills off, and the stamp a Market
    /// fill carries (`placed_at` rather than the fixed literal). `Some` only
    /// via `with_marks`, so every other constructor keeps its projection.
    marks: Option<Arc<dyn Marks>>,
    /// Where the book is written after every call that changes it; `None`
    /// keeps it in memory.
    book: Option<PathBuf>,
    last_saved: Mutex<Vec<u8>>,
    /// Constraint words declared beside the sim's own ([`Self::declaring`]).
    declared: Vec<ConstraintWord>,
}

/// The default sim ref convention (pre-C1 behavior): the intent's `intent_id`
/// string -- exactly the ref-staking adapters' convention. A `fn` item (not a closure) so
/// it is a plain function pointer stored in `SimBroker`.
fn default_ref_convention(intent: &OrderIntent) -> String {
    intent.intent_id.to_string()
}

impl Default for SimBroker {
    fn default() -> Self {
        Self::new()
    }
}

impl SimBroker {
    pub fn new() -> Self {
        Self::with_fill_after_polls(1)
    }
    /// Construct a SimBroker whose no-script default futures fill latency
    /// is `n` polls instead of the hardcoded `1`. A refresh pass's listing is
    /// one poll, so `n` maps to `n` passes of terminal latency.
    /// Per-order `Script::FillAfterPolls`/other scripts registered via
    /// `script()` still override this default, unchanged.
    pub fn with_fill_after_polls(n: u32) -> Self {
        Self {
            st: Mutex::new(State::default()),
            default_fill_after_polls: n,
            clock: None,
            ref_convention: default_ref_convention,
            marks: None,
            book: None,
            last_saved: Mutex::default(),
            declared: Vec::new(),
        }
    }
    /// Construct a SimBroker whose ref convention (the client-order-id it
    /// stamps at place AND echoes as `OrderSnapshot.ref_id`, and therefore what
    /// `expected_ref` declares) is a caller-supplied pure function of the intent --
    /// so a restart test can drive a coid-shaped convention
    /// (ref != intent_id) through the full place -> ack -> poll -> reconcile
    /// lifecycle. Retains `new()`'s `FillAfterPolls(1)` default and no clock;
    /// `with_clock`/`with_fill_after_polls` keep the default (intent_id) convention.
    pub fn with_ref_convention(ref_convention: fn(&OrderIntent) -> String) -> Self {
        Self {
            st: Mutex::new(State::default()),
            default_fill_after_polls: 1,
            clock: None,
            ref_convention,
            marks: None,
            book: None,
            last_saved: Mutex::default(),
            declared: Vec::new(),
        }
    }
    /// Construct a SimBroker with an injected VENUE `Clock` so it can serve
    /// equity MOC/MOO auction orders. `default_fill_after_polls` stays `1` (the
    /// `new()` default; the auction path never consults poll count anyway). The
    /// clock is read-only -- the sim can observe venue time but never advance it.
    pub fn with_clock(clock: Clock) -> Self {
        Self {
            st: Mutex::new(State::default()),
            default_fill_after_polls: 1,
            clock: Some(clock),
            ref_convention: default_ref_convention,
            marks: None,
            book: None,
            last_saved: Mutex::default(),
            declared: Vec::new(),
        }
    }
    /// This sim declaring `words` on every class beside its own: a test's
    /// venue that holds what the sim sends none of.
    #[must_use]
    pub fn declaring(mut self, words: &[ConstraintWord]) -> Self {
        self.declared = words.to_vec();
        self
    }
    /// The `taji_sim` row: a venue clock plus the prices its resting equity
    /// orders fill off.
    pub fn with_marks(clock: Clock, marks: Arc<dyn Marks>) -> Self {
        Self {
            marks: Some(marks),
            ..Self::with_clock(clock)
        }
    }
    /// The book at `path`: read back when the file is there, and written after
    /// every call that changes it. A file that does not parse is set aside
    /// ([`set_aside`]) and the sim starts empty; where the file cannot be read
    /// or set aside, the sim starts empty and never writes it. What still
    /// rests is watched again, as at placement.
    pub fn with_book(self, path: PathBuf) -> Self {
        let secs = self
            .clock
            .as_ref()
            .map_or_else(|| Clock::Wall.now(), Clock::now)
            .as_second();
        let read =
            std::fs::read(&path).map(|bytes| (serde_json::from_slice::<State>(&bytes), bytes));
        let ((st, bytes), book) = match read {
            Ok((Ok(st), bytes)) => ((st, bytes), Some(path)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Default::default(), Some(path)),
            Ok((Err(e), _)) => match set_aside(&path, secs) {
                Ok(aside) => {
                    tracing::warn!(
                        "sim book {} unreadable ({e}), moved to {}; starting empty",
                        path.display(),
                        aside.display()
                    );
                    (Default::default(), Some(path))
                }
                Err(why) => {
                    tracing::warn!(
                        "sim book {} unreadable ({e}), not moved ({why}); starting empty, not saving",
                        path.display()
                    );
                    (Default::default(), None)
                }
            },
            Err(e) => {
                tracing::warn!(
                    "sim book {} not read ({e}); starting empty, not saving",
                    path.display()
                );
                (Default::default(), None)
            }
        };
        if let Some(marks) = &self.marks {
            let rests = |id: &String| {
                !(st.canceled.contains_key(id)
                    || st.bar_fills.contains_key(id)
                    || st.posted_single_leg_fills.contains(id))
            };
            let symbols: std::collections::BTreeSet<&str> = st
                .equity_meta
                .iter()
                .filter(|(id, _)| rests(id))
                .map(|(_, em)| em.symbol.as_str())
                .chain(
                    st.future_meta
                        .iter()
                        .filter(|(id, _)| rests(id))
                        .map(|(_, fm)| fm.contract.as_str()),
                )
                .collect();
            for symbol in symbols {
                marks.watch(symbol);
            }
        }
        Self {
            st: Mutex::new(st),
            book,
            last_saved: Mutex::new(bytes),
            ..self
        }
    }

    /// `call`, then the book written ([`Self::with_book`]).
    fn saving<'a, T: Send + 'a>(
        &'a self,
        call: Pin<Box<dyn Future<Output = T> + Send + 'a>>,
    ) -> Pin<Box<dyn Future<Output = T> + Send + 'a>> {
        Box::pin(async move {
            let out = call.await;
            self.save();
            out
        })
    }

    /// Write the book when it differs from the last write, through a rename so
    /// a crash mid-write leaves the previous one whole.
    fn save(&self) {
        let Some(path) = &self.book else {
            return;
        };
        let bytes = match serde_json::to_vec(&*self.st.lock().unwrap()) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!("sim book {} not written: {e}", path.display());
                return;
            }
        };
        let mut last = self.last_saved.lock().unwrap();
        if *last == bytes {
            return;
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        match std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, path)) {
            Ok(()) => *last = bytes,
            Err(e) => tracing::warn!("sim book {} not written: {e}", path.display()),
        }
    }
    /// Register a script by the intent's `ref_id` (adapters map intent_id->ref_id).
    pub fn script(&self, ref_id: &str, s: Script) {
        self.st.lock().unwrap().scripts.insert(ref_id.into(), s);
    }
    /// Replay knob: the cross delivers `qty - shares` (floored at zero) for
    /// every Moc/Moo on `symbol` placed on this sim. A FABRICATED miss -- the
    /// caller is the one that prints it, because a sim that announced its own
    /// fictions would be trusted to announce all of them.
    pub fn set_auction_shortfall(&self, symbol: &str, shares: Decimal) {
        self.st
            .lock()
            .unwrap()
            .auction_shortfalls
            .insert(symbol.into(), shares);
    }
    /// Inject an order that this account never placed (position/order-history
    /// noise) — visible via `orders_since`, never via `order_status`.
    pub fn inject_foreign(&self, order: OrderSnapshot) {
        self.st.lock().unwrap().foreign.push(order);
    }
    /// Set this account's broker-truth positions (options legs OR futures
    /// contracts — neutral); replaces any prior value for that account. A
    /// never-configured account's `positions` call still returns `vec![]`.
    ///
    /// Rows seeded here are UNDATED and are therefore never expired away
    /// — a reconcile battery's seeded venue truth means "the venue lists this",
    /// full stop, and stays listed however far the clock runs.
    pub fn set_positions(&self, account: &str, positions: Vec<InstrumentPosition>) {
        let mut st = self.st.lock().unwrap();
        // `posted_single_leg_fills` is deliberately NOT cleared. Seeding leaves
        // the posting guard set, so a test that fills and then seeds gets a venue
        // denying a fill the order still reports. Clearing the guard would let
        // the fill post AGAIN on the next poll -- which double-posts whenever the
        // seed ALREADY reflects the fill (cross -> fill posts QQQ+1 ->
        // `set_positions([QQQ+1])` -> the reconcile tick re-projects the same
        // order, posts a second +1, and turns `Reconciled` into `Irreconcilable`).
        //
        // THE SEAM'S CONTRACT, stated so the next reader does not re-litigate it:
        // `set_positions` means "the venue's truth is now EXACTLY this list",
        // fills included. A caller that wants the fill reflected must seed it (as
        // that t1 did); a caller that seeds it away is deliberately modelling a
        // divergence -- `set_positions(acct, vec![])` after a fill is how the
        // human-flatten drill is constructed, and auto-repairing it would delete
        // the ability to test the very detection reconcile exists for. Making an
        // inconsistent venue *constructible* is the point of a test double, not a
        // defect in it.
        st.positions_by_account.insert(
            account.to_string(),
            positions
                .into_iter()
                .map(|pos| SimPosition { pos, expiry: None })
                .collect(),
        );
    }
    /// Reseed this account's broker-truth position book AND
    /// the order-id counter from journal-derived state, so a restarted
    /// `SimBroker` does not present a real venue with amnesia the journal
    /// does not have.
    ///
    /// Two defects this prevents, both rooted in `State` being process-local
    /// (this struct's own doc: "In-memory test-double state only -- never
    /// serde-persisted"):
    ///
    /// - **Position durability.** A restart while holding boots a FRESH
    ///   sim with an empty `positions_by_account`. Boot reconcile
    ///   (`crate::boot::fold_and_reconcile`) reads the journal's FULL history
    ///   (`since` = Unix epoch) and sees ledger legs the fresh venue denies --
    ///   a `PositionMissing` discrepancy per leg (`src/reconcile.rs`
    ///   Phase E) which, confirmed, halts that account's seat -- even
    ///   though nothing was ever flattened; the venue just forgot.
    /// - **Order-id monotonicity.** `place_order` mints
    ///   `sim-ord-{st.next_order}` off `next_order` (see the `st.next_order +=
    ///   1` above this impl block). Every restart re-issues `sim-ord-1`,
    ///   colliding with a PRIOR run's row on the durable
    ///   `ux_events_broker_exec ON events (stream_id, broker, execution_id)`
    ///   unique index
    ///   -- the journal's `INSERT ... ON CONFLICT DO NOTHING RETURNING id`
    ///   append then
    ///   silently drops the fill. **Stream scoping does NOT relieve this
    ///   defect and this reseed is still required**: the collision here is
    ///   between two RUNS of the SAME account, i.e. within one stream, which is
    ///   precisely the collision the index catches. Two accounts' sim counters
    ///   both at `sim-ord-1` are not a collision at all.
    ///
    /// Positions are seeded UNDATED (`expiry: None`), exactly like
    /// `set_positions` above: a reseed states journal-derived FILLED-NET
    /// truth, not a scripted fill's dated contract, so it must carry the same
    /// "the venue lists this, full stop" contract rather than expiring
    /// on its own.
    ///
    /// That makes this method EQUITY-and-FUTURES only, and the boundary is
    /// enforced by the caller, not here: `settled_away` returns `false` for
    /// every undated row, so an undated OPTION leg would be listed forever and
    /// the post-expiry venue-flat convergence a pre-restart DATED row produces
    /// could never fire -- a restart would silently change post-expiry
    /// behavior. `crate::boot::fold_and_reconcile` refuses the boot rather
    /// than reseed an `Instrument::Option`; reseeding options needs an
    /// expiry source (production option ids encode it) that no caller needs
    /// yet. Do not relax that refusal by dating rows here without one.
    ///
    /// `highest_order_seq` is raised into, never assigned over:
    /// `next_order = next_order.max(highest_order_seq)`. `next_order` is
    /// PRE-incremented before use (`st.next_order += 1` runs before the
    /// `format!("sim-ord-{}", ...)` below), so setting it to exactly the
    /// highest sequence number already observed -- NOT that number plus one --
    /// is what makes the next minted id `highest_order_seq + 1`.
    ///
    /// The caller (`crate::boot::fold_and_reconcile`) MUST call this before the
    /// boot reconcile in that same function runs -- reconcile has to see the
    /// reseeded venue, never an empty one. That ordering is why the fold and
    /// the reconcile are ONE function rather than two a caller could
    /// interleave.
    ///
    /// This is a reseed, not genuine memory, and must never be mistaken for
    /// one -- hence the mandatory `tracing::info!` below naming exactly what
    /// changed.
    pub fn reseed_from_journal(
        &self,
        account: &str,
        positions: Vec<InstrumentPosition>,
        highest_order_seq: u64,
    ) {
        let mut st = self.st.lock().unwrap();
        let position_count = positions.len();
        let next_order_before = st.next_order;
        st.positions_by_account.insert(
            account.to_string(),
            positions
                .into_iter()
                .map(|pos| SimPosition { pos, expiry: None })
                .collect(),
        );
        st.next_order = st.next_order.max(highest_order_seq);
        let next_order_after = st.next_order;
        drop(st);
        tracing::info!(
            account,
            position_count,
            next_order_before,
            next_order_after,
            "SimBroker::reseed_from_journal: reseeded venue-truth positions and order-id \
             counter from the journal -- this sim did NOT genuinely remember across the \
             restart (a real venue would)"
        );
    }

    /// Set this account's OWN broker-truth orders (replaces any prior value).
    /// ADDITIVE to (not a replacement for) `inject_foreign` -- the two model
    /// genuinely different broker-truth: orders WE placed vs. orders we never
    /// touched.
    pub fn set_orders(&self, account: &str, orders: Vec<OrderSnapshot>) {
        self.st
            .lock()
            .unwrap()
            .own_orders
            .insert(account.to_string(), orders);
    }
}

// Build a neutral `OrderSnapshot` from parts.
fn order_snapshot(
    order_id: &str,
    ref_id: &str,
    state: &str,
    cancelable: bool,
    legs: Vec<LegState>,
) -> OrderSnapshot {
    OrderSnapshot {
        order_id: order_id.into(),
        native_id: Some(order_id.into()),
        ref_id: Some(ref_id.into()),
        state: state.into(),
        cancelable,
        legs,
        asked: None,
        why: None,
    }
}

/// What an equity order asked of this sim. `tif` is `None`: `Asked` carries
/// the venue's own TIF word, which the sim has none of.
fn equity_asked(em: &EquityMeta) -> Option<Asked> {
    let (limit, stop) = match em.exec {
        EquityExecKind::Limit(p) => (Some(p), None),
        EquityExecKind::Stop(p) => (None, Some(p)),
        EquityExecKind::StopLimit { stop, limit } => (Some(limit), Some(stop)),
        EquityExecKind::Loo(p) | EquityExecKind::Loc(p) => (Some(p), None),
        _ => (None, None),
    };
    Some(Asked {
        symbol: em.symbol.clone(),
        side: em.side,
        qty: em.qty,
        limit,
        stop,
        tif: None,
        group: Vec::new(),
        algo: None,
        volatility: None,
        effect: None,
        legs: Vec::new(),
        net: None,
        fixed: None,
    })
}

fn leg(instrument_id: &str, side: Side, filled: bool, exec_id: &str) -> LegState {
    LegState {
        instrument_id: instrument_id.into(),
        side,
        executions: if filled {
            vec![Execution {
                corrects: None,
                price: Decimal::new(20, 2),
                quantity: Decimal::ONE,
                timestamp: "2026-07-06T14:31:00Z".into(),
                fee: None,
                fee_in_kind: None,
                execution_id: Some(exec_id.into()),
            }]
        } else {
            vec![]
        },
        role: None,
        order_id: None,
        state: None,
        tranche: None,
        price: None,
        filled: None,
        limit: None,
    }
}

fn leg_ids() -> [&'static str; 4] {
    [
        "XSP260706P09023000",
        "XSP260706P09022000",
        "XSP260706C09016000",
        "XSP260706C09017000",
    ]
}

impl ExecutionOps for SimBroker {
    fn broker_id(&self) -> &'static str {
        "sim"
    }

    /// The sim stakes `(self.ref_convention)(intent)` -- the SAME value
    /// it stamps as `OrderSnapshot.ref_id` at place -- so prediction == echo by
    /// construction. Default convention (`intent_id.to_string()`) is
    /// byte-identical to the pre-C1 guards; `with_ref_convention` lets a test
    /// stake a coid-shaped ref instead.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some((self.ref_convention)(intent))
    }

    /// `orders_since` lists every order the sim placed, ended ones included: no meta is dropped.
    fn lists_every_placed_ref(&self) -> bool {
        true
    }

    /// An honest declaration, not `Unverified`: the sim's own code is the
    /// evidence. `Equity` and `Option` are `Yes` because `replace_order` below
    /// reprices a resting Limit, Stop or StopLimit, alone or as a group's leg, and
    /// a spread's net. The rest are `No`: a replace the sim pretended to serve there
    /// would be a fiction a drill could be written against.
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        match class {
            InstrumentClass::Equity | InstrumentClass::Option => Tri::Yes,
            InstrumentClass::Future
            | InstrumentClass::Crypto
            | InstrumentClass::FutureOption
            | InstrumentClass::Index
            | InstrumentClass::Forex => Tri::No,
        }
    }

    /// A pair over a held position, one deep, cancel-on-fill: the sim holds an
    /// OCO itself (`place_order` below), so a ticket's pairs ride here
    /// as plain entries with the legs supervised, then an OCO once filled. A
    /// standalone stop rests and fills off RTH bars, either direction.
    fn protection(&self) -> ProtectionMatrix {
        ProtectionMatrix {
            equity: ProtectionCapability {
                native_bracket: NativeBracket::PairOnPosition,
                bracket_depth: Some(1),
                oco: true,
                resting_protective: RestingProtective::Scoped(ProtectiveScope {
                    direction: DirectionScope::Any,
                    structure: StructureScope::SingleLegOnly,
                    sessions: SessionSet::regular_only(),
                    entry_window: None,
                }),
                ..ProtectionCapability::default()
            },
            ..ProtectionMatrix::default()
        }
    }

    fn capabilities(&self) -> CapabilityMatrix {
        let mut matrix = CapabilityMatrix {
            // No equity market DATA: the sim reads marks, it serves none.
            equity: AssetCapability {
                trade: true,
                data: false,
                multi_leg: false,
                index_underlyings: false,
                // Dollars become shares at place; the book is signed, so a
                // sell from flat opens a short.
                orders: OrderCoverage {
                    notional: true,
                    short: Tri::Yes,
                    ..sim_orders(&[
                        OrderWord::Market,
                        OrderWord::Limit,
                        OrderWord::Stop,
                        OrderWord::StopLimit,
                        OrderWord::TrailingStop,
                        OrderWord::Moc,
                        OrderWord::Moo,
                        OrderWord::Loo,
                        OrderWord::Loc,
                        OrderWord::Bracket,
                        OrderWord::Oto,
                        OrderWord::Oco,
                        OrderWord::MultiBracket,
                    ])
                },
            },
            // A single leg rests off its own contract's marks, in RTH.
            option: AssetCapability {
                trade: true,
                data: true,
                multi_leg: true,
                index_underlyings: true,
                orders: OrderCoverage {
                    sessions: SessionSet {
                        regular: true,
                        extended: false,
                        h24: false,
                        pre: false,
                        post: false,
                    },
                    fractional: false,
                    constraints: vec![ConstraintWord::CrossExpiry],
                    ..sim_orders(&[OrderWord::Limit, OrderWord::Stop, OrderWord::StopLimit])
                },
            },
            future: AssetCapability {
                trade: true,
                data: true,
                multi_leg: false,
                index_underlyings: false,
                orders: OrderCoverage {
                    fractional: false,
                    ..sim_orders(&[
                        OrderWord::Market,
                        OrderWord::Limit,
                        OrderWord::Stop,
                        OrderWord::StopLimit,
                    ])
                },
            },
            crypto: AssetCapability {
                trade: true,
                data: false,
                multi_leg: false,
                index_underlyings: false,
                orders: OrderCoverage {
                    tifs: vec![TifWord::Gtc, TifWord::Ioc, TifWord::Fok],
                    sessions: SessionSet {
                        regular: true,
                        extended: true,
                        h24: true,
                        pre: false,
                        post: false,
                    },
                    notional: true,
                    ..sim_orders(&[
                        OrderWord::Market,
                        OrderWord::Limit,
                        OrderWord::Stop,
                        OrderWord::StopLimit,
                    ])
                },
            },
            ..CapabilityMatrix::default()
        };
        for class in [
            &mut matrix.equity,
            &mut matrix.option,
            &mut matrix.future,
            &mut matrix.crypto,
            &mut matrix.future_option,
        ] {
            class.orders.constraints.extend_from_slice(&self.declared);
        }
        matrix
    }

    // NOTE: the trait's elided lifetimes
    // (`&self`, `token: &str`, ...) desugar to INDEPENDENT lifetimes per
    // parameter — only the output `'_` binds to `&self`'s lifetime. So copy any
    // borrowed input to OWNED data BEFORE `Box::pin`, so the returned future
    // only captures `self` + owned values.
    fn place_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let ref_id = (self.ref_convention)(intent);
        self.saving(
            if intent.kind.word() == OrderWord::MultiBracket
                && intent.kind.class() == InstrumentClass::Equity
            {
                self.fan_out(intent, ref_id)
            } else {
                self.place(intent, ref_id)
            },
        )
    }

    fn order_status(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        self.saving(Box::pin(async move {
            if let Some(members) = fan_out::members(&order_id) {
                return self.fan_status(&order_id, &members).await;
            }
            let (ref_id, n, script, fut, eq, opt) = {
                let mut st = self.st.lock().unwrap();
                let ref_id = st.ref_of.get(&order_id).cloned().unwrap_or_default();
                let n = {
                    let c = st.polls.entry(order_id.clone()).or_insert(0);
                    *c += 1;
                    *c
                };
                let script = st.scripts.get(&ref_id).cloned();
                let fut = st.future_meta.get(&order_id).cloned();
                let eq = st.equity_meta.get(&order_id).cloned();
                let opt = st.option_meta.get(&order_id).cloned();
                (ref_id, n, script, fut, eq, opt)
            };
            // 3-way dispatch. An order is at most one of future/equity
            // (distinct order_ids); the lock is RELEASED before dispatch, so
            // `equity_status_for` may re-lock to read `st.canceled` + venue time
            match (fut, eq) {
                (Some(fm), _) => self.future_status_for(&order_id, &ref_id, n, script, &fm),
                (None, Some(em)) => self.equity_status_for(&order_id, &ref_id, n, script, &em),
                (None, None) => {
                    self.status_for(&order_id, &ref_id, n, script, opt.as_ref())
                        .await
                }
            }
        }))
    }

    // orders_since lists this account's settable own orders, the
    // ForeignOrder injections, and every order placed here for the account
    // (an equity group's parent only, as a ref-staking venue lists). A listing is this
    // venue's read of each order it lists, as a status poll is, so it advances
    // the order's poll count: the refresh pass is the only reader, and a
    // poll-gated fill lands on the listing that crosses its count. A
    // `RejectDelayed` refusal lists as `rejected`; an endpoint-down poll
    // (`UnknownThenResolve`) leaves the order out of that listing.
    fn orders_since(
        &self,
        _token: &str,
        account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        let account = account.to_string();
        self.saving(Box::pin(async move {
            // Collect projection inputs under the lock, then RELEASE it before
            // projecting -- the status projections re-lock `self.st`.
            type Placed = (String, String, u32, Option<Script>);
            let (mut out, listed): (Vec<OrderSnapshot>, Vec<Placed>) = {
                let mut st = self.st.lock().unwrap();
                let mut out = st.own_orders.get(&account).cloned().unwrap_or_default();
                out.extend(st.foreign.clone());
                let mut ids: Vec<String> = st
                    .equity_meta
                    .iter()
                    .filter(|(_, em)| em.account == account && em.parent.is_none())
                    .map(|(oid, _)| oid.clone())
                    .chain(
                        st.future_meta
                            .iter()
                            .filter(|(_, fm)| fm.account == account)
                            .map(|(oid, _)| oid.clone()),
                    )
                    .chain(
                        st.option_meta
                            .iter()
                            .filter(|(_, om)| om.account == account)
                            .map(|(oid, _)| oid.clone()),
                    )
                    .collect();
                ids.sort();
                let listed = ids
                    .into_iter()
                    .map(|oid| {
                        let ref_id = st.ref_of.get(&oid).cloned().unwrap_or_default();
                        let poll = {
                            let c = st.polls.entry(oid.clone()).or_insert(0);
                            *c += 1;
                            *c
                        };
                        let script = st.scripts.get(&ref_id).cloned();
                        (oid, ref_id, poll, script)
                    })
                    .collect();
                (out, listed)
            };
            for (oid, ref_id, poll, script) in listed {
                let (fut, eq, opt) = {
                    let st = self.st.lock().unwrap();
                    (
                        st.future_meta.get(&oid).cloned(),
                        st.equity_meta.get(&oid).cloned(),
                        st.option_meta.get(&oid).cloned(),
                    )
                };
                let snap = match (fut, eq) {
                    (Some(fm), _) => self.future_status_for(&oid, &ref_id, poll, script, &fm),
                    (None, Some(em)) => self.equity_status_for(&oid, &ref_id, poll, script, &em),
                    (None, None) => {
                        self.status_for(&oid, &ref_id, poll, script, opt.as_ref())
                            .await
                    }
                };
                match snap {
                    Ok(snap) => out.push(snap),
                    Err(BrokerageError::OrderRejected(why)) => {
                        let mut snap = order_snapshot(&oid, &ref_id, "rejected", false, Vec::new());
                        snap.why = Some(why);
                        out.push(snap);
                    }
                    Err(_) => {}
                }
            }
            // A fan-out lists as its parent alone, and not at all while a
            // member is unread.
            let fanned = self.st.lock().unwrap().fanned.clone();
            for (parent, ref_id) in fanned {
                let ids = fan_out::members(&parent).unwrap_or_default();
                let mut members = Vec::with_capacity(ids.len());
                for id in &ids {
                    if let Some(at) = out.iter().position(|o| o.order_id == *id) {
                        members.push(out.remove(at));
                    }
                }
                if !members.is_empty() && members.len() == ids.len() {
                    out.push(fan_out::fan_in(parent, Some(ref_id), members));
                }
            }
            Ok(out)
        }))
    }

    fn positions(
        &self,
        _token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let account = account.to_string();
        self.saving(Box::pin(async move {
            // Venue truth is a function of (stored rows, venue time), not
            // of the rows alone. A real options venue simply stops listing a
            // contract once it has expired and cash-settled; a sim that listed a
            // filled 0DTE leg forever would leave the settlement venue-flat gate
            // unclearable and send every lifecycle to `SettlementOverdue`. Rows are FILTERED, never removed:
            // the read stays idempotent and the book keeps its forensic history.
            let now = self.clock.as_ref().map(Clock::now);
            let st = self.st.lock().unwrap();
            Ok(st
                .positions_by_account
                .get(&account)
                .map(|rows| {
                    rows.iter()
                        .filter(|r| !settled_away(r, now))
                        .map(|r| r.pos.clone())
                        .collect()
                })
                .unwrap_or_default())
        }))
    }

    fn cancel_order(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        self.saving(Box::pin(async move {
            if let Some(members) = fan_out::members(&order_id) {
                for member in members {
                    self.cancel_order("", member).await?;
                }
                return Ok(());
            }
            let mut st = self.st.lock().unwrap();
            // A `CancelPostFails`-scripted order models a cancel
            // POST that ERRORS — return `Err` and do NOT set the `canceled` flag,
            // so the order stays working and the resolve loop exhausts to
            // `Unresolved` (the ambiguity path).
            let ref_id = st.ref_of.get(&order_id).cloned().unwrap_or_default();
            if matches!(st.scripts.get(&ref_id), Some(Script::CancelPostFails)) {
                return Err(BrokerageError::Network("sim: CancelPostFails".into()));
            }
            if matches!(st.scripts.get(&ref_id), Some(Script::CancelRateLimited)) {
                st.scripts.remove(&ref_id);
                return Err(BrokerageError::RateLimited {
                    retry_after_ms: 30_000,
                });
            }
            // Stamp the GRANT instant alongside the flag, so the auction
            // race is decided by when the cancel landed rather than by when a
            // poll happened to run. `None` clock (a clockless sim) records no
            // instant -- an auction order cannot exist without a clock (place
            // refuses it), so a missing stamp can only belong to a poll-gated
            // Market/futures order, where the flag alone is the whole answer.
            if let Some(clock) = self.clock.as_ref() {
                st.canceled_at.insert(order_id.clone(), clock.now());
            }
            // A group's unfilled children go with their parent.
            for child in st.children.get(&order_id).cloned().into_iter().flatten() {
                if !st.posted_single_leg_fills.contains(&child) {
                    st.canceled.insert(child, true);
                }
            }
            st.canceled.insert(order_id, true);
            Ok(())
        }))
    }

    /// Reprice a resting equity Limit, Stop or StopLimit: the addressed order
    /// itself, or with `leg` named, that leg of the group it parents -- a
    /// bracket's or OTO's minted exits, or an OCO's take-profit (the parent)
    /// and stop (its child). A shape the ask cannot move answers `NotInPlace`, so
    /// the caller may cancel + place; a spent order answers `OrderRejected`.
    ///
    /// The replacement is a NEW order id under a NEW ref, and the old id is
    /// retired as `replaced` -- a ref-staking venue's lineage shape, where a replacement
    /// carries its own `client_order_id`, so
    /// reconcile's Phase A never sees two rows under one ref.
    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        // OWNED before `Box::pin` -- see `place_order`'s NOTE on the trait's
        // independent input lifetimes.
        let order_id = order_id.to_string();
        let (leg, limit, stop) = (req.leg, req.limit_price, req.stop_price);
        let member_req = ReplaceRequest {
            tranche: None,
            ..req.clone()
        };
        let tranche = req.tranche;
        self.saving(Box::pin(async move {
            let refused = BrokerageError::NotInPlace;
            if let Some(members) = fan_out::members(&order_id) {
                let member = tranche
                    .filter(|_| leg.is_some())
                    .and_then(|i| members.get(i as usize))
                    .ok_or_else(|| {
                        refused(format!(
                            "sim: {order_id} reprices one tranche's leg, not {leg:?} at {tranche:?}"
                        ))
                    })?;
                return self.replace_order("", member, &member_req).await;
            }
            let mut st = self.st.lock().unwrap();
            if let Some(om) = st.option_meta.get(&order_id) {
                let (Some(net), None, None) = (limit, stop, leg) else {
                    return Err(refused(format!(
                        "sim: spread {order_id} reprices its net alone"
                    )));
                };
                if om.filled.is_some() || *st.canceled.get(&order_id).unwrap_or(&false) {
                    return Err(BrokerageError::OrderRejected(format!(
                        "sim: order {order_id} is no longer working"
                    )));
                }
                if let Some(om) = st.option_meta.get_mut(&order_id) {
                    om.net = NetPrice::of_signed(net);
                }
                return Ok(ReplaceAck {
                    replaced_order_id: order_id.clone(),
                    new_order_id: order_id,
                    new_ref: None,
                    state: "confirmed".into(),
                });
            }
            let Some(addressed) = st.equity_meta.get(&order_id).cloned() else {
                return Err(if st.future_meta.contains_key(&order_id) {
                    refused(format!("sim: {order_id} is not an equity or option order"))
                } else {
                    BrokerageError::OrderRejected(format!("sim: no such order {order_id}"))
                });
            };
            if !matches!(
                addressed.class,
                InstrumentClass::Equity | InstrumentClass::Option
            ) {
                return Err(refused(format!(
                    "sim: {order_id} is not an equity or option order"
                )));
            }
            if st.replaced_by.contains_key(&order_id) {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: order {order_id} was already replaced"
                )));
            }
            let target = match leg {
                None => order_id.clone(),
                Some(leg) => {
                    let kids = st.children.get(&order_id).cloned().unwrap_or_default();
                    let is_stop = |id: &String| {
                        matches!(
                            st.equity_meta[id].exec,
                            EquityExecKind::Stop(_) | EquityExecKind::StopLimit { .. }
                        )
                    };
                    let found = match (leg, addressed.exits.is_some()) {
                        // An OCO's take-profit is the parent a venue lists.
                        (Leg::Take, false) if !kids.is_empty() => Some(order_id.clone()),
                        (Leg::Take, _) => kids
                            .iter()
                            .find(|id| matches!(st.equity_meta[*id].exec, EquityExecKind::Limit(_)))
                            .cloned(),
                        (Leg::Stop, _) => kids.iter().find(|id| is_stop(id)).cloned(),
                    };
                    found.ok_or_else(|| {
                        refused(format!("sim: {order_id} holds no {leg:?} leg to reprice"))
                    })?
                }
            };
            let old = st.equity_meta[&target].clone();
            // The three terminal refusals, the same shape the live adapter
            // produces; the next pass reads the OLD id's terminal.
            if st.replaced_by.contains_key(&target) {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: order {target} was already replaced"
                )));
            }
            if *st.canceled.get(&target).unwrap_or(&false) {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: order {target} is canceled"
                )));
            }
            if st.posted_single_leg_fills.contains(&target) {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: order {target} is filled"
                )));
            }
            let exec = match (old.exec, limit, stop) {
                (EquityExecKind::Limit(_), Some(limit), None) => EquityExecKind::Limit(limit),
                (EquityExecKind::Stop(_), None, Some(stop)) => EquityExecKind::Stop(stop),
                (EquityExecKind::StopLimit { stop: s, limit: l }, limit, stop)
                    if limit.is_some() || stop.is_some() =>
                {
                    EquityExecKind::StopLimit {
                        stop: stop.unwrap_or(s),
                        limit: limit.unwrap_or(l),
                    }
                }
                (exec, ..) => {
                    return Err(refused(format!(
                        "sim: a {exec:?} does not reprice to limit {limit:?} stop {stop:?}"
                    )));
                }
            };
            st.next_order += 1;
            let n = st.next_order;
            let new_id = format!("sim-ord-{n}");
            let old_ref = st.ref_of.get(&target).cloned().unwrap_or_default();
            let new_ref = format!("{old_ref}-r{n}");
            st.ref_of.insert(new_id.clone(), new_ref.clone());
            st.polls.insert(new_id.clone(), 0);
            // The successor takes the retired id's place in its group.
            let swap = |ids: &mut Vec<String>| {
                for id in ids.iter_mut().filter(|id| **id == target) {
                    id.clone_from(&new_id);
                }
            };
            for sibling in &old.siblings {
                if let Some(held) = st.equity_meta.get_mut(sibling) {
                    swap(&mut held.siblings);
                }
            }
            if let Some(kids) = old.parent.as_ref().and_then(|p| st.children.get_mut(p)) {
                swap(kids);
            }
            if let Some(kids) = st.children.remove(&target) {
                for kid in &kids {
                    if let Some(held) = st.equity_meta.get_mut(kid) {
                        held.parent = Some(new_id.clone());
                    }
                }
                st.children.insert(new_id.clone(), kids);
            }
            let placed_at = self.clock.as_ref().map(Clock::now);
            st.equity_meta.insert(
                new_id.clone(),
                EquityMeta {
                    exec,
                    placed_at,
                    resting: resting(
                        &old.symbol,
                        exec,
                        old.side,
                        old.qty,
                        old.ref_price,
                        old.tif,
                        old.class,
                        placed_at,
                    ),
                    looked: None,
                    ..old
                },
            );
            st.replaced_by.insert(target.clone(), new_id.clone());
            Ok(ReplaceAck {
                replaced_order_id: target,
                new_order_id: new_id,
                new_ref: Some(new_ref),
                state: "confirmed".into(),
            })
        }))
    }
}

impl SimBroker {
    /// One order under `ref_id`: [`ExecutionOps::place_order`]'s, a member's
    /// under its own.
    fn place(
        &self,
        intent: &OrderIntent,
        ref_id: String,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let validated = intent.validate();
        let off_grid = off_grid(&intent.kind);
        let unsent = |shape: &str| -> Pin<Box<dyn Future<Output = _> + Send>> {
            let err = BrokerageError::unsent(SIM_VENUE, shape);
            Box::pin(async { Err(err) })
        };
        let words: Vec<&str> = intent
            .kind
            .words()
            .into_iter()
            .filter(|word| *word != ConstraintWord::CrossExpiry)
            .map(ConstraintWord::wire)
            .collect();
        if !words.is_empty() {
            return unsent(&words.join(", "));
        }
        let tif = intent.kind.tif();
        if matches!(
            tif,
            Tif::Dtc
                | Tif::Gtx
                | Tif::Minutes
                | Tif::EndOfWeek
                | Tif::EndOfMonth
                | Tif::NextEndOfMonth
        ) && intent.kind.class() != InstrumentClass::Crypto
        {
            return unsent(&format!("tif {}", tif.word()));
        }
        let equity_exec = |exec: &Exec| exec_kind(exec).ok_or(exec.order_word().wire());
        // Capture kind-specific data as OWNED before `Box::pin` (dispatch on kind).
        enum Placed {
            // The declared option shape, captured OWNED (see `OptionMeta`).
            Opt {
                underlying: String,
                legs: Vec<intent::Leg>,
                qty: Decimal,
                net: NetPrice,
                tif: Tif,
                account: String,
            },
            Fut {
                contract: String,
                side: Side,
                qty: Decimal,
                ref_price: Decimal,
                account: String,
            },
            Eq {
                symbol: String,
                side: Side,
                qty: Decimal,
                ref_price: Decimal,
                exec: EquityExecKind,
                account: String,
                tif: Tif,
                session: EquitySession,
                exits: Option<Exits>,
                /// An OCO's stop: the parent is its take-profit limit.
                oco_stop: Option<EquityExecKind>,
                class: InstrumentClass,
            },
        }
        let placed = match &intent.kind {
            OrderKind::Spread {
                legs,
                qty,
                net,
                session,
                tif,
                ..
            } if intent.kind.class() == InstrumentClass::Option => {
                if !session.is_regular() {
                    return unsent(&format!("option session {}", session.wire()));
                }
                let underlying = match intent.kind.instrument() {
                    Instrument::Option { root, .. } => root.clone(),
                    _ => String::new(),
                };
                Placed::Opt {
                    underlying,
                    legs: legs.clone(),
                    qty: *qty,
                    net: net.clone(),
                    tif: *tif,
                    account: intent.account.clone(),
                }
            }
            OrderKind::Spread { .. } => return unsent("future_spread"),
            OrderKind::Order {
                instrument,
                side,
                qty,
                entry,
                exits,
                tif,
                session,
                notional,
                ..
            } => {
                let class = instrument.class();
                // The groups: the sim mints an equity's children itself -- a
                // bracket's or OTO's exits when its entry fills, an OCO's stop at
                // place beside the take-profit that is its parent. One tranche
                // only, and no other class's.
                if class == InstrumentClass::FutureOption {
                    return unsent("future_option");
                }
                if exits.len() > 1 {
                    return unsent(OrderWord::MultiBracket.wire());
                }
                if !exits.is_empty() && class != InstrumentClass::Equity {
                    return unsent(&format!("{} {}", class.wire(), intent.kind.word().wire()));
                }
                match entry {
                    None => {
                        let exit = &exits[0];
                        let Some(take) = exit.take else {
                            return unsent("oco without a take");
                        };
                        Placed::Eq {
                            symbol: instrument.id(),
                            side: *side,
                            qty: *qty,
                            ref_price: intent.ref_price,
                            exec: EquityExecKind::Limit(take),
                            account: intent.account.clone(),
                            tif: *tif,
                            session: EquitySession::Regular,
                            exits: None,
                            oco_stop: Some(stop_kind(&exit.stop)),
                            class,
                        }
                    }
                    Some(exec) => match class {
                        // A resting future takes the equity path whole: the contract is
                        // its symbol, and the bar rule is the same.
                        InstrumentClass::Future => match exec {
                            Exec::Market => Placed::Fut {
                                contract: instrument.id(),
                                side: *side,
                                qty: *qty,
                                ref_price: intent.ref_price,
                                account: intent.account.clone(),
                            },
                            exec => Placed::Eq {
                                symbol: instrument.id(),
                                side: *side,
                                qty: *qty,
                                ref_price: intent.ref_price,
                                exec: match equity_exec(exec) {
                                    Ok(exec) => exec,
                                    Err(word) => return unsent(word),
                                },
                                account: intent.account.clone(),
                                tif: *tif,
                                session: EquitySession::Regular,
                                exits: None,
                                oco_stop: None,
                                class,
                            },
                        },
                        InstrumentClass::Option => {
                            if let Exec::Market = exec {
                                return unsent("single-leg option market");
                            }
                            let exec = match equity_exec(exec) {
                                Ok(exec) => exec,
                                Err(word) => return unsent(word),
                            };
                            if !session.is_regular() {
                                return unsent(&format!("option session {}", session.wire()));
                            }
                            let Instrument::Option {
                                root: underlying,
                                expiry,
                                strike,
                                right,
                            } = instrument
                            else {
                                unreachable!("an option-class instrument is an option");
                            };
                            let Some(contract) = occ_symbol(underlying, *expiry, *strike, *right)
                            else {
                                let err = BrokerageError::OrderRejected(format!(
                                    "sim: strike {strike} has no OCC spelling"
                                ));
                                return Box::pin(async { Err(err) });
                            };
                            if let Some(now) = self.clock.as_ref().map(Clock::now)
                                && *expiry < now.to_zoned_datetime(new_york()).date()
                            {
                                let err = BrokerageError::OrderRejected(format!(
                                    "sim: {contract} expired on {expiry}"
                                ));
                                return Box::pin(async { Err(err) });
                            }
                            Placed::Eq {
                                symbol: contract,
                                side: *side,
                                qty: *qty,
                                ref_price: intent.ref_price,
                                exec,
                                account: intent.account.clone(),
                                tif: *tif,
                                session: EquitySession::Regular,
                                exits: None,
                                oco_stop: None,
                                class,
                            }
                        }
                        _ => {
                            if class == InstrumentClass::Crypto
                                && let Tif::Day
                                | Tif::Gtd(_)
                                | Tif::Dtc
                                | Tif::Gtx
                                | Tif::Minutes
                                | Tif::EndOfWeek
                                | Tif::EndOfMonth
                                | Tif::NextEndOfMonth = tif
                            {
                                return unsent(&format!("crypto tif {}", tif.word()));
                            }
                            // `effect` changes nothing here: the book is signed, so an
                            // equity sell from flat opens a short and a buy covers it.
                            let qty = match sized(*qty, *notional, intent.ref_price) {
                                Ok(qty) => qty,
                                Err(err) => return Box::pin(async { Err(err) }),
                            };
                            Placed::Eq {
                                symbol: instrument.id(),
                                side: *side,
                                qty,
                                ref_price: intent.ref_price,
                                exec: match equity_exec(exec) {
                                    Ok(exec) => exec,
                                    Err(word) => return unsent(word),
                                },
                                account: intent.account.clone(),
                                tif: *tif,
                                session: if class == InstrumentClass::Equity {
                                    *session
                                } else {
                                    EquitySession::Regular
                                },
                                exits: exits.first().map(|exit| Exits {
                                    take: exit.take,
                                    stop: stop_kind(&exit.stop),
                                }),
                                oco_stop: None,
                                class,
                            }
                        }
                    },
                }
            }
        };
        Box::pin(async move {
            validated.map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
            if let Some(why) = off_grid {
                return Err(BrokerageError::OrderRejected(why));
            }
            if let Placed::Eq {
                symbol,
                side,
                exec: EquityExecKind::Stop(stop) | EquityExecKind::StopLimit { stop, .. },
                ..
            } = &placed
                && let Some(why) = self.through(symbol, *side, *stop)
            {
                return Err(BrokerageError::OrderRejected(why));
            }
            if let Placed::Eq {
                symbol,
                exec,
                class,
                ..
            } = &placed
                && !matches!(
                    exec,
                    EquityExecKind::Market | EquityExecKind::Moo | EquityExecKind::Moc
                )
                && let Some(marks) = &self.marks
            {
                let refused = match class {
                    InstrumentClass::Equity => marks.quote_source(symbol).err().map(|why| {
                        format!("a resting equity order without a quote stream ({why})")
                    }),
                    InstrumentClass::Option | InstrumentClass::Crypto => {
                        marks.live_source(symbol).err().map(|why| {
                            format!(
                                "a resting {} order without a live source ({why})",
                                class.wire()
                            )
                        })
                    }
                    _ => None,
                };
                if let Some(shape) = refused {
                    return Err(BrokerageError::unsent(SIM_VENUE, &shape));
                }
            }
            if let Placed::Opt { legs, .. } = &placed
                && let Some(marks) = &self.marks
                && let Some((quote, _)) = marks.net(legs).await
                && quote.ts.is_none()
            {
                return Err(BrokerageError::unsent(
                    SIM_VENUE,
                    "an option spread whose quotes carry no time (link a brokerage that quotes options)",
                ));
            }
            if let Placed::Fut { contract, .. } = &placed
                && let Some(clock) = &self.clock
                && !taji_brokerage::calendar::trades_at(
                    contract,
                    InstrumentClass::Future,
                    clock.now(),
                )
            {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: {contract} is outside its Globex session; send it when the session opens"
                )));
            }
            let mut st = self.st.lock().unwrap();
            if matches!(st.scripts.get(&ref_id), Some(Script::RejectImmediate)) {
                return Err(BrokerageError::OrderRejected("sim: RejectImmediate".into()));
            }
            if let Placed::Eq {
                class: InstrumentClass::Crypto,
                side: Side::Sell,
                symbol,
                qty,
                account,
                ..
            } = &placed
            {
                let now = self.clock.as_ref().map(Clock::now);
                let held: Decimal = (st.positions_by_account.get(account).into_iter().flatten())
                    .filter(|r| r.pos.instrument_id == *symbol && !settled_away(r, now))
                    .map(|r| r.pos.side_quantity)
                    .sum();
                // A working sell holds its quantity back, as a venue reserves
                // the available balance; one past its end no longer does.
                let offered: Decimal = st
                    .equity_meta
                    .iter()
                    .filter(|(id, m)| {
                        m.account == *account
                            && m.symbol == *symbol
                            && m.side == Side::Sell
                            && !st.posted_single_leg_fills.contains(*id)
                            && !st.canceled.contains_key(*id)
                            && !(m.resting.and_then(|r| r.expires_at))
                                .zip(now)
                                .is_some_and(|(end, now)| now.as_second() >= end)
                    })
                    .map(|(_, m)| m.qty)
                    .sum();
                let held = held - offered;
                if *qty > held {
                    return Err(BrokerageError::OrderRejected(format!(
                        "sim: a sell of {qty} {symbol} is past the {} free to sell: a spot pair \
                         sells only what it holds",
                        held.max(Decimal::ZERO)
                    )));
                }
            }
            // Equity auction pre-checks -- computed BEFORE any state mutation
            // so a clock-miss / incompatible-script / cutoff-refusal stores
            // NOTHING (no order id consumed, no meta). `eq_auction_at` is the
            // `EquityMeta.auction_at` value for the Eq arm: `Some(instant)` for a
            // successfully-assigned Moc/Moo, `None` for Market (poll path);
            // ignored for non-equity kinds.
            if let Placed::Eq {
                tif: Tif::Gtd(GoodTill::Date(date)),
                ..
            } = &placed
                && !taji_brokerage::calendar::is_session_day(*date)
            {
                return Err(BrokerageError::OrderRejected(format!(
                    "sim: {date} is not a session day, so a gtd order through it never trades"
                )));
            }
            if let Placed::Eq {
                exec,
                exits,
                oco_stop,
                ..
            } = &placed
                && (matches!(
                    exec,
                    EquityExecKind::Stop(_)
                        | EquityExecKind::StopLimit { .. }
                        | EquityExecKind::Trailing { .. }
                ) || exits.is_some()
                    || oco_stop.is_some())
                && self.clock.is_none()
            {
                return Err(BrokerageError::Unsupported(
                    "SimBroker: equity stop and group orders require an injected Clock \
                     (SimBroker::with_clock)"
                        .into(),
                ));
            }
            let mut eq_auction_at: Option<jiff::Timestamp> = None;
            if let Placed::Eq { exec, .. } = &placed
                && matches!(
                    exec,
                    EquityExecKind::Moc
                        | EquityExecKind::Moo
                        | EquityExecKind::Loo(_)
                        | EquityExecKind::Loc(_)
                )
            {
                // Auction orders REQUIRE an injected Clock -- loud-fail, never a
                // silent poll-count fallback.
                let clock = self.clock.as_ref().ok_or_else(|| {
                    BrokerageError::Unsupported(
                        "SimBroker: equity auction orders require an injected Clock \
                         (SimBroker::with_clock)"
                            .into(),
                    )
                })?;
                // A registered script OTHER than a venue-reject / endpoint-down
                // model is a silent-lookahead trapdoor on an auction order (a
                // poll-fill script would fill it off poll count) -- loud-fail.
                if let Some(s) = st.scripts.get(&ref_id)
                    && !matches!(
                        s,
                        Script::RejectImmediate
                            | Script::RejectDelayed(_)
                            | Script::UnknownThenResolve { .. }
                    )
                {
                    return Err(BrokerageError::Unsupported(format!(
                        "SimBroker: script {s:?} is incompatible with an equity auction order \
                         (poll-fill scripts would be a silent lookahead trapdoor)"
                    )));
                }
                // Venue-clock truth: key the auction instant off clock.now() at
                // PLACE, never intent.ref_price_asof (memo Correction 1).
                let submit = clock.now();
                let side = if matches!(exec, EquityExecKind::Moc | EquityExecKind::Loc(_)) {
                    AuctionSide::Close
                } else {
                    AuctionSide::Open
                };
                match assign_auction(side, submit) {
                    AuctionAssignment::At(ts) => eq_auction_at = Some(ts),
                    AuctionAssignment::Refused { reason } => {
                        // Fail-closed at place, nothing stored: a late `cls` can
                        // never silently fill (matches the live venue's reject).
                        return Err(BrokerageError::OrderRejected(format!(
                            "sim: auction cutoff missed: {reason}"
                        )));
                    }
                }
            }
            st.next_order += 1;
            let order_id = format!("sim-ord-{}", st.next_order);
            st.ref_of.insert(order_id.clone(), ref_id.clone());
            st.polls.insert(order_id.clone(), 0);
            match placed {
                Placed::Opt {
                    underlying,
                    legs: declared,
                    qty,
                    net,
                    tif,
                    account,
                } => {
                    st.option_meta.insert(
                        order_id.clone(),
                        OptionMeta {
                            underlying,
                            legs: declared,
                            qty,
                            net,
                            account,
                            placed_at: self.clock.as_ref().map(Clock::now),
                            tif,
                            filled: None,
                        },
                    );
                    let legs = leg_ids()
                        .iter()
                        .enumerate()
                        .map(|(i, o)| {
                            leg(
                                o,
                                if i % 2 == 0 { Side::Sell } else { Side::Buy },
                                false,
                                "",
                            )
                        })
                        .collect();
                    Ok(order_snapshot(&order_id, &ref_id, "confirmed", true, legs))
                }
                Placed::Fut {
                    contract,
                    side,
                    qty,
                    ref_price,
                    account,
                } => {
                    st.future_meta.insert(
                        order_id.clone(),
                        FutureMeta {
                            contract: contract.clone(),
                            side,
                            qty,
                            ref_price,
                            fill_at: self.clock.as_ref().map(Clock::now),
                            account,
                        },
                    );
                    let legs = vec![LegState {
                        instrument_id: contract,
                        side,
                        executions: vec![],
                        role: None,
                        order_id: None,
                        state: None,
                        tranche: None,
                        price: None,
                        filled: None,
                        limit: None,
                    }];
                    Ok(order_snapshot(&order_id, &ref_id, "confirmed", true, legs))
                }
                Placed::Eq {
                    symbol,
                    side,
                    qty,
                    ref_price,
                    exec,
                    account,
                    tif,
                    session,
                    exits,
                    oco_stop,
                    class,
                } => {
                    let placed_at = self.clock.as_ref().map(Clock::now);
                    let meta = EquityMeta {
                        symbol: symbol.clone(),
                        side,
                        qty,
                        ref_price,
                        exec,
                        auction_at: eq_auction_at,
                        account,
                        placed_at,
                        tif,
                        session,
                        resting: resting(
                            &symbol, exec, side, qty, ref_price, tif, class, placed_at,
                        ),
                        looked: None,
                        class,
                        exits,
                        parent: None,
                        siblings: Vec::new(),
                    };
                    let asked = equity_asked(&meta);
                    let placed_at = meta.placed_at;
                    st.equity_meta.insert(order_id.clone(), meta);
                    // An OCO's two legs cancel each other; the take-profit is
                    // the parent a venue lists.
                    if let Some(stop) = oco_stop {
                        let kids = mint(&mut st, &order_id, &[stop], side, qty, placed_at);
                        st.equity_meta
                            .get_mut(&order_id)
                            .expect("inserted above")
                            .siblings
                            .clone_from(&kids);
                        for kid in &kids {
                            if let Some(held) = st.equity_meta.get_mut(kid) {
                                held.siblings = vec![order_id.clone()];
                            }
                        }
                    }
                    drop(st);
                    if let Some(marks) = &self.marks {
                        marks.watch(&symbol);
                    }
                    let legs = vec![LegState {
                        instrument_id: symbol,
                        side,
                        executions: vec![],
                        role: None,
                        order_id: None,
                        state: None,
                        tranche: None,
                        price: None,
                        filled: None,
                        limit: None,
                    }];
                    let mut snap = order_snapshot(&order_id, &ref_id, "confirmed", true, legs);
                    snap.asked = asked;
                    Ok(snap)
                }
            }
        })
    }

    /// A MultiBracket as one bracket per tranche, member `i` staking
    /// `{ref}-{i}`, acked as one parent ([`fan_out::fan_in`]). A member refused
    /// after another rested cancels those and answers unconfirmed: the venue
    /// acted, and reconcile reads the parent back.
    fn fan_out(
        &self,
        intent: &OrderIntent,
        ref_id: String,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let validated = intent.validate();
        let members: Vec<(OrderIntent, String)> = intent
            .kind
            .tranches()
            .iter()
            .enumerate()
            .map(|(i, tranche)| {
                let mut member = intent.clone();
                if let OrderKind::Order { qty, exits, .. } = &mut member.kind {
                    *qty = tranche.qty;
                    *exits = vec![tranche.clone()];
                }
                (member, fan_out::member_ref(&ref_id, i))
            })
            .collect();
        Box::pin(async move {
            validated.map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
            let mut placed: Vec<OrderSnapshot> = Vec::with_capacity(members.len());
            for (member, member_ref) in members {
                match self.place(&member, member_ref).await {
                    Ok(snap) => placed.push(snap),
                    Err(err) if placed.is_empty() => return Err(err),
                    Err(err) => {
                        for snap in &placed {
                            let _ = self.cancel_order("", &snap.order_id).await;
                        }
                        self.fanned(&placed, &ref_id);
                        return Err(BrokerageError::AckedUnconfirmed(format!(
                            "sim: member {} refused ({err}); the {} placed were cancelled",
                            placed.len(),
                            placed.len()
                        )));
                    }
                }
            }
            let parent = self.fanned(&placed, &ref_id);
            Ok(fan_out::fan_in(parent, Some(ref_id), placed))
        })
    }

    /// Record a fan-out's parent over `members`, answering its id.
    fn fanned(&self, members: &[OrderSnapshot], ref_id: &str) -> String {
        let ids: Vec<String> = members.iter().map(|m| m.order_id.clone()).collect();
        let parent = fan_out::parent_id(&ids);
        self.st
            .lock()
            .unwrap()
            .fanned
            .insert(parent.clone(), ref_id.to_string());
        parent
    }

    /// A fan-out's members read, folded into its parent.
    async fn fan_status(
        &self,
        parent: &str,
        members: &[&str],
    ) -> Result<OrderSnapshot, BrokerageError> {
        let mut read = Vec::with_capacity(members.len());
        for member in members {
            read.push(self.order_status("", member).await?);
        }
        let ref_id = self.st.lock().unwrap().fanned.get(parent).cloned();
        Ok(fan_out::fan_in(parent.to_string(), ref_id, read))
    }

    // The per-poll OPTIONS status projection. Pure given (order_id, ref_id, poll, script).
    async fn status_for(
        &self,
        order_id: &str,
        ref_id: &str,
        poll: u32,
        script: Option<Script>,
        om: Option<&OptionMeta>,
    ) -> Result<OrderSnapshot, BrokerageError> {
        // execution_id is scoped by order_id (not just leg/instrument_id): two
        // different orders trading the SAME legs (e.g. an open order and its
        // later EOD-flatten close order on the same condor) must never produce
        // colliding execution_ids, or the journal's `(broker, execution_id)`
        // unique dedup silently drops the second order's LegFilled events.
        // Re-delivery of the SAME order across polls must still reproduce the
        // SAME execution_id (DuplicateExecution script + the journal's own
        // dedup rely on this), which holds here because `order_id` is stable
        // across polls for a given order.
        let all_filled = |exec_prefix: &str| {
            leg_ids()
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    leg(
                        o,
                        if i % 2 == 0 { Side::Sell } else { Side::Buy },
                        true,
                        &format!("{order_id}-{exec_prefix}-{o}"),
                    )
                })
                .collect::<Vec<_>>()
        };
        let scripted = script.is_some();
        // Asked only where the match reaches it: a net read is a vendor read.
        let netted = match (&script, om) {
            (None, Some(om)) => self.net_fill(order_id, om).await,
            _ => None,
        };
        let snap = match script {
            Some(Script::FillAfterPolls(n)) if poll >= n => Ok(order_snapshot(
                order_id,
                ref_id,
                "filled",
                false,
                all_filled("exec"),
            )),
            Some(Script::RejectDelayed(n)) if poll >= n => {
                Err(BrokerageError::OrderRejected("sim: RejectDelayed".into()))
            }
            Some(Script::PerLegPartials { tranches }) => {
                // Reveal ceil(4 * poll/tranches) filled legs; all filled at poll==tranches.
                let revealed = ((4 * poll.min(tranches)) / tranches.max(1)) as usize;
                let legs = leg_ids()
                    .iter()
                    .enumerate()
                    .map(|(i, o)| {
                        let f = i < revealed;
                        leg(
                            o,
                            if i % 2 == 0 { Side::Sell } else { Side::Buy },
                            f,
                            // order_id-scoped (see all_filled's comment above).
                            &format!("{order_id}-exec-{o}"),
                        )
                    })
                    .collect();
                let state = if revealed >= 4 {
                    "filled"
                } else {
                    "partially_filled"
                };
                Ok(order_snapshot(order_id, ref_id, state, revealed < 4, legs))
            }
            Some(Script::DuplicateExecution) =>
            // Every poll re-delivers the SAME leg executions (same execution_id).
            {
                Ok(order_snapshot(
                    order_id,
                    ref_id,
                    "filled",
                    false,
                    all_filled("dup"),
                ))
            }
            Some(Script::UnknownThenResolve { fail_polls }) if poll <= fail_polls => Err(
                BrokerageError::Network(format!("sim: status endpoint down (poll {poll})")),
            ),
            Some(Script::UnknownThenResolve { .. }) => Ok(order_snapshot(
                order_id,
                ref_id,
                "filled",
                false,
                all_filled("exec"),
            )),
            Some(Script::CancelVsFillRace)
                if *self
                    .st
                    .lock()
                    .unwrap()
                    .canceled
                    .get(order_id)
                    .unwrap_or(&false) =>
            {
                // The order rests until a cancel is requested, then fills ahead of
                // it: terminal = filled. The fold resolves this race anomaly-free
                // (fills win; state Filled; Canceled claim retained as forensics) —
                // asserted, it must NOT surface as Irreconcilable.
                Ok(order_snapshot(
                    order_id,
                    ref_id,
                    "filled",
                    false,
                    all_filled("exec"),
                ))
            }
            None if let Some(legs) = netted => {
                Ok(order_snapshot(order_id, ref_id, "filled", false, legs))
            }
            // Unscripted, or a script's guard not yet reached: still working.
            _ => {
                let legs = leg_ids()
                    .iter()
                    .enumerate()
                    .map(|(i, o)| {
                        leg(
                            o,
                            if i % 2 == 0 { Side::Sell } else { Side::Buy },
                            false,
                            "",
                        )
                    })
                    .collect();
                Ok(order_snapshot(order_id, ref_id, "confirmed", true, legs))
            }
        };
        // Options honor a pre-fill cancel: a cancel requested on a STILL-RESTING ("confirmed") condor terminalizes
        // "canceled" — mirroring the equity pre-cross cancel
        // (`equity_status_for`, sim.rs). A cancel that RACES a fill LOSES: any
        // arm that already produced "filled" (`FillAfterPolls` reached,
        // `CancelVsFillRace`, `DuplicateExecution`, resolved `UnknownThenResolve`)
        // stands, so `cancel_and_resolve` replies `FilledInstead`. A
        // `partially_filled` order is left to resolve-to-`Unresolved` — the venue never
        // observed a partial-cancel envelope, so the sim refuses to
        // fabricate one. `CancelPostFails` never sets the flag (`cancel_order`),
        // so it stays "confirmed" and resolves to `Unresolved`.
        if let (Ok(s), Some(om)) = (&snap, om)
            && (scripted || s.state == "filled")
        {
            self.post_option_executions(om, &s.legs);
        }
        match snap {
            Ok(s) if s.state == "confirmed" => {
                let canceled = *self
                    .st
                    .lock()
                    .unwrap()
                    .canceled
                    .get(order_id)
                    .unwrap_or(&false);
                if canceled {
                    Ok(order_snapshot(order_id, ref_id, "canceled", false, s.legs))
                } else {
                    Ok(s)
                }
            }
            other => other,
        }
    }

    /// An unscripted spread's legs filled at its net, once a net sampled at or
    /// after its placement minute fills it by `NetMid`; `None` while it rests
    /// or once cancelled.
    async fn net_fill(&self, order_id: &str, om: &OptionMeta) -> Option<Vec<LegState>> {
        let legs = |at: jiff::Timestamp, prices: &[Decimal]| {
            om.legs
                .iter()
                .zip(prices)
                .map(|(l, price)| {
                    let id = l.instrument.id();
                    let mut state = leg(&id, l.side, true, &format!("{order_id}-net-{id}"));
                    state.executions[0].price = *price;
                    state.executions[0].quantity = om.qty * Decimal::from(l.ratio);
                    state.executions[0].timestamp = at.to_string();
                    state
                })
                .collect::<Vec<_>>()
        };
        if let Some((at, prices)) = &om.filled {
            return Some(legs(*at, prices));
        }
        if *self
            .st
            .lock()
            .unwrap()
            .canceled
            .get(order_id)
            .unwrap_or(&false)
        {
            return None;
        }
        let placed_at = om.placed_at?;
        let (quote, mids) = self.marks.as_ref()?.net(&om.legs).await?;
        let quoted_at = quote.ts?;
        let open_at = quoted_at.as_second().div_euclid(BAR_SECS) * BAR_SECS;
        if open_at < placed_at.as_second() || mids.len() != om.legs.len() {
            return None;
        }
        let model = fill::model(
            OrderWord::MultiLeg,
            om.tif.tif_word(),
            InstrumentClass::Option,
        )?;
        let facts = om.legs.first().map(|leg| Facts::table(&leg.instrument));
        let mut resting = fill::spread_resting(
            &om.net,
            om.qty,
            placed_at.as_second(),
            om.tif.tif_word(),
            facts.as_ref().and_then(Facts::net_ticks),
        );
        let Verdict::Fill { .. } =
            fill::judge(model, &mut resting, &fill::net_bar(&quote, open_at))
        else {
            return None;
        };
        let signed = |l: &intent::Leg| {
            Decimal::from(l.ratio)
                * match l.side {
                    Side::Buy => Decimal::ONE,
                    Side::Sell => Decimal::NEGATIVE_ONE,
                }
        };
        let at_mids: Decimal = om.legs.iter().zip(&mids).map(|(l, m)| signed(l) * m).sum();
        let mut prices = mids;
        prices[0] += (om.net.signed() - at_mids) / signed(&om.legs[0]);
        let at = self.clock.as_ref().map_or(quoted_at, Clock::now);
        if let Some(held) = self.st.lock().unwrap().option_meta.get_mut(order_id) {
            held.filled = Some((at, prices.clone()));
        }
        Some(legs(at, &prices))
    }

    /// A scripted option order's executions as broker truth, each posted once,
    /// dated by its own leg's expiry: the refresh pass compares the venue's
    /// positions with the fills it books.
    fn post_option_executions(&self, om: &OptionMeta, legs: &[LegState]) {
        let mut st = self.st.lock().unwrap();
        let mut deltas = Vec::new();
        for leg in legs {
            for ex in &leg.executions {
                let Some(id) = &ex.execution_id else { continue };
                if !st.posted_option_executions.insert(id.clone()) {
                    continue;
                }
                let signed = match leg.side {
                    Side::Buy => ex.quantity,
                    Side::Sell => -ex.quantity,
                };
                deltas.push((leg.instrument_id.clone(), signed));
            }
        }
        // A script's legs carry ids of their own: the first declared leg's expiry.
        let expiry = |id: &str| {
            (om.legs.iter())
                .find(|leg| leg.instrument.id() == id)
                .or(om.legs.first())
                .and_then(expiry_of)
        };
        let now = self.clock.as_ref().map(Clock::now);
        let book = st
            .positions_by_account
            .entry(om.account.clone())
            .or_default();
        for (instrument_id, signed) in deltas {
            // A settled row is history: a later fill on its id opens a fresh one.
            match book
                .iter_mut()
                .find(|r| r.pos.instrument_id == instrument_id && !settled_away(r, now))
            {
                Some(r) => r.pos.side_quantity += signed,
                None => book.push(SimPosition {
                    expiry: expiry(&instrument_id),
                    pos: InstrumentPosition {
                        instrument_id,
                        side_quantity: signed,
                        avg_entry_price: None,
                        current_price: None,
                    },
                }),
            }
        }
        book.retain(|r| r.pos.side_quantity != Decimal::ZERO);
    }

    /// Make a filled FUTURES or EQUITY leg BROKER TRUTH, exactly as the option
    /// arm does -- post a signed delta into `positions_by_account`,
    /// the map `positions()` serves to `reconcile_pass`.
    ///
    /// Without this the sim would grant a single-leg fill and then report holding
    /// nothing, so reconcile would see a ledger leg the "venue" denied, classify
    /// `HumanFlattenOfSeatPosition`, offset the book to flat and halt the seat.
    ///
    /// SIGNED DELTAS, never absolutes -- same convention as the option arm: `Buy` positive
    /// and `Sell` negative regardless of `effect`, so a closing order converges
    /// the book to flat through the same path that opened it, and a leg that nets
    /// out is DROPPED rather than left as a zero row (a venue reports absence,
    /// not a zero).
    ///
    /// IDEMPOTENT per `order_id`, which is load-bearing rather than defensive:
    /// both callers are pure projections re-evaluated on every status read. The
    /// guard is what makes call ORDER irrelevant to the final book.
    ///
    /// `expiry: None`, deliberately. The settle-away drop keys on an option
    /// contract's expiry DATE; equity never expires, and this sim does not model
    /// futures contract expiry (a futures seat rolls by re-subscribing, not by
    /// holding to settlement). `None` means "served verbatim forever", the same fail-CLOSED
    /// choice `set_positions` makes -- keep listing, so a stuck position stalls
    /// loudly rather than being silently released. It also makes the
    /// merge-into-a-corpse hazard unreachable here: `settled_away` is `false` for
    /// every undated row, so there is no dead quantity to add a delta to.
    fn post_single_leg_fill(
        &self,
        account: &str,
        order_id: &str,
        instrument_id: &str,
        side: Side,
        qty: Decimal,
    ) {
        let mut st = self.st.lock().unwrap();
        if !st.posted_single_leg_fills.insert(order_id.to_string()) {
            return;
        }
        let signed = match side {
            Side::Buy => qty,
            Side::Sell => -qty,
        };
        let now = self.clock.as_ref().map(|c| c.now());
        let book = st
            .positions_by_account
            .entry(account.to_string())
            .or_default();
        // Mirror the OPTION arm's guard instead of matching on a bare
        // `instrument_id`.
        //
        // Two distinct hazards on an id collision with a DATED row, both silent:
        // merging into an already-settled corpse makes the fill invisible to
        // `positions()` (which filters settled rows), so the venue reads FLAT
        // while the ledger holds the position -- a `HumanFlatten` halt; merging
        // into a LIVE dated row silently schedules an equity or futures quantity
        // to expire away, which no equity position ever does.
        //
        // A single-asset-class account cannot reach it, but the CODE DOES NOT
        // ENFORCE THAT PRECONDITION. Enforcing it beats arguing it.
        let dated_collision = book
            .iter()
            .any(|r| r.pos.instrument_id == instrument_id && r.expiry.is_some());
        if dated_collision {
            // Loud, not silent, and not a guess: an equity/futures fill has no
            // expiry, so there is no honest way to merge it into a dated row.
            // A panic here is a test-double contract violation (the sim is a
            // causality double), never a live-venue condition.
            panic!(
                "SimBroker::post_single_leg_fill: instrument_id {instrument_id:?} on account \
                 {account:?} collides with a DATED (option) position row. An equity/futures \
                 fill carries no expiry, so merging would either post into a settled corpse \
                 (invisible to positions() -> HumanFlatten halt) or schedule this quantity to \
                 expire away. Give the option leg and the equity/futures instrument distinct \
                 ids."
            );
        }
        match book
            .iter_mut()
            .find(|r| r.pos.instrument_id == instrument_id && !settled_away(r, now))
        {
            Some(r) => r.pos.side_quantity += signed,
            None => book.push(SimPosition {
                pos: InstrumentPosition {
                    instrument_id: instrument_id.to_string(),
                    side_quantity: signed,
                    avg_entry_price: None,
                    current_price: None,
                },
                expiry: None,
            }),
        }
        book.retain(|r| r.pos.side_quantity != Decimal::ZERO);
        if book.iter().any(|r| r.pos.instrument_id == instrument_id) {
            return;
        }
        // Flat: a venue cancels the exits that protected the position, so an
        // OCO or a minted bracket exit cannot fill into a new one.
        let exits: Vec<String> = st
            .equity_meta
            .iter()
            .filter(|(id, m)| {
                m.account == account
                    && m.symbol == instrument_id
                    && (m.parent.is_some() || !m.siblings.is_empty())
                    && !st.posted_single_leg_fills.contains(*id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in exits {
            if let Some(at) = now {
                st.canceled_at.entry(id.clone()).or_insert(at);
            }
            st.canceled.insert(id, true);
        }
    }

    // The FUTURES status projection: a 1-leg order filled at the intent's
    // `ref_price`. On a CLOCKED sim an unscripted order fills once venue time
    // reaches the instant it was placed, so a status read needs no poll -- the
    // venue submits `AckOnly` and never polls, and its fills reach the journal
    // through `orders_since` -> reconcile. On a clockless sim the gate is still
    // `FillAfterPolls(default_fill_after_polls)` (`1` unless constructed
    // via `with_fill_after_polls`). An explicit `FillAfterPolls(n)` /
    // `RejectDelayed(n)` script overrides either.
    fn future_status_for(
        &self,
        order_id: &str,
        ref_id: &str,
        poll: u32,
        script: Option<Script>,
        fm: &FutureMeta,
    ) -> Result<OrderSnapshot, BrokerageError> {
        if let Some(Script::RejectDelayed(n)) = &script
            && poll >= *n
        {
            return Err(BrokerageError::OrderRejected("sim: RejectDelayed".into()));
        }
        // Honor a granted cancel. Ignoring `st.canceled` would let a granted
        // cancel on a futures order fill anyway -- and that fill
        // POSTS into the venue book, fabricating a position the ledger
        // terminalized as canceled. A futures order has no auction instant, so
        // there is no race to adjudicate: the cancel was granted, the order is
        // canceled, and it must never subsequently report filled.
        //
        // Ordered BEFORE the fill gate deliberately -- placing it after would
        // leave the same phantom-posting window open for any order whose poll
        // count had already crossed `fill_after`.
        if *self
            .st
            .lock()
            .unwrap()
            .canceled
            .get(order_id)
            .unwrap_or(&false)
        {
            let legs = vec![LegState {
                instrument_id: fm.contract.clone(),
                side: fm.side,
                executions: vec![],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }];
            return Ok(order_snapshot(order_id, ref_id, "canceled", false, legs));
        }
        let due = match (&script, fm.fill_at) {
            (Some(Script::FillAfterPolls(n)), _) => poll >= *n,
            (_, Some(at)) => {
                self.clock
                    .as_ref()
                    .expect("fill_at is stored only with a clock")
                    .now()
                    >= at
            }
            // Configurable no-script default (SimBroker::new() = 1, unchanged).
            (_, None) => poll >= self.default_fill_after_polls,
        };
        if due {
            // The fill is broker truth, so `positions()` must report it.
            self.post_single_leg_fill(&fm.account, order_id, &fm.contract, fm.side, fm.qty);
            let legs = vec![LegState {
                instrument_id: fm.contract.clone(),
                side: fm.side,
                executions: vec![Execution {
                    corrects: None,
                    price: fm.ref_price,
                    quantity: fm.qty,
                    timestamp: fm
                        .fill_at
                        .map_or_else(|| "2026-07-06T14:31:00Z".to_string(), |t| t.to_string()),
                    // Stable across BOTH arms and across repeat reads: a
                    // composition that tracks journals this id from the wire and
                    // a later reconcile must dedup the same order on it.
                    fee: None,
                    fee_in_kind: None,
                    execution_id: Some(format!("{order_id}-fut-exec")),
                }],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }];
            Ok(order_snapshot(order_id, ref_id, "filled", false, legs))
        } else {
            let legs = vec![LegState {
                instrument_id: fm.contract.clone(),
                side: fm.side,
                executions: vec![],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }];
            Ok(order_snapshot(order_id, ref_id, "confirmed", true, legs))
        }
    }

    // The per-poll EQUITY status projection. Mirrors `future_status_for`'s
    // shape, but for Moc/Moo the FILL decision is keyed off the injected venue
    // CLOCK, not poll count -- poll count can never fill an auction order, the
    // no-lookahead invariant. A REPLACED id answers `replaced` and nothing else,
    // ahead of every other arm; then `RejectDelayed`/`UnknownThenResolve`
    // (venue-reject / endpoint-down models, orthogonal to auction timing); then
    // Market takes the futures-shaped poll gate, Moc/Moo the auction, and Limit
    // rests until a `Script`, a cancel or a replace moves it.
    fn equity_status_for(
        &self,
        order_id: &str,
        ref_id: &str,
        poll: u32,
        script: Option<Script>,
        em: &EquityMeta,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let mut snap = self.equity_projection(order_id, ref_id, poll, script, em)?;
        // A group's children are read with their parent, never listed: the
        // group rests while a child does, and every child is a named leg of
        // the parent, as the venues fold them.
        let children = self.st.lock().unwrap().children.get(order_id).cloned();
        if children.is_some() {
            for leg in &mut snap.legs {
                leg.role = Some(if em.exits.is_some() {
                    LegRole::Entry
                } else {
                    LegRole::Take
                });
            }
        }
        let project = |child: &str| {
            let (ref_id, meta) = {
                let st = self.st.lock().unwrap();
                (
                    st.ref_of.get(child).cloned().unwrap_or_default(),
                    st.equity_meta[child].clone(),
                )
            };
            let projected = self.equity_projection(child, &ref_id, 0, None, &meta);
            (meta, projected)
        };
        let children = children.unwrap_or_default();
        // A child's fill cancels its siblings, so all settle before any is read.
        for child in &children {
            let _ = project(child);
        }
        for child in children {
            if let (meta, Ok(projected)) = project(&child) {
                snap.cancelable |= projected.cancelable;
                let role = match meta.exec {
                    EquityExecKind::Limit(_) => Some(LegRole::Take),
                    EquityExecKind::Stop(_)
                    | EquityExecKind::StopLimit { .. }
                    | EquityExecKind::Trailing { .. } => Some(LegRole::Stop),
                    _ => None,
                };
                snap.legs
                    .extend(projected.legs.into_iter().map(|leg| LegState {
                        role,
                        order_id: Some(child.clone()),
                        state: Some(projected.state.clone()),
                        ..leg
                    }));
            }
        }
        Ok(snap)
    }

    /// A fill's consequences for its group: its siblings cancel, and a bracket
    /// or OTO entry mints its exits, working from the fill's instant.
    fn settle_group(&self, order_id: &str, em: &EquityMeta, at: &str, qty: Decimal) {
        let mut st = self.st.lock().unwrap();
        for sibling in &em.siblings {
            if !st.posted_single_leg_fills.contains(sibling) {
                st.canceled.insert(sibling.clone(), true);
            }
        }
        if let Some(exits) = em.exits
            && !st.children.contains_key(order_id)
        {
            let execs: Vec<EquityExecKind> = exits
                .take
                .map(EquityExecKind::Limit)
                .into_iter()
                .chain([exits.stop])
                .collect();
            mint(
                &mut st,
                order_id,
                &execs,
                opposite(em.side),
                qty,
                at.parse().ok(),
            );
        }
    }

    fn equity_projection(
        &self,
        order_id: &str,
        ref_id: &str,
        poll: u32,
        script: Option<Script>,
        em: &EquityMeta,
    ) -> Result<OrderSnapshot, BrokerageError> {
        // ONE lock for every stored fact the arms below read. The cancel flag and
        // its grant instant are read TOGETHER (see `State::canceled_at`).
        let (replaced, canceled, canceled_at, posted, shortfall, bar_fill) = {
            let st = self.st.lock().unwrap();
            (
                st.replaced_by.contains_key(order_id),
                *st.canceled.get(order_id).unwrap_or(&false),
                st.canceled_at.get(order_id).copied(),
                st.posted_single_leg_fills.contains(order_id),
                st.auction_shortfalls.get(&em.symbol).copied(),
                st.bar_fills.get(order_id).cloned(),
            )
        };
        let working = |cancelable: bool, state: &str| {
            let mut snap = order_snapshot(
                order_id,
                ref_id,
                state,
                cancelable,
                vec![LegState {
                    instrument_id: em.symbol.clone(),
                    side: em.side,
                    executions: vec![],
                    role: None,
                    order_id: None,
                    state: None,
                    tranche: None,
                    price: None,
                    filled: None,
                    limit: None,
                }],
            );
            snap.asked = equity_asked(em);
            snap
        };
        // A retired id answers `replaced` and NOTHING else -- ahead of the reject
        // and endpoint models, because the order it described no longer exists at
        // the venue. `orders_since` re-projects it the same way, which is how
        // reconcile reads the lineage.
        if replaced {
            return Ok(working(false, "replaced"));
        }
        // Venue-reject model (same semantics as futures): reject after n polls.
        if let Some(Script::RejectDelayed(n)) = &script
            && poll >= *n
        {
            return Err(BrokerageError::OrderRejected("sim: RejectDelayed".into()));
        }
        // Endpoint-down model: Network error for the first `fail_polls` polls,
        // then fall through (orthogonal to auction timing).
        if let Some(Script::UnknownThenResolve { fail_polls }) = &script
            && poll <= *fail_polls
        {
            return Err(BrokerageError::Network(format!(
                "sim: status endpoint down (poll {poll})"
            )));
        }
        // Posting lives INSIDE this closure, not at its call sites (the
        // Market poll path, the Moc/Moo auction cross, the scripted Limit fill),
        // so every equity fill arm -- including any added later -- becomes broker
        // truth by construction rather than by remembering.
        let filled =
            |timestamp: String, exec_suffix: &str, price: Decimal, qty: Decimal, state: &str| {
                self.post_single_leg_fill(&em.account, order_id, &em.symbol, em.side, qty);
                self.settle_group(order_id, em, &timestamp, qty);
                let mut snap = order_snapshot(
                    order_id,
                    ref_id,
                    state,
                    false,
                    vec![LegState {
                        instrument_id: em.symbol.clone(),
                        side: em.side,
                        executions: vec![Execution {
                            corrects: None,
                            price,
                            quantity: qty,
                            timestamp,
                            fee: None,
                            fee_in_kind: None,
                            execution_id: Some(format!("{order_id}-{exec_suffix}")),
                        }],
                        role: None,
                        order_id: None,
                        state: None,
                        tranche: None,
                        price: None,
                        filled: None,
                        limit: None,
                    }],
                );
                snap.asked = equity_asked(em);
                snap
            };
        match em.exec {
            // Market equity: poll-count path byte-parallel to futures (no clock
            // required -- so emergency-flatten of an equity position is simulable
            // on a clockless `new()` sim).
            EquityExecKind::Market => {
                let fill_after = match &script {
                    Some(Script::FillAfterPolls(n)) => *n,
                    _ => self.default_fill_after_polls,
                };
                if poll >= fill_after {
                    if let Some(fill) = bar_fill {
                        return Ok(said(
                            filled(fill.at.to_string(), "eq-exec", fill.price, em.qty, "filled"),
                            fill.why,
                        ));
                    }
                    // An equity or a pair on the `taji_sim` row fills only at
                    // a price that traded in its session, never the one it
                    // was placed at: it waits for one.
                    let (price, at, why) = match (&self.marks, em.placed_at) {
                        (Some(_), Some(placed_at))
                            if matches!(
                                em.class,
                                InstrumentClass::Equity | InstrumentClass::Crypto
                            ) =>
                        {
                            if canceled {
                                return Ok(working(false, "canceled"));
                            }
                            let Some((px, at, why)) =
                                self.quoted(em, true).or_else(|| self.printed(em))
                            else {
                                return Ok(working(true, "confirmed"));
                            };
                            // The book standing when it arrives fills it then.
                            (px, Some(at.max(placed_at)), Some(why))
                        }
                        _ => (em.ref_price, em.placed_at, None),
                    };
                    // The fill kept so a re-read never re-quotes it, stamped
                    // when it was placed; a clockless `new()` sim has no placing
                    // instant and keeps the fixed stamp the futures poll path
                    // uses.
                    let at = match at {
                        Some(at) => {
                            self.st.lock().unwrap().bar_fills.insert(
                                order_id.to_string(),
                                BarFill {
                                    price,
                                    at,
                                    why: why.clone(),
                                },
                            );
                            at.to_string()
                        }
                        _ => "2026-07-06T14:31:00Z".into(),
                    };
                    Ok(said(filled(at, "eq-exec", price, em.qty, "filled"), why))
                } else {
                    Ok(working(true, "confirmed"))
                }
            }
            // Moc/Moo auction: poll count is NEVER consulted. Fill visibility is
            // gated purely on the venue clock crossing the auction instant.
            EquityExecKind::Moc
            | EquityExecKind::Moo
            | EquityExecKind::Loo(_)
            | EquityExecKind::Loc(_) => {
                let auction_at = em
                    .auction_at
                    .expect("an auction order always stores its instant at place");
                // A limit on the cross fills only where it admits the cross price.
                let admitted = match (em.exec, em.side) {
                    (EquityExecKind::Loo(limit) | EquityExecKind::Loc(limit), Side::Buy) => {
                        limit >= em.ref_price
                    }
                    (EquityExecKind::Loo(limit) | EquityExecKind::Loc(limit), Side::Sell) => {
                        limit <= em.ref_price
                    }
                    _ => true,
                };
                let now = self
                    .clock
                    .as_ref()
                    .expect("an auction order was only stored with a Clock present")
                    .now();
                // The race is decided by the GRANT instant vs the cross, NOT by
                // `now` vs the cross. A cancel granted pre-cross wins PERMANENTLY,
                // so a later re-poll (post-close reconcile re-projects every
                // stored equity order) cannot flip the same order to "filled" and
                // post a phantom into the venue book -- see `State::canceled_at`.
                //
                // Fall back to `now` only when no instant was recorded, which for
                // an auction order is unreachable (a clock is required to place
                // one, and the grant stamps under the same clock). Keeping the old
                // comparison as the fallback means a future clockless path
                // degrades to the previous behavior rather than to "never
                // canceled".
                let cancel_beat_the_cross =
                    canceled && canceled_at.map_or(now < auction_at, |at| at < auction_at);
                if cancel_beat_the_cross {
                    // Cancel granted before the cross wins; reconcile's
                    // `map_broker_terminal` terminalizes "canceled". Cancel AFTER the cross loses to the
                    // fill (CancelVsFillRace) -- it falls through to the fill arm.
                    Ok(working(false, "canceled"))
                } else if now >= auction_at {
                    // The cross has happened: fill at ref_price, one leg, the
                    // execution timestamp IS the auction instant (RFC3339), and a
                    // poll-stable, order_id-scoped execution_id so re-polls dedup.
                    // A shortfall (`set_auction_shortfall`) makes the cross
                    // deliver less than it was asked for -- the only way the sim
                    // can produce the missed name the chase desk exists to chase.
                    let delivered = shortfall.map_or(em.qty, |s| (em.qty - s).max(Decimal::ZERO));
                    if !admitted || delivered <= Decimal::ZERO {
                        Ok(working(false, "expired"))
                    } else if delivered < em.qty {
                        Ok(filled(
                            auction_at.to_string(),
                            "auc-exec",
                            em.ref_price,
                            delivered,
                            "terminal_partial",
                        ))
                    } else {
                        Ok(filled(
                            auction_at.to_string(),
                            "auc-exec",
                            em.ref_price,
                            em.qty,
                            "filled",
                        ))
                    }
                } else {
                    // Pre-cross: still working, cancelable, zero executions.
                    Ok(working(true, "confirmed"))
                }
            }
            // The resting four. Each earlier arm is sticky by construction: a
            // served fill never un-fills, and a cancel beats a price not yet seen.
            EquityExecKind::Limit(_)
            | EquityExecKind::Stop(_)
            | EquityExecKind::StopLimit { .. }
            | EquityExecKind::Trailing { .. } => {
                let live = em.class == InstrumentClass::Equity;
                let suffix = if live { "live-exec" } else { "bar-exec" };
                if let Some(fill) = bar_fill {
                    return Ok(said(
                        filled(fill.at.to_string(), suffix, fill.price, em.qty, "filled"),
                        fill.why,
                    ));
                }
                if let EquityExecKind::Limit(limit) = em.exec
                    && (posted
                        || (!canceled
                            && matches!(&script, Some(Script::FillAfterPolls(n)) if poll >= *n)))
                {
                    return Ok(filled(
                        "2026-07-06T14:31:00Z".into(),
                        "lim-exec",
                        limit,
                        em.qty,
                        "filled",
                    ));
                }
                if canceled {
                    return Ok(working(false, "canceled"));
                }
                let (Some(marks), Some(placed_at), None, Some(mut rest)) =
                    (&self.marks, em.placed_at, &script, em.resting)
                else {
                    return Ok(working(true, "confirmed"));
                };
                let expiry = rest
                    .expires_at
                    .and_then(|end| jiff::Timestamp::from_second(end).ok());
                let book = |price: Decimal, at: jiff::Timestamp, why: Option<String>| {
                    let price = bar_fill_px(price);
                    self.st.lock().unwrap().bar_fills.insert(
                        order_id.to_string(),
                        BarFill {
                            price,
                            at,
                            why: why.clone(),
                        },
                    );
                    said(filled(at.to_string(), suffix, price, em.qty, "filled"), why)
                };
                // Immediate-or-cancel: the first price it could trade on is
                // its only one.
                let cancel = || {
                    self.st
                        .lock()
                        .unwrap()
                        .canceled
                        .insert(order_id.to_string(), true);
                    working(false, "canceled")
                };
                let mut looked = em.looked;
                if live {
                    // One price per read, judged as a flat bar.
                    if let Some((px, at, why)) = self.quoted(em, false).or_else(|| self.printed(em))
                    {
                        let flat = fill::Bar {
                            open_at: at.as_second(),
                            o: px,
                            h: px,
                            l: px,
                            c: px,
                            phase: fill::Phase::Intra,
                        };
                        match fill::judge(Model::Touch, &mut rest, &flat) {
                            Verdict::Fill { price } => return Ok(book(price, at, Some(why))),
                            // Past its end: expired below, on the clock.
                            Verdict::Expire if expiry.is_some_and(|end| at >= end) => {}
                            Verdict::Expire => return Ok(cancel()),
                            Verdict::Working => {}
                        }
                    }
                } else {
                    let any_hour =
                        matches!(em.class, InstrumentClass::Future | InstrumentClass::Crypto);
                    let bar = jiff::SignedDuration::from_secs(BAR_SECS);
                    // A future's forming bar comes last, judged on a copy that
                    // moves neither `looked` nor the folded state, so each update
                    // of its minute is judged as its first; Ioc/Fok wait for a
                    // close, and every other class for the closed bar.
                    let forming = marks.forming(&em.symbol).filter(|_| {
                        em.class == InstrumentClass::Future
                            && !matches!(em.tif, Tif::Ioc | Tif::Fok)
                    });
                    let judged = marks
                        .since(&em.symbol, em.looked.unwrap_or(placed_at))
                        .into_iter()
                        .map(|mark| (mark, false))
                        .chain(forming.map(|mark| (mark, true)));
                    for (mark, forming) in judged {
                        let closed = mark.open_at + bar;
                        // The bar the order was placed in opened before it existed.
                        if mark.open_at < placed_at {
                            if !forming {
                                looked = Some(closed);
                            }
                            continue;
                        }
                        if forming {
                            if closed <= looked.unwrap_or(placed_at) {
                                continue;
                            }
                        } else {
                            looked = Some(closed);
                        }
                        if !(any_hour || in_session(mark.open_at, em.session)) {
                            continue;
                        }
                        let mut copy = rest;
                        let held = if forming { &mut copy } else { &mut rest };
                        match fill::judge(Model::Touch, held, &bar_of(&mark)) {
                            Verdict::Fill { price } => {
                                let at = if forming {
                                    self.clock.as_ref().map_or(closed, Clock::now)
                                } else {
                                    closed
                                };
                                return Ok(book(price, at, None));
                            }
                            Verdict::Expire if expiry.is_some_and(|end| mark.open_at >= end) => {
                                break;
                            }
                            Verdict::Expire => return Ok(cancel()),
                            Verdict::Working => {}
                        }
                    }
                }
                if let Some(held) = self.st.lock().unwrap().equity_meta.get_mut(order_id) {
                    held.resting = Some(rest);
                    held.looked = looked;
                }
                let now = self.clock.as_ref().map_or(placed_at, Clock::now);
                if expiry.is_some_and(|end| now >= end) {
                    Ok(working(false, "expired"))
                } else {
                    Ok(working(true, "confirmed"))
                }
            }
        }
    }
}

impl SimBroker {
    /// Why a `side` stop at `stop` on `symbol` would trigger at once: its side
    /// of a fresh, uncrossed quote, else the newest bar's close, already at or
    /// past it.
    fn through(&self, symbol: &str, side: Side, stop: Decimal) -> Option<String> {
        let (marks, clock) = (self.marks.as_ref()?, self.clock.as_ref()?);
        let quoted = marks.quote(symbol).filter(|q| {
            clock.now().duration_since(q.at) <= QUOTE_STALE
                && Decimal::ZERO < q.bid
                && q.bid <= q.ask
        });
        let (px, what) = match (quoted, side) {
            (Some(q), Side::Buy) => (q.ask, "ask"),
            (Some(q), Side::Sell) => (q.bid, "bid"),
            (None, _) => (marks.last(symbol)?.close, "last close"),
        };
        let (word, way, past) = match side {
            Side::Buy => ("buy", "under", stop <= px),
            Side::Sell => ("sell", "over", stop >= px),
        };
        past.then(|| format!("sim: a {word} stop at {stop} is {way} the {what} {px}"))
    }

    /// `em`'s side of the live quote (the ask for a buy, the bid for a sell),
    /// its instant and the fill's `why`, where it is usable: the order an
    /// equity in its session or a `market` pair, the quote not crossed, no
    /// older than [`QUOTE_STALE`], and newer than the order unless it is a
    /// `market` one, which takes the book standing when it arrives.
    fn quoted(&self, em: &EquityMeta, market: bool) -> Option<(Decimal, jiff::Timestamp, String)> {
        let pair = em.class == InstrumentClass::Crypto;
        if !(em.class == InstrumentClass::Equity || market && pair) {
            return None;
        }
        let (marks, clock, placed_at) = (self.marks.as_ref()?, self.clock.as_ref()?, em.placed_at?);
        let q = marks.quote(&em.symbol)?;
        let now = clock.now();
        let usable = (market || q.at > placed_at)
            && now.duration_since(q.at) <= QUOTE_STALE
            && Decimal::ZERO < q.bid
            && q.bid <= q.ask
            && (pair || in_session(now, em.session));
        let (px, side) = match em.side {
            Side::Buy => (q.ask, "ask"),
            Side::Sell => (q.bid, "bid"),
        };
        usable.then(|| (px, q.at, filled_off(q.source, side, q.at, q.delayed)))
    }

    /// The newest print of `em`'s symbol and the fill's `why`, where it is
    /// newer than the order and in its session (a pair's is every hour).
    fn printed(&self, em: &EquityMeta) -> Option<(Decimal, jiff::Timestamp, String)> {
        let (marks, placed_at) = (self.marks.as_ref()?, em.placed_at?);
        let p = marks.print(&em.symbol)?;
        let any_hour = em.class == InstrumentClass::Crypto;
        (p.at > placed_at && (any_hour || in_session(p.at, em.session))).then(|| {
            (
                p.price,
                p.at,
                filled_off(p.source, "print", p.at, p.delayed),
            )
        })
    }
}

/// A fill's `why`: the source and instant of the price it took, and
/// `delayed` where the tick itself says so, never for being polled.
fn filled_off(source: ProviderId, what: &str, at: jiff::Timestamp, delayed: bool) -> String {
    let late = if delayed { ", delayed" } else { "" };
    format!("filled at {}'s {what} of {at}{late}", source.wire())
}

/// `snap` with `why` set where there is one.
fn said(mut snap: OrderSnapshot, why: Option<String>) -> OrderSnapshot {
    if why.is_some() {
        snap.why = why;
    }
    snap
}

/// `path` renamed to `<path>.corrupt-<secs>`, never
/// over an earlier one: `rename` would replace it.
fn set_aside(path: &std::path::Path, secs: i64) -> Result<PathBuf, String> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(format!(".corrupt-{secs}"));
    let aside = PathBuf::from(aside);
    if aside.exists() {
        return Err(format!("{} exists", aside.display()));
    }
    std::fs::rename(path, &aside).map_err(|why| why.to_string())?;
    Ok(aside)
}

fn new_york() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

/// Does the bar opening at `open_at` sit in the session an order trades in:
/// RTH; 04:00-20:00 ET of a session day off it; or, in `24h`, the 24/5 day
/// of a session day, 20:00 ET the evening before to its extended close
/// (20:00, 17:00 on a half day; `calendar::h24`).
fn in_session(open_at: jiff::Timestamp, session: EquitySession) -> bool {
    use taji_brokerage::calendar;
    if session == EquitySession::H24 {
        return calendar::h24_date(open_at)
            .and_then(calendar::h24)
            .is_some_and(|(from, to)| (from..to).contains(&open_at));
    }
    let tz = new_york();
    let date = open_at.to_zoned_datetime(tz.clone()).date();
    let at = |hour: i8| {
        tz.to_ambiguous_zoned_datetime(date.at(hour, 0, 0, 0))
            .earlier()
            .ok()
            .map(|z| z.timestamp())
    };
    let (from, to) = if session.is_regular() {
        (
            calendar::session_open_utc(date),
            calendar::session_end_utc(date),
        )
    } else {
        if !calendar::is_session_day(date) {
            return false;
        }
        (at(4), at(20))
    };
    matches!((from, to), (Some(from), Some(to)) if from <= open_at && open_at < to)
}

/// The judge's view of a resting word on a clocked sim; `None` for any other.
/// It rounds on `symbol`'s [`Facts::table`] ladder.
#[allow(clippy::too_many_arguments)]
fn resting(
    symbol: &str,
    exec: EquityExecKind,
    side: Side,
    qty: Decimal,
    ref_price: Decimal,
    tif: Tif,
    class: InstrumentClass,
    placed_at: Option<jiff::Timestamp>,
) -> Option<Resting> {
    let exec = match exec {
        EquityExecKind::Limit(p) => fill::Exec::Limit(p),
        EquityExecKind::Stop(p) => fill::Exec::Stop(p),
        EquityExecKind::StopLimit { stop, limit } => fill::Exec::StopLimit { stop, limit },
        EquityExecKind::Trailing { by, percent } => fill::Exec::Trailing { by, percent },
        EquityExecKind::Market
        | EquityExecKind::Moc
        | EquityExecKind::Moo
        | EquityExecKind::Loo(_)
        | EquityExecKind::Loc(_) => return None,
    };
    let placed_at = placed_at?;
    Some(Resting {
        exec,
        side,
        qty,
        placed_at: placed_at.as_second(),
        tif: tif.tif_word(),
        expires_at: fill::expires_at(class, tif, placed_at).map(jiff::Timestamp::as_second),
        tick: fill::grid_at(
            Instrument::of_symbol(symbol)
                .map(|i| Facts::table(&i))
                .and_then(|facts| facts.ticks)
                .as_ref(),
            ref_price,
        ),
        triggered: false,
        extreme: None,
    })
}

/// A bar fill's price as the sim books it: 8 places, a half away from zero,
/// where the fill engine snapped to no tick (a coin's percent trail); a
/// nonzero price under that stays as it is, never booked as 0.
fn bar_fill_px(price: Decimal) -> Decimal {
    let capped =
        price.round_dp_with_strategy(8, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
    if capped.is_zero() { price } else { capped }.normalize()
}

fn bar_of(mark: &Mark) -> fill::Bar {
    fill::Bar {
        open_at: mark.open_at.as_second(),
        o: mark.open,
        h: mark.high,
        l: mark.low,
        c: mark.close,
        phase: fill::Phase::Intra,
    }
}

/// Why a venue refuses `kind` off its instrument's grid: a contract cut
/// below its step (an equity is fractional here), or a price off the tick.
fn off_grid(kind: &OrderKind) -> Option<String> {
    let OrderKind::Order {
        instrument, qty, ..
    } = kind
    else {
        return None;
    };
    let facts = Facts::table(instrument);
    if let Some(step) = facts
        .qty_step
        .filter(|_| instrument.class() != InstrumentClass::Equity)
        && !(*qty % step).is_zero()
    {
        return Some(format!(
            "sim: qty {} is off the step of {step}",
            qty.normalize()
        ));
    }
    let ticks = facts.ticks?;
    kind.prices().into_iter().find_map(|px| {
        let tick = ticks.at(px).normalize();
        (!(px % tick).is_zero()).then(|| format!("sim: {px} is off the tick of {tick}"))
    })
}

/// Dollars become units at place, at the price the order carries, truncated
/// to six places.
fn sized(
    qty: Decimal,
    notional: Option<Decimal>,
    ref_price: Decimal,
) -> Result<Decimal, BrokerageError> {
    let Some(dollars) = notional else {
        return Ok(qty);
    };
    let units = dollars
        .checked_div(ref_price)
        .unwrap_or_default()
        .round_dp_with_strategy(6, rust_decimal::RoundingStrategy::ToZero);
    if units <= Decimal::ZERO {
        return Err(BrokerageError::OrderRejected(format!(
            "sim: {dollars} dollars buy no share at {ref_price}"
        )));
    }
    Ok(units)
}

/// `None` for a word the sim has no fill rule for, on any class.
fn exec_kind(exec: &Exec) -> Option<EquityExecKind> {
    Some(match exec {
        Exec::Moc => EquityExecKind::Moc,
        Exec::Moo => EquityExecKind::Moo,
        Exec::Market => EquityExecKind::Market,
        Exec::Limit(p) => EquityExecKind::Limit(*p),
        Exec::Stop(p) => EquityExecKind::Stop(*p),
        Exec::StopLimit { stop, limit } => EquityExecKind::StopLimit {
            stop: *stop,
            limit: *limit,
        },
        Exec::TrailingStop(Trail::Amount(by)) => EquityExecKind::Trailing {
            by: *by,
            percent: false,
        },
        Exec::TrailingStop(Trail::Percent(by)) => EquityExecKind::Trailing {
            by: *by,
            percent: true,
        },
        Exec::Loo(p) => EquityExecKind::Loo(*p),
        Exec::Loc(p) => EquityExecKind::Loc(*p),
        Exec::TrailingStop(Trail::Ticks(_))
        | Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return None,
    })
}

fn expiry_of(leg: &intent::Leg) -> Option<jiff::civil::Date> {
    match leg.instrument {
        Instrument::Option { expiry, .. } => Some(expiry),
        _ => None,
    }
}

fn stop_kind(stop: &Stop) -> EquityExecKind {
    match stop.limit {
        Some(limit) => EquityExecKind::StopLimit {
            stop: stop.price,
            limit,
        },
        None => EquityExecKind::Stop(stop.price),
    }
}

/// Place `execs` as the children of `parent_id` on `side`, each cancelling
/// the others on its fill, and answer their ids. A child works from
/// `placed_at` under the parent's TIF, in regular hours.
fn mint(
    st: &mut State,
    parent_id: &str,
    execs: &[EquityExecKind],
    side: Side,
    qty: Decimal,
    placed_at: Option<jiff::Timestamp>,
) -> Vec<String> {
    let parent = st.equity_meta[parent_id].clone();
    let parent_ref = st.ref_of.get(parent_id).cloned().unwrap_or_default();
    let ids: Vec<String> = execs
        .iter()
        .map(|_| {
            st.next_order += 1;
            format!("sim-ord-{}", st.next_order)
        })
        .collect();
    for (id, exec) in ids.iter().zip(execs) {
        st.ref_of.insert(id.clone(), format!("{parent_ref}-{id}"));
        st.polls.insert(id.clone(), 0);
        st.equity_meta.insert(
            id.clone(),
            EquityMeta {
                side,
                qty,
                exec: *exec,
                auction_at: None,
                placed_at,
                session: EquitySession::Regular,
                resting: resting(
                    &parent.symbol,
                    *exec,
                    side,
                    qty,
                    parent.ref_price,
                    parent.tif,
                    parent.class,
                    placed_at,
                ),
                looked: None,
                exits: None,
                parent: Some(parent_id.to_string()),
                siblings: ids.iter().filter(|other| *other != id).cloned().collect(),
                ..parent.clone()
            },
        );
    }
    st.children.insert(parent_id.to_string(), ids.clone());
    ids
}

fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

#[cfg(test)]
pub mod tests_support {
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Tif,
    };

    /// A single-leg equity order. `ref_price` = 100.00 by default (the
    /// auction fill price, supplied since the sim is a flow/causality double, not
    /// a cost model). Regular session.
    pub fn equity_intent(symbol: &str, side: Side, qty: Decimal, exec: Exec) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: Decimal::new(10000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    pub fn condor_intent(ref_marker: &str) -> OrderIntent {
        // Force intent_id string == ref marker for deterministic script keying.
        let intent_id = taji_brokerage::ids::mint("intent");
        let i = OrderIntent {
            hedge_ref: None,
            intent_id,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            // `ref_price = 500` is a deliberate conservative test
            // placeholder (true M = (1 - 0.95) x 100 = $5), not an honest stamp.
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: (0..4)
                    .map(|k| taji_brokerage::intent::Leg {
                        instrument: Instrument::Option {
                            root: "SPX".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(480 + k, 0),
                            right: if k < 2 {
                                OptionRight::Put
                            } else {
                                OptionRight::Call
                            },
                        },
                        side: match k {
                            0 => Side::Buy,
                            1 => Side::Sell,
                            2 => Side::Sell,
                            _ => Side::Buy,
                        },
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    })
                    .collect(),
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let _ = ref_marker;
        i
    }

    /// A single-leg futures market order: 1 MNQZ26 by default.
    pub fn future_intent(side: Side, qty: Decimal) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("beta".into()),
            ref_price: Decimal::new(2100000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side,
                qty,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    /// A tick-less fill (a coin's percent trail) books at 8 places, a half
    /// away from zero.
    #[test]
    fn a_bar_fill_books_at_eight_places() {
        let px = |s: &str| super::bar_fill_px(s.parse().unwrap()).to_string();
        // 0.00001234 less 0.3 %; before: 0.00001230298
        assert_eq!(px("0.00001230298"), "0.0000123");
        // before: 1.000000005
        assert_eq!(px("1.000000005"), "1.00000001");
        assert_eq!(px("100.250"), "100.25");
        // Never a nonzero price booked as 0. before (8 places): 0
        assert_eq!(px("0.000000003"), "0.000000003");
    }

    use rust_decimal::Decimal;
    use std::sync::Arc;
    use taji_brokerage::EquitySession;
    use taji_brokerage::amend::ReplaceRequest;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::OrderSnapshot;
    use taji_brokerage::intent::{
        Exec, Instrument, OcaMode, OrderIntent, OrderKind, PositionIntentEffect, Side, Stop, Tif,
        Trail, Tranche,
    };
    use taji_brokerage::order::Leg;
    use taji_brokerage::traits::ExecutionOps;

    use super::{
        SETTLED_DROP_LAG_SECS, Script, SimBroker, in_session, order_snapshot, tests_support,
    };
    use crate::clock::{Clock, VirtualClock};
    use std::sync::Mutex;

    /// The sim's replace posture: `Yes` for the two classes it serves a
    /// reprice on (an option's limit and a spread's net), an honest `No` for
    /// the three whose venue-resident leg linkage it does not model at all.
    #[tokio::test]
    async fn sim_declares_replace_for_equity_and_option() {
        use taji_brokerage::InstrumentClass;
        use taji_brokerage::amend::ReplaceRequest;
        use taji_brokerage::capabilities::Tri;

        let sim = SimBroker::new();
        assert_eq!(sim.supports_replace(InstrumentClass::Equity), Tri::Yes);
        assert_eq!(sim.supports_replace(InstrumentClass::Option), Tri::Yes);
        for class in [
            InstrumentClass::Future,
            InstrumentClass::Crypto,
            InstrumentClass::FutureOption,
        ] {
            assert_eq!(
                sim.supports_replace(class),
                Tri::No,
                "the sim's own code is the evidence, so this is a No and not an Unverified: \
                 {class:?}"
            );
        }
        let req = ReplaceRequest::new(None, Some(Decimal::new(9, 0)), None)
            .expect("a limit move is a move");
        let err = sim
            .replace_order("tok", "sim-ord-1", &req)
            .await
            .expect_err("the sim holds no such order");
        assert!(matches!(err, BrokerageError::OrderRejected(_)), "{err:?}");
    }

    // ── equity-auction test helpers ─────────────────────────────────────

    fn ts(s: &str) -> jiff::Timestamp {
        s.parse().expect("valid RFC3339")
    }

    /// A clocked sim with no marks has no price of its own: a Market fills at
    /// its `ref_price`, stamped when placed, in any hour.
    #[tokio::test]
    async fn a_market_on_a_clocked_sim_without_marks_fills_at_its_ref_price_when_placed() {
        let vc = Arc::new(VirtualClock::new(ts("2026-07-07T02:00:00Z")));
        let sim = SimBroker::with_clock(Clock::Virtual(vc.clone()));
        let market = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market);
        let placed = sim.place_order("tok", &market).await.unwrap();
        let want = (
            Decimal::from(100),
            "2026-07-07T02:00:00Z".to_string(),
            format!("{}-eq-exec", placed.order_id),
        );
        assert_eq!(
            execution(&sim.order_status("tok", &placed.order_id).await.unwrap()),
            want
        );
        vc.set(ts("2026-07-07T02:01:00Z"));
        assert_eq!(
            execution(&sim.order_status("tok", &placed.order_id).await.unwrap()),
            want
        );
    }

    /// A `with_clock` SimBroker plus the write handle so tests can move venue
    /// time. Start defaults to 2026-07-06 15:48 ET (= 19:48Z), a pre-cutoff
    /// Moc submit instant.
    fn sim_with_clock_at(start: &str) -> (Arc<SimBroker>, Arc<VirtualClock>) {
        let vc = Arc::new(VirtualClock::new(ts(start)));
        let sim = Arc::new(SimBroker::with_clock(Clock::Virtual(vc.clone())));
        (sim, vc)
    }

    /// The `condor_intent` fixture's legs expire 2026-07-06 (NYSE close
    /// 20:00Z), so a filling sim's venue clock must sit INSIDE that session
    /// for a posted leg to be listed at all. 14:30Z is the same pre-close
    /// instant the settlement goldens use. A test that wants the expiry
    /// transition builds its own clock and advances it.
    const PAPER_NOW: &str = "2026-07-06T14:30:00Z";

    /// The snapshot's own leg; a group's children are legs beside it.
    fn only_leg(snap: &super::OrderSnapshot) -> &super::LegState {
        let own: Vec<_> = snap.legs.iter().filter(|l| l.order_id.is_none()).collect();
        assert_eq!(own.len(), 1, "equity order is a single leg");
        own[0]
    }

    #[tokio::test]
    async fn fill_after_n_polls_is_deterministic() {
        let sim = SimBroker::new();
        let intent = crate::sim::tests_support::condor_intent("ref-1");
        sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(2));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(placed.native_id.as_deref(), Some(placed.order_id.as_str()));
        // poll 1: still working; poll 2: filled.
        let s1 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s1.state, "confirmed");
        let s2 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s2.state, "filled");
        assert_eq!(s2.legs.len(), 4);
        for leg in &s2.legs {
            assert_eq!(leg.executions.len(), 1);
        }
    }

    #[tokio::test]
    async fn reject_script_rejects_on_place() {
        let sim = SimBroker::new();
        let intent = crate::sim::tests_support::condor_intent("ref-x");
        sim.script(&intent.intent_id.to_string(), Script::RejectImmediate);
        let err = sim.place_order("tok", &intent).await.unwrap_err();
        assert!(matches!(
            err,
            taji_brokerage::error::BrokerageError::OrderRejected(_)
        ));
    }

    #[tokio::test]
    async fn reject_delayed_rejects_after_n_polls() {
        let sim = SimBroker::new();
        let intent = tests_support::condor_intent("");
        sim.script(&intent.intent_id.to_string(), Script::RejectDelayed(2));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        // poll 1: below threshold, order still working.
        let s1 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            s1.state, "confirmed",
            "poll 1 below threshold stays working"
        );
        // poll 2: at threshold, rejects.
        let err = sim.order_status("tok", &placed.order_id).await.unwrap_err();
        assert!(matches!(
            err,
            taji_brokerage::error::BrokerageError::OrderRejected(_)
        ));
    }

    #[tokio::test]
    async fn per_leg_partials_deliver_in_tranches() {
        let sim = SimBroker::new();
        let intent = tests_support::condor_intent("");
        sim.script(
            &intent.intent_id.to_string(),
            Script::PerLegPartials { tranches: 4 },
        );
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let mut filled_legs = 0;
        for _ in 0..4 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            filled_legs = s.legs.iter().filter(|l| !l.executions.is_empty()).count();
        }
        assert_eq!(filled_legs, 4, "all legs filled after 4 tranches");
    }

    /// A journal holding `intent` acked as `order_id`, and one reconcile pass over `sim`
    /// per call of the returned closure, each 5 s after the last; it answers the
    /// journal's reconciler fills as `(execution_id, quantity)` and its terminals.
    async fn reconcile_harness(
        sim: &Arc<SimBroker>,
        intent: &OrderIntent,
        order_id: &str,
    ) -> impl AsyncFnMut() -> (Vec<(String, Decimal)>, Vec<crate::event::TerminalState>) {
        use crate::event::{EventKind, NewEvent};
        use crate::journal::Journal;
        use crate::journal::mem::MemJournal;
        use crate::reconcile_ops::{ReconcileOps, ReconcileView};
        use taji_brokerage::FillSource;

        let journal = Arc::new(MemJournal::new());
        let account = intent.account.clone();
        let mut now: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        journal
            .append_money(&[
                NewEvent::new(
                    &account,
                    now,
                    EventKind::IntentReceived {
                        intent: intent.clone(),
                    },
                ),
                NewEvent::new(
                    &account,
                    now,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: intent.intent_id,
                        broker: "sim".into(),
                        order_id: order_id.into(),
                    },
                ),
            ])
            .await
            .unwrap();
        let ops: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(sim.clone()));
        let halt = crate::halt::HaltController::new(
            journal.clone(),
            tempfile::tempdir().unwrap().keep(),
            Clock::Wall,
        );
        async move || {
            now += jiff::SignedDuration::from_secs(5);
            crate::reconcile::listed_pass(&account, &journal, &ops, None, "tok", now, &halt)
                .await
                .unwrap();
            let evs = journal.events_since(&account, None).await.unwrap();
            let fills = evs
                .iter()
                .filter_map(|e| match &e.kind {
                    EventKind::LegFilled {
                        execution_id,
                        quantity,
                        fill_source: FillSource::ReconcilerDiscovery,
                        ..
                    } => Some((execution_id.clone(), *quantity)),
                    _ => None,
                })
                .collect();
            let terminals = evs
                .iter()
                .filter_map(|e| match &e.kind {
                    EventKind::OrderTerminated { state, .. } => Some(*state),
                    _ => None,
                })
                .collect();
            (fills, terminals)
        }
    }

    /// A working order's partial reaches the journal on the next reconcile pass, not
    /// when the order ends; the terminal pass adds only the remainder.
    #[tokio::test]
    async fn a_working_partial_is_journaled_by_one_reconcile_pass() {
        let sim = Arc::new(SimBroker::new());
        let intent = tests_support::condor_intent("");
        sim.script(
            &intent.intent_id.to_string(),
            Script::PerLegPartials { tranches: 4 },
        );
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let mut pass = reconcile_harness(&sim, &intent, &placed.order_id).await;

        // Each pass's listing is one poll: the third reveals three legs.
        for _ in 0..2 {
            pass().await;
        }
        let (fills, terminals) = pass().await;
        assert_eq!(fills.len(), 3, "the working partial's three legs");
        assert!(terminals.is_empty(), "the order is still working");

        let (fills, terminals) = pass().await;
        let ids: std::collections::BTreeSet<_> = fills.iter().map(|(id, _)| id).collect();
        assert_eq!(fills.len(), 4, "the remainder only, nothing twice");
        assert_eq!(ids.len(), 4);
        assert_eq!(terminals, vec![crate::event::TerminalState::Filled]);
    }

    /// A cumulative venue (one execution under the order id,
    /// quantity = filled so far) growing while working books each growth once, and
    /// the terminal books only what is left.
    #[tokio::test]
    async fn a_working_cumulative_books_each_increment_once() {
        let sim = Arc::new(SimBroker::new());
        let intent = tests_support::equity_intent(
            "SPY",
            Side::Buy,
            Decimal::new(4, 0),
            Exec::Limit(Decimal::new(10000, 2)),
        );
        let mut pass = reconcile_harness(&sim, &intent, "O").await;
        let report = |state: &str, cum: i64| {
            order_snapshot(
                "O",
                &intent.intent_id.to_string(),
                state,
                state != "filled",
                vec![taji_brokerage::execution::LegState {
                    instrument_id: "SPY".into(),
                    side: Side::Buy,
                    executions: vec![taji_brokerage::execution::Execution {
                        corrects: None,
                        price: Decimal::new(10000, 2),
                        quantity: Decimal::new(cum, 0),
                        timestamp: "2026-07-06T14:31:00Z".into(),
                        fee: None,
                        fee_in_kind: None,
                        execution_id: Some("O".into()),
                    }],
                    role: None,
                    order_id: None,
                    state: None,
                    tranche: None,
                    price: None,
                    filled: None,
                    limit: None,
                }],
            )
        };
        let total = |fills: &[(String, Decimal)]| fills.iter().map(|(_, q)| *q).sum::<Decimal>();

        for (state, cum) in [
            ("partially_filled", 1),
            ("partially_filled", 2),
            ("partially_filled", 2),
            ("filled", 4),
        ] {
            sim.set_orders(&intent.account, vec![report(state, cum)]);
            let (fills, _) = pass().await;
            assert_eq!(total(&fills), Decimal::new(cum, 0), "{fills:?}");
        }
        let (fills, terminals) = pass().await;
        assert_eq!(
            fills,
            vec![
                ("O".to_string(), Decimal::ONE),
                ("O@2".to_string(), Decimal::ONE),
                ("O@4".to_string(), Decimal::new(2, 0)),
            ]
        );
        assert_eq!(terminals, vec![crate::event::TerminalState::Filled]);
    }

    #[tokio::test]
    async fn duplicate_execution_delivers_same_execution_id_twice() {
        let sim = SimBroker::new();
        let intent = tests_support::condor_intent("");
        sim.script(&intent.intent_id.to_string(), Script::DuplicateExecution);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let a = sim.order_status("tok", &placed.order_id).await.unwrap();
        let b = sim.order_status("tok", &placed.order_id).await.unwrap();
        let ea: Vec<_> = a.legs[0]
            .executions
            .iter()
            .filter_map(|e| e.execution_id.clone())
            .collect();
        let eb: Vec<_> = b.legs[0]
            .executions
            .iter()
            .filter_map(|e| e.execution_id.clone())
            .collect();
        assert_eq!(
            ea, eb,
            "same execution_id re-delivered — journal unique index dedupes it"
        );
    }

    #[tokio::test]
    async fn unknown_then_resolve_errors_then_fills() {
        let sim = SimBroker::new();
        let intent = tests_support::condor_intent("");
        sim.script(
            &intent.intent_id.to_string(),
            Script::UnknownThenResolve { fail_polls: 2 },
        );
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert!(sim.order_status("tok", &placed.order_id).await.is_err());
        assert!(sim.order_status("tok", &placed.order_id).await.is_err());
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");
    }

    /// A futures market order fills to a single leg at the intent's
    /// `ref_price` under the default paper FillPolicy (no script needed).
    #[tokio::test]
    async fn future_market_order_fills_single_leg_at_ref_price() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(2, 0));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(placed.state, "confirmed");
        assert_eq!(placed.legs.len(), 1);
        assert!(placed.legs[0].executions.is_empty(), "not filled on place");
        // Default FillAfterPolls(1): poll 1 fills.
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");
        assert_eq!(s.legs.len(), 1);
        assert_eq!(s.legs[0].instrument_id, "MNQZ26");
        assert_eq!(s.legs[0].side, Side::Buy);
        assert_eq!(s.legs[0].executions.len(), 1);
        assert_eq!(s.legs[0].executions[0].price, Decimal::new(2100000, 2));
        assert_eq!(s.legs[0].executions[0].quantity, Decimal::new(2, 0));
    }

    /// Outside its Globex session a futures market order is refused, as a close
    /// of the position is, so none is opened that cannot be closed; the same
    /// order fills once the session trades.
    #[tokio::test]
    async fn a_futures_market_order_outside_its_globex_session_never_fills() {
        // Christmas 10:07 ET, a Saturday, and the daily 17:00-18:00 ET break.
        for shut in [
            "2026-12-25T15:07:00Z",
            "2026-09-19T16:00:00Z",
            "2026-07-06T21:30:00Z",
        ] {
            let (sim, clock) = sim_with_clock_at(shut);
            let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
            let refused = sim.place_order("tok", &intent).await;
            assert!(
                matches!(&refused, Err(BrokerageError::OrderRejected(why)) if why.contains("Globex")),
                "{shut}: {refused:?}"
            );
            assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());

            clock.set(ts(PAPER_NOW));
            let placed = sim.place_order("tok", &intent).await.expect("in session");
            let status = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(status.state, "filled", "{shut}");
        }
    }

    /// A granted FUTURES fill must become BROKER TRUTH -- it has to appear
    /// in `positions()`, the same map `reconcile_pass` reads (`reconcile.rs:1581`)
    /// to decide whether the ledger matches the venue.
    ///
    /// Otherwise the sim fills the order and then reports holding nothing, so
    /// reconcile sees a ledger leg the "venue" denied, classifies
    /// `HumanFlattenOfSeatPosition`, offsets the book to flat and halts the seat.
    #[tokio::test]
    async fn filled_future_becomes_broker_truth() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(2, 0));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert!(
            sim.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "nothing is held before the fill"
        );
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");

        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1, "the filled contract must be listed");
        assert_eq!(held[0].instrument_id, "MNQZ26");
        assert_eq!(
            held[0].side_quantity,
            Decimal::new(2, 0),
            "Buy 2 is +2 at the venue"
        );
    }

    /// The futures/equity fill is a PURE PROJECTION of poll count, so it is
    /// recomputed on every status read. Re-polling must NOT re-apply the signed
    /// delta -- without the `posted_single_leg_fills` guard the "venue" reports a
    /// position that grows once per poll, which reconcile reads as a per-leg
    /// mismatch and escalates on.
    ///
    /// This is the same hazard the option arm's regression test re-polls for.
    #[tokio::test]
    async fn re_polling_a_filled_future_does_not_double_count_the_position() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        for _ in 0..8 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(s.state, "filled");
        }
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(
            held[0].side_quantity,
            Decimal::ONE,
            "8 status reads of ONE fill is still a position of 1"
        );
    }

    /// Signed deltas, so a CLOSING order converges the book to flat through
    /// the same path that opened it -- and the netted-out row is DROPPED, because
    /// a real venue reports absence rather than a zero quantity. Same convention
    /// as the option arm.
    #[tokio::test]
    async fn closing_a_future_position_converges_the_venue_book_to_flat() {
        let sim = SimBroker::new();
        let open = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let opened = sim.place_order("tok", &open).await.unwrap();
        sim.order_status("tok", &opened.order_id).await.unwrap();
        assert_eq!(sim.positions("tok", "5RH00000").await.unwrap().len(), 1);

        let close = tests_support::future_intent(Side::Sell, Decimal::ONE);
        let closed = sim.place_order("tok", &close).await.unwrap();
        sim.order_status("tok", &closed.order_id).await.unwrap();

        assert!(
            sim.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "a netted-out leg is dropped, not left as a 0-quantity row"
        );
    }

    /// The equity arm: an `Moc` that crosses the auction must
    /// become broker truth too.
    #[tokio::test]
    async fn filled_equity_auction_order_becomes_broker_truth() {
        // 19:45Z = 15:45 ET, a pre-cutoff Moc submit instant.
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:45:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(3, 0), Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        // Pre-cross: working, and the venue holds nothing.
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "confirmed");
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());

        // Cross the close, then read status again.
        vc.set(ts("2026-07-06T20:00:01Z"));
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");

        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1, "the filled symbol must be listed");
        assert_eq!(held[0].instrument_id, "SPY");
        assert_eq!(held[0].side_quantity, Decimal::new(3, 0));
    }

    /// `orders_since` -- the fill-discovery path `reconcile_pass` calls at
    /// `reconcile.rs:1577`, BEFORE it reads `positions()` at `:1581` -- projects
    /// equity orders WITHOUT incrementing the poll. It must post the fill (so the
    /// very same pass sees a consistent venue) and must not double-count when
    /// called repeatedly.
    #[tokio::test]
    async fn orders_since_posts_the_equity_fill_without_double_counting() {
        // Submit pre-cutoff, then cross, so the auction assignment is legal.
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:45:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T20:00:01Z"));

        let since = ts("2026-07-06T00:00:00Z");
        for _ in 0..5 {
            sim.orders_since("tok", "5RH00000", since).await.unwrap();
        }
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(
            held[0].side_quantity,
            Decimal::ONE,
            "five discovery reads of ONE fill is still a position of 1"
        );
    }

    /// Preserved-default guard: `SimBroker::new()` MUST still fill an
    /// unscripted futures order at poll 1. Existing tests depend on this exact
    /// timing.
    #[tokio::test]
    async fn new_preserves_fill_after_polls_default_of_one() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(1, 0));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            s.state, "filled",
            "SimBroker::new() default must still fill an unscripted future at poll 1"
        );
    }

    /// `SimBroker::with_fill_after_polls(n)` delays the NO-SCRIPT futures
    /// default to `n` polls (extends the `fill_after_n_polls_is_deterministic`
    /// pattern above to the constructor-configurable default rather than a
    /// per-order `Script`).
    #[tokio::test]
    async fn with_fill_after_polls_delays_unscripted_future_fill() {
        let sim = SimBroker::with_fill_after_polls(3);
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(1, 0));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        // Polls 1 and 2: below the configured default(3), still working.
        for poll in 1..3u32 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(
                s.state, "confirmed",
                "poll {poll} below configured default(3) must stay working"
            );
        }
        // Poll 3: at the configured default, fills.
        let s3 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s3.state, "filled", "poll 3 reaches the configured default");
        assert_eq!(s3.legs[0].executions.len(), 1);
    }

    /// A per-order `Script::FillAfterPolls` override still wins over the
    /// constructor's configured default, unchanged.
    #[tokio::test]
    async fn per_order_script_overrides_configured_default() {
        let sim = SimBroker::with_fill_after_polls(5);
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(1, 0));
        sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(2));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let s1 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s1.state, "confirmed", "poll 1 below script threshold(2)");
        let s2 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            s2.state, "filled",
            "script's FillAfterPolls(2) wins over the configured default(5)"
        );
    }

    #[tokio::test]
    async fn settable_positions_and_orders_round_trip_and_default_to_empty() {
        let sim = SimBroker::new();
        let epoch = jiff::Timestamp::from_second(0).unwrap();

        // Default: empty for any never-configured account.
        assert_eq!(sim.positions("tok", "5RH00000").await.unwrap(), vec![]);
        assert_eq!(
            sim.orders_since("tok", "5RH00000", epoch).await.unwrap(),
            vec![]
        );

        // Neutral positions: a futures contract alongside an options leg.
        let pos = vec![
            taji_brokerage::execution::InstrumentPosition {
                instrument_id: "XSP260706P09029000".into(),
                side_quantity: Decimal::new(3, 0),
                avg_entry_price: None,
                current_price: None,
            },
            taji_brokerage::execution::InstrumentPosition {
                instrument_id: "MNQZ26".into(),
                side_quantity: Decimal::new(-2, 0),
                avg_entry_price: None,
                current_price: None,
            },
        ];
        sim.set_positions("5RH00000", pos.clone());
        assert_eq!(sim.positions("tok", "5RH00000").await.unwrap(), pos);
        // A DIFFERENT, never-configured account is unaffected.
        assert_eq!(sim.positions("tok", "OTHER0000").await.unwrap(), vec![]);

        let orders = vec![order_snapshot(
            "ord-set-1",
            "ref-set-1",
            "filled",
            false,
            vec![],
        )];
        sim.set_orders("5RH00000", orders.clone());
        assert_eq!(
            sim.orders_since("tok", "5RH00000", epoch).await.unwrap(),
            orders
        );
        // The pre-existing inject_foreign mechanism is UNCHANGED and ADDITIVE.
        sim.inject_foreign(order_snapshot(
            "foreign-9",
            "not-ours",
            "filled",
            false,
            vec![],
        ));
        let all = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
        assert_eq!(
            all.len(),
            2,
            "settable own-orders (1) + injected foreign (1) must both appear"
        );
    }

    /// A restart while holding boots a FRESH `SimBroker` with an
    /// empty `positions_by_account` -- this is the defect surface, made
    /// concrete: `sim1` fills a position (becoming broker truth exactly like
    /// `filled_future_becomes_broker_truth` above proves), then a SEPARATE,
    /// never-touched `sim2` (standing in for the restarted process) reports
    /// nothing held, until it is reseeded from `sim1`'s own broker-truth
    /// positions. Without `reseed_from_journal`, boot reconcile would see
    /// `sim2` empty against a nonempty ledger and sight a spurious
    /// `PositionMissing` discrepancy that, confirmed, halts that account's
    /// seat for a position nothing ever flattened.
    #[tokio::test]
    async fn reseed_from_journal_restores_held_position_after_a_fresh_sim() {
        let sim1 = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::new(2, 0));
        let placed = sim1.place_order("tok", &intent).await.unwrap();
        // Default FillAfterPolls(1): one poll fills it.
        let _ = sim1.order_status("tok", &placed.order_id).await.unwrap();
        let held = sim1.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(
            held.len(),
            1,
            "sanity: the fill must be broker truth on sim1 before this test means anything"
        );

        // sim2 stands in for the restarted process: a FRESH SimBroker, never
        // told about sim1's history.
        let sim2 = SimBroker::new();
        assert!(
            sim2.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "sanity: a fresh sim genuinely forgets -- this IS the position-durability defect surface"
        );

        sim2.reseed_from_journal("5RH00000", held.clone(), 0);
        assert_eq!(
            sim2.positions("tok", "5RH00000").await.unwrap(),
            held,
            "reseed must restore exactly the held position a restart would otherwise forget"
        );
    }

    /// `place_order` mints `sim-ord-{st.next_order}` off the
    /// process-local counter (`st.next_order += 1` above this impl block), so
    /// every restart re-issues `sim-ord-1` unless reseeded. Reseeding to
    /// `highest_order_seq = 9` must make the NEXT placed order mint
    /// `sim-ord-10`, not `sim-ord-1` (a restart's fresh sim colliding with a
    /// prior run's row on the journal's durable `(broker, execution_id)`
    /// unique index) and not `sim-ord-9` (the counter is pre-incremented
    /// before use, so raising it to the highest seen value, not that value
    /// plus one, is what yields the correct next id).
    #[tokio::test]
    async fn reseed_from_journal_raises_the_next_minted_order_id_past_the_seen_high_water_mark() {
        let sim = SimBroker::new();
        sim.reseed_from_journal("5RH00000", vec![], 9);
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(
            placed.order_id, "sim-ord-10",
            "reseeding to highest_order_seq=9 must mint sim-ord-10 next, NEVER sim-ord-1"
        );
    }

    /// `next_order` is RAISED, never assigned.
    /// The existing reseed tests cannot tell `max` from a bare assignment, because
    /// they reseed a fresh sim whose counter is already 0 — assignment and `max`
    /// agree there. Here the counter is already PAST the journal's high-water mark
    /// (the sim minted ids this process, and the reseed sees an older stream), so
    /// an assignment would walk it BACKWARDS and re-mint an id this same process
    /// already used — the order-id collision, self-inflicted without any restart.
    #[tokio::test]
    async fn reseed_from_journal_never_lowers_the_order_counter() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        // Mint three ids so next_order is 3.
        for expect in ["sim-ord-1", "sim-ord-2", "sim-ord-3"] {
            let placed = sim.place_order("tok", &intent).await.unwrap();
            assert_eq!(placed.order_id, expect, "sanity: sequential minting");
        }

        // A reseed carrying a LOWER high-water mark than the live counter.
        sim.reseed_from_journal("5RH00000", vec![], 1);

        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(
            placed.order_id, "sim-ord-4",
            "a reseed to highest_order_seq=1 must NOT drag the counter back — the next id must \
             stay sim-ord-4, never re-mint sim-ord-2"
        );
    }

    #[tokio::test]
    async fn an_injected_alien_row_shows_in_listing_not_status() {
        let sim = SimBroker::new();
        sim.inject_foreign(order_snapshot(
            "foreign-1",
            "not-ours",
            "filled",
            false,
            vec![],
        ));
        let orders = sim
            .orders_since("tok", "5RH00000", "2026-07-06T00:00:00Z".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].order_id, "foreign-1");
    }

    /// What the sim declares is what it places, word for word, and every word it
    /// does not declare answers `taji_sim does not send <word>`.
    #[tokio::test]
    async fn declaration_matches_place() {
        use taji_brokerage::capabilities::Tri;
        use taji_brokerage::intent::{
            ConstraintWord, Instrument, OcaMode, OrderIntent, OrderWord, Stop, Tif, TifWord, Trail,
            Tranche,
        };
        // 08:00 ET on a session day: both auctions still take orders.
        let (sim, _vc) = sim_with_clock_at("2026-07-06T12:00:00Z");
        let caps = sim.capabilities();
        let px = Decimal::new(10000, 2);
        let exec_of = |word: OrderWord| match word {
            OrderWord::Market => Some(Exec::Market),
            OrderWord::Limit => Some(Exec::Limit(px)),
            OrderWord::Stop => Some(Exec::Stop(px)),
            OrderWord::StopLimit => Some(Exec::StopLimit {
                stop: px,
                limit: px,
            }),
            OrderWord::TrailingStop => Some(Exec::TrailingStop(Trail::Percent(Decimal::ONE))),
            OrderWord::Moc => Some(Exec::Moc),
            OrderWord::Moo => Some(Exec::Moo),
            OrderWord::Loo => Some(Exec::Loo(px)),
            OrderWord::Loc => Some(Exec::Loc(px)),
            OrderWord::TrailingStopLimit => Some(Exec::TrailingStopLimit {
                trail: Trail::Percent(Decimal::ONE),
                limit_offset: px,
            }),
            OrderWord::Mit => Some(Exec::Mit(px)),
            OrderWord::Lit => Some(Exec::Lit {
                trigger: px,
                limit: px,
            }),
            OrderWord::Mtl => Some(Exec::Mtl),
            OrderWord::Auction => Some(Exec::Auction(px)),
            OrderWord::Bracket
            | OrderWord::Oto
            | OrderWord::Oco
            | OrderWord::MultiLeg
            | OrderWord::MultiBracket
            | OrderWord::SpreadStop => None,
            OrderWord::Vol => None,
        };
        // Each exit on its side of the entry `px`.
        let exit = |qty: Decimal, take: Option<Decimal>| Tranche {
            qty,
            take: take.map(|take| take + Decimal::ONE),
            stop: Stop {
                price: px - Decimal::ONE,
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let equity = |exec| tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, exec);
        let group = |side, entry, exits| OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side,
            qty: Decimal::ONE,
            entry,
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let kind_of = |word: OrderWord| -> Option<OrderIntent> {
            let half = Decimal::new(5, 1);
            let kind = match word {
                OrderWord::Bracket => group(
                    Side::Buy,
                    Some(Exec::Limit(px)),
                    vec![exit(Decimal::ONE, Some(px))],
                ),
                OrderWord::Oto => group(
                    Side::Buy,
                    Some(Exec::Limit(px)),
                    vec![exit(Decimal::ONE, None)],
                ),
                OrderWord::Oco => group(Side::Sell, None, vec![exit(Decimal::ONE, Some(px))]),
                OrderWord::MultiBracket => group(
                    Side::Buy,
                    Some(Exec::Limit(px)),
                    vec![exit(half, Some(px)), exit(half, Some(px))],
                ),
                // Option words, not equity ones.
                OrderWord::MultiLeg | OrderWord::Vol => return None,
                exec_word => return exec_of(exec_word).map(equity),
            };
            Some(OrderIntent {
                kind,
                ..equity(Exec::Market)
            })
        };
        let refused = |placed: Result<_, BrokerageError>, shape: &str| match placed {
            Err(BrokerageError::Unsupported(words)) => {
                assert_eq!(words, format!("taji_sim does not send {shape}"));
            }
            other => panic!("{shape}: expected the unsent refusal, got {other:?}"),
        };

        for word in OrderWord::ALL {
            let Some(intent) = kind_of(word) else {
                continue;
            };
            let placed = sim.place_order("tok", &intent).await;
            if caps.equity.orders.kinds.contains(&word) {
                assert!(placed.is_ok(), "declared {word:?}: {placed:?}");
            } else {
                refused(placed, word.wire());
            }
        }
        for word in TifWord::ALL {
            let tif = match word {
                TifWord::Day => Tif::Day,
                TifWord::Gtc => Tif::Gtc,
                TifWord::Gtd => Tif::Gtd(taji_brokerage::GoodTill::Date(jiff::civil::date(
                    2026, 7, 31,
                ))),
                TifWord::Ioc => Tif::Ioc,
                TifWord::Fok => Tif::Fok,
                TifWord::Dtc => Tif::Dtc,
                TifWord::Gtx => Tif::Gtx,
                TifWord::Minutes => Tif::Minutes,
                TifWord::EndOfWeek => Tif::EndOfWeek,
                TifWord::EndOfMonth => Tif::EndOfMonth,
                TifWord::NextEndOfMonth => Tif::NextEndOfMonth,
            };
            let mut intent = equity(Exec::Limit(px));
            if let OrderKind::Order { tif: at, .. } = &mut intent.kind {
                *at = tif;
            }
            let placed = sim.place_order("tok", &intent).await;
            assert_eq!(
                placed.is_ok(),
                caps.equity.orders.tifs.contains(&word),
                "{word:?}: {placed:?}"
            );
        }
        let mut extended = equity(Exec::Limit(px));
        let mut dollars = equity(Exec::Market);
        let mut short = tests_support::equity_intent("SPY", Side::Sell, Decimal::ONE, Exec::Market);
        if let (
            OrderKind::Order { session, .. },
            OrderKind::Order { qty, notional, .. },
            OrderKind::Order { effect, .. },
        ) = (&mut extended.kind, &mut dollars.kind, &mut short.kind)
        {
            *session = EquitySession::Extended;
            *qty = Decimal::ZERO;
            *notional = Some(Decimal::TEN);
            *effect = Some(PositionIntentEffect::Open);
        }
        assert!(caps.equity.orders.sessions.extended);
        assert!(sim.place_order("tok", &extended).await.is_ok());
        if let OrderKind::Order { session, .. } = &mut extended.kind {
            *session = EquitySession::H24;
        }
        assert!(caps.equity.orders.sessions.h24);
        assert!(sim.place_order("tok", &extended).await.is_ok());
        assert!(caps.equity.orders.notional);
        assert!(sim.place_order("tok", &dollars).await.is_ok());
        assert_eq!(caps.equity.orders.short, Tri::Yes);
        assert!(sim.place_order("tok", &short).await.is_ok());
        assert!(!caps.future_option.trade);
        let fop = OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: "NQZ26 C30750".into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(taji_brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..equity(Exec::Market)
        };
        refused(sim.place_order("tok", &fop).await, "future_option");
        let half = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(5, 1), Exec::Market);
        assert_eq!(
            sim.place_order("tok", &half).await.is_ok(),
            caps.equity.orders.fractional,
            "fractional is declared as the sim answers a 0.5-share market order"
        );
        assert!(caps.equity.orders.constraints.is_empty());
        for word in ConstraintWord::ALL {
            // The modes' loop below; a spread's word has no equity order.
            if matches!(word, ConstraintWord::Oca | ConstraintWord::CrossExpiry) {
                continue;
            }
            if word == ConstraintWord::Adjust {
                let Some(mut oto) = kind_of(OrderWord::Oto) else {
                    unreachable!("an OTO is an equity kind")
                };
                if let OrderKind::Order { exits, .. } = &mut oto.kind {
                    exits[0].stop.adjust = Some(taji_brokerage::Adjust {
                        at: px,
                        to: taji_brokerage::AdjustTo::Stop(px),
                    });
                }
                refused(sim.place_order("tok", &oto).await, word.wire());
                continue;
            }
            let c = serde_json::from_value(match word {
                ConstraintWord::Activate => serde_json::json!({"activate": [
                    {"symbol": "SPY", "predicate": "Gte", "price": "1"}
                ]}),
                ConstraintWord::ActivateAt => {
                    serde_json::json!({"activate_at": "2026-07-06T14:00:00Z"})
                }
                ConstraintWord::ActivateVolume => serde_json::json!({"activate": [
                    {"symbol": "SPY", "predicate": "Gte", "volume": 1}
                ]}),
                ConstraintWord::ActivateChange => serde_json::json!({"activate": [
                    {"symbol": "SPY", "predicate": "Gte", "percent": "1"}
                ]}),
                ConstraintWord::ActivateMargin => serde_json::json!({"activate": [
                    {"predicate": "Lte", "cushion": 1}
                ]}),
                ConstraintWord::ActivateFill => serde_json::json!({"activate": [
                    {"symbol": "SPY", "class": "Equity"}
                ]}),
                ConstraintWord::Trigger => serde_json::json!({"trigger": "last"}),
                ConstraintWord::Active => serde_json::json!({"active": {
                    "start": "2026-07-06T14:00:00Z", "end": "2026-07-06T15:00:00Z"
                }}),
                ConstraintWord::Route => serde_json::json!({"route": "ARCX"}),
                ConstraintWord::Peg => serde_json::json!({"peg": "mid"}),
                ConstraintWord::PegOffset => serde_json::json!({"peg_offset": {"Amount": "1"}}),
                ConstraintWord::Scale => {
                    serde_json::json!({"scale": {"level_size": 1, "increment": "0.01"}})
                }
                ConstraintWord::Algo => serde_json::json!({"algo": {"strategy": "vwap"}}),
                ConstraintWord::ShowOnly
                | ConstraintWord::DiscretionaryPrice
                | ConstraintWord::PegOffsetHalf => {
                    serde_json::json!({word.wire(): "1"})
                }
                ConstraintWord::MinQty
                | ConstraintWord::PostToAts
                | ConstraintWord::DurationSecs
                | ConstraintWord::PegMinQty
                | ConstraintWord::PegCompeteSize => serde_json::json!({word.wire(): 1}),
                ConstraintWord::TaxLot => serde_json::json!({"tax_lot": "fifo"}),
                ConstraintWord::ActivationPrice => serde_json::json!({"activation_price": "1"}),
                ConstraintWord::StopLink => serde_json::json!({"stop_link": "mark"}),
                ConstraintWord::LimitLink => {
                    serde_json::json!({"limit_link": {"basis": "trigger", "unit": "value"}})
                }
                _ => serde_json::json!({word.wire(): true}),
            })
            .unwrap();
            let mut intent = equity(Exec::Limit(px));
            if let OrderKind::Order { constraints, .. } = &mut intent.kind {
                *constraints = Some(c);
            }
            refused(sim.place_order("tok", &intent).await, word.wire());
        }
        for mode in [
            taji_brokerage::OcaMode::ReduceWithBlock,
            taji_brokerage::OcaMode::ReduceNonBlock,
        ] {
            for word in [OrderWord::Bracket, OrderWord::Oco] {
                let Some(mut intent) = kind_of(word) else {
                    unreachable!("an equity group")
                };
                if let OrderKind::Order { exits, .. } = &mut intent.kind {
                    exits[0].oca = mode;
                }
                refused(sim.place_order("tok", &intent).await, "oca");
            }
        }
        for (exec, word) in [
            (super::Exec::Market, OrderWord::Market),
            (super::Exec::Limit(px), OrderWord::Limit),
            (super::Exec::Stop(px), OrderWord::Stop),
            (
                super::Exec::StopLimit {
                    stop: px,
                    limit: px,
                },
                OrderWord::StopLimit,
            ),
        ] {
            let mut intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
            if let OrderKind::Order { entry, .. } = &mut intent.kind {
                *entry = Some(exec);
            }
            assert!(caps.future.orders.kinds.contains(&word), "{word:?}");
            assert!(sim.place_order("tok", &intent).await.is_ok(), "{word:?}");
        }
        let plain = [
            (super::Exec::Market, OrderWord::Market),
            (super::Exec::Limit(px), OrderWord::Limit),
            (super::Exec::Stop(px), OrderWord::Stop),
            (
                super::Exec::StopLimit {
                    stop: px,
                    limit: px,
                },
                OrderWord::StopLimit,
            ),
        ];
        for (exec, word) in plain.clone() {
            let placed = sim
                .place_order("tok", &crypto(exec, Tif::Gtc, Decimal::ONE, None))
                .await;
            assert!(caps.crypto.orders.kinds.contains(&word), "{word:?}");
            assert!(placed.is_ok(), "crypto {word:?}: {placed:?}");
        }
        for (exec, word) in plain {
            let placed = sim.place_order("tok", &call(exec)).await;
            if caps.option.orders.kinds.contains(&word) {
                assert!(placed.is_ok(), "option {word:?}: {placed:?}");
            } else {
                refused(placed, &format!("single-leg option {}", word.wire()));
            }
        }
        for word in TifWord::ALL {
            let tif = match word {
                TifWord::Day => Tif::Day,
                TifWord::Gtc => Tif::Gtc,
                TifWord::Gtd => Tif::Gtd(taji_brokerage::GoodTill::Date(jiff::civil::date(
                    2026, 7, 31,
                ))),
                TifWord::Ioc => Tif::Ioc,
                TifWord::Fok => Tif::Fok,
                TifWord::Dtc => Tif::Dtc,
                TifWord::Gtx => Tif::Gtx,
                TifWord::Minutes => Tif::Minutes,
                TifWord::EndOfWeek => Tif::EndOfWeek,
                TifWord::EndOfMonth => Tif::EndOfMonth,
                TifWord::NextEndOfMonth => Tif::NextEndOfMonth,
            };
            let placed = sim
                .place_order(
                    "tok",
                    &crypto(super::Exec::Limit(px), tif, Decimal::ONE, None),
                )
                .await;
            if caps.crypto.orders.tifs.contains(&word) {
                assert!(placed.is_ok(), "crypto {word:?}: {placed:?}");
            } else {
                refused(placed, &format!("crypto tif {}", word.wire()));
            }
        }
        assert!(caps.crypto.orders.notional);
    }

    // ── Resting equity orders off marks (the `taji_sim` row) ────────────────

    /// The stored 1m bars per symbol, oldest first, each symbol's newest
    /// quote and print, and whether the next ticks say they are delayed.
    #[derive(Debug, Default)]
    struct TestMarks {
        bars: Mutex<std::collections::HashMap<String, Vec<super::Mark>>>,
        quotes: Mutex<std::collections::HashMap<String, super::Quote>>,
        prints: Mutex<std::collections::HashMap<String, super::Print>>,
        delayed: std::sync::atomic::AtomicBool,
    }

    /// The provider every test tick names.
    fn alpaca() -> super::ProviderId {
        super::ProviderId::register("alpaca").unwrap()
    }

    impl super::Marks for TestMarks {
        fn last(&self, symbol: &str) -> Option<super::Mark> {
            self.bars.lock().unwrap().get(symbol)?.last().copied()
        }

        fn since(&self, symbol: &str, after: jiff::Timestamp) -> Vec<super::Mark> {
            let bars = self.bars.lock().unwrap();
            bars.get(symbol)
                .into_iter()
                .flatten()
                .filter(|bar| bar.open_at + jiff::SignedDuration::from_secs(60) > after)
                .copied()
                .collect()
        }

        fn quote(&self, symbol: &str) -> Option<super::Quote> {
            self.quotes.lock().unwrap().get(symbol).copied()
        }

        fn print(&self, symbol: &str) -> Option<super::Print> {
            self.prints.lock().unwrap().get(symbol).copied()
        }
    }

    impl TestMarks {
        /// Quote `symbol` `bid` x `ask`, stamped `at` (RFC3339).
        fn quote_at(&self, symbol: &str, at: &str, bid: Decimal, ask: Decimal) {
            let quote = super::Quote {
                at: ts(at),
                bid,
                ask,
                source: alpaca(),
                delayed: self.delayed.load(std::sync::atomic::Ordering::Relaxed),
            };
            self.quotes.lock().unwrap().insert(symbol.into(), quote);
        }

        /// A print of `symbol` at `price`, stamped `at`.
        fn print_at(&self, symbol: &str, at: &str, price: Decimal) {
            let print = super::Print {
                at: ts(at),
                price,
                source: alpaca(),
                delayed: self.delayed.load(std::sync::atomic::Ordering::Relaxed),
            };
            self.prints.lock().unwrap().insert(symbol.into(), print);
        }

        /// Store the bar opening at `open_at` (RFC3339), prices in dollars.
        fn set(&self, symbol: &str, open_at: &str, [open, high, low, close]: [i64; 4]) {
            let mark = super::Mark {
                open_at: ts(open_at),
                open: Decimal::from(open),
                high: Decimal::from(high),
                low: Decimal::from(low),
                close: Decimal::from(close),
            };
            let mut held = self.bars.lock().unwrap();
            let bars = held.entry(symbol.into()).or_default();
            bars.retain(|bar| bar.open_at != mark.open_at);
            bars.push(mark);
            bars.sort_by_key(|bar| bar.open_at);
        }
    }

    /// A marked sim at `start` (10:30 ET on 2026-07-06 by the callers).
    fn marked_sim(start: &str) -> (SimBroker, Arc<VirtualClock>, Arc<TestMarks>) {
        let vc = Arc::new(VirtualClock::new(ts(start)));
        let marks = Arc::new(TestMarks::default());
        let sim = SimBroker::with_marks(Clock::Virtual(vc.clone()), marks.clone());
        (sim, vc, marks)
    }

    fn resting(side: Side, exec: Exec, tif: Tif, session: EquitySession) -> OrderIntent {
        let mut intent = tests_support::equity_intent("SPY", side, Decimal::ONE, exec);
        if let OrderKind::Order {
            tif: at,
            session: at_session,
            ..
        } = &mut intent.kind
        {
            *at = tif;
            *at_session = session;
        }
        intent
    }

    /// The one execution of a filled snapshot: `(price, timestamp, id)`.
    fn execution(snap: &super::OrderSnapshot) -> (Decimal, String, String) {
        assert_eq!(snap.state, "filled", "{snap:?}");
        let exec = &only_leg(snap).executions[0];
        (
            exec.price,
            exec.timestamp.clone(),
            exec.execution_id.clone().unwrap(),
        )
    }

    /// Move the clock to `at` and quote SPY there, `bid` x `ask` in dollars.
    fn quote(vc: &VirtualClock, marks: &TestMarks, at: &str, bid: i64, ask: i64) {
        vc.set(ts(at));
        marks.quote_at("SPY", at, Decimal::from(bid), Decimal::from(ask));
    }

    /// The repro: a SPY buy limit under the ask rests through
    /// quotes; replaced over it, the next quote fills it at its ask, with no
    /// bar stored.
    #[tokio::test]
    async fn a_buy_limit_replaced_over_the_ask_fills_at_the_next_quotes_ask() {
        let c = |cents| Decimal::new(cents, 2);
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = sim
            .place_order(
                "tok",
                &resting(
                    Side::Buy,
                    Exec::Limit(c(76900)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        for (at, bid, ask) in [
            ("2026-07-06T14:30:01Z", 76929, 76931),
            ("2026-07-06T14:30:02Z", 76928, 76930),
        ] {
            vc.set(ts(at));
            marks.quote_at("SPY", at, c(bid), c(ask));
            assert_eq!(state(&sim, &placed.order_id).await, "confirmed", "{at}");
        }
        let req = ReplaceRequest::new(None, Some(c(76941)), None).unwrap();
        let ack = sim
            .replace_order("tok", &placed.order_id, &req)
            .await
            .unwrap();
        assert_eq!(
            state(&sim, &ack.new_order_id).await,
            "confirmed",
            "the quote before the replace fills nothing"
        );
        vc.set(ts("2026-07-06T14:30:03Z"));
        marks.quote_at("SPY", "2026-07-06T14:30:03Z", c(76929), c(76931));
        let snap = sim.order_status("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(
            execution(&snap),
            (
                c(76931),
                "2026-07-06T14:30:03Z".to_string(),
                format!("{}-live-exec", ack.new_order_id)
            )
        );
        assert!(marks.bars.lock().unwrap().is_empty(), "no bar stored");
    }

    /// With no usable quote (older than the order, crossed, or older than
    /// 5 s) a resting order, and a market one, fills off the newest print
    /// newer than the order.
    #[tokio::test]
    async fn without_a_usable_quote_a_print_newer_than_the_order_fills() {
        let c = |cents| Decimal::new(cents, 2);
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:30Z");
        let market = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market),
            )
            .await
            .unwrap();
        let placed = sim
            .place_order(
                "tok",
                &resting(
                    Side::Buy,
                    Exec::Limit(Decimal::from(100)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T14:30:31Z"));
        marks.quote_at("SPY", "2026-07-06T14:30:20Z", c(9900), c(9950));
        marks.print_at("SPY", "2026-07-06T14:30:25Z", c(9900));
        for id in [&placed.order_id, &market.order_id] {
            assert_eq!(state(&sim, id).await, "confirmed", "older");
        }
        vc.set(ts("2026-07-06T14:30:41Z"));
        marks.quote_at("SPY", "2026-07-06T14:30:40Z", c(9960), c(9940));
        for id in [&placed.order_id, &market.order_id] {
            assert_eq!(state(&sim, id).await, "confirmed", "crossed");
        }
        vc.set(ts("2026-07-06T14:30:48Z"));
        marks.quote_at("SPY", "2026-07-06T14:30:42Z", c(9940), c(9950));
        for id in [&placed.order_id, &market.order_id] {
            assert_eq!(state(&sim, id).await, "confirmed", "stale");
        }
        marks.print_at("SPY", "2026-07-06T14:30:45Z", c(9980));
        for (id, suffix) in [(&placed.order_id, "live"), (&market.order_id, "eq")] {
            let snap = sim.order_status("tok", id).await.unwrap();
            assert_eq!(
                execution(&snap),
                (
                    c(9980),
                    "2026-07-06T14:30:45Z".to_string(),
                    format!("{id}-{suffix}-exec")
                )
            );
            assert_eq!(
                snap.why.as_deref(),
                Some("filled at alpaca's print of 2026-07-06T14:30:45Z")
            );
        }
    }

    /// An order outside its session waits for it, as Robinhood and Schwab
    /// hold one: at night a `regular` market rests, a cancel ends it, and the
    /// rest fill at the open's ask, while a `24h` order (a limit: off the
    /// regular session every venue takes a limit alone) fills at the night's
    /// ask.
    #[tokio::test]
    async fn a_market_outside_its_session_waits_for_it() {
        let c = |cents| Decimal::new(cents, 2);
        // 22:00 ET Monday 2026-07-06, in the 24/5 day of the 7th.
        let (sim, vc, marks) = marked_sim("2026-07-07T02:00:00Z");
        let market = resting(Side::Buy, Exec::Market, Tif::Day, EquitySession::Regular);
        let night = resting(
            Side::Buy,
            Exec::Limit(c(72000)),
            Tif::Day,
            EquitySession::H24,
        );
        let night = sim.place_order("tok", &night).await.unwrap();
        let regular = sim.place_order("tok", &market).await.unwrap();
        let canceled = sim.place_order("tok", &market).await.unwrap();
        vc.set(ts("2026-07-07T02:00:01Z"));
        marks.quote_at("SPY", "2026-07-07T02:00:01Z", c(71340), c(71350));
        assert_eq!(
            execution(&sim.order_status("tok", &night.order_id).await.unwrap()).0,
            c(71350),
            "the night's ask"
        );
        for id in [&regular.order_id, &canceled.order_id] {
            assert_eq!(state(&sim, id).await, "confirmed", "outside its session");
        }
        sim.cancel_order("tok", &canceled.order_id).await.unwrap();
        assert_eq!(state(&sim, &canceled.order_id).await, "canceled");
        quote(&vc, &marks, "2026-07-07T13:30:00Z", 714, 715);
        assert_eq!(
            execution(&sim.order_status("tok", &regular.order_id).await.unwrap()),
            (
                Decimal::from(715),
                "2026-07-07T13:30:00Z".to_string(),
                format!("{}-eq-exec", regular.order_id)
            ),
            "the open's ask"
        );
        assert_eq!(state(&sim, &canceled.order_id).await, "canceled");
    }

    /// A closed bar through an equity limit fills nothing while the quote
    /// stands away from it.
    #[tokio::test]
    async fn a_bar_through_an_equity_limit_with_the_quote_away_does_not_fill_it() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = sim
            .place_order(
                "tok",
                &resting(
                    Side::Buy,
                    Exec::Limit(Decimal::from(99)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        marks.set("SPY", "2026-07-06T14:30:00Z", [100, 100, 98, 99]);
        quote(&vc, &marks, "2026-07-06T14:31:01Z", 100, 101);
        assert_eq!(state(&sim, &placed.order_id).await, "confirmed");
    }

    /// One settable net quote and its legs' mids.
    #[derive(Debug, Default)]
    struct NetMarks(Mutex<Option<super::SpreadMark>>);

    impl super::Marks for NetMarks {
        fn last(&self, _symbol: &str) -> Option<super::Mark> {
            None
        }

        fn net<'a>(
            &'a self,
            _legs: &'a [taji_brokerage::intent::Leg],
        ) -> std::pin::Pin<Box<dyn Future<Output = Option<super::SpreadMark>> + Send + 'a>>
        {
            Box::pin(std::future::ready(self.0.lock().unwrap().clone()))
        }
    }

    /// A put vertical sold for a 1.20 credit: a net before its placement
    /// minute and a worse one rest it; repriced to a 1.00 credit, a 1.10 net
    /// mid fills it at the net, each leg at its mid but the first, which takes
    /// the residual (2.60 → 2.50), and the fill stays put.
    #[tokio::test]
    async fn an_unscripted_spread_fills_by_net_mid_at_its_net() {
        use taji_brokerage::intent::{Leg as SpreadLeg, NetPrice, PositionIntentEffect};
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T14:30:30Z")));
        let marks = Arc::new(NetMarks::default());
        let sim = SimBroker::with_marks(Clock::Virtual(vc.clone()), marks.clone());
        let mut intent = tests_support::condor_intent("vertical");
        let leg = |contract: &str, side| SpreadLeg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        if let OrderKind::Spread { legs, net, .. } = &mut intent.kind {
            *legs = vec![
                leg("SPY260717P00500000", Side::Sell),
                leg("SPY260717P00495000", Side::Buy),
            ];
            *net = NetPrice::Credit(Decimal::new(120, 2));
        }
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let quote = |at: &str, mid: i64| {
            *marks.0.lock().unwrap() = Some((
                taji_brokerage::spread::NetQuote {
                    bid: Decimal::new(mid - 5, 2),
                    ask: Decimal::new(mid + 5, 2),
                    mid: Decimal::new(mid, 2),
                    ts: Some(ts(at)),
                },
                vec![Decimal::new(260, 2), Decimal::new(260 + mid, 2)],
            ));
        };
        quote("2026-07-06T14:30:20Z", -130);
        assert_eq!(
            state(&sim, &placed.order_id).await,
            "confirmed",
            "before it"
        );
        vc.set(ts("2026-07-06T14:31:05Z"));
        quote("2026-07-06T14:31:05Z", -110);
        assert_eq!(state(&sim, &placed.order_id).await, "confirmed", "worse");
        let req = ReplaceRequest::new(None, Some(Decimal::new(-100, 2)), None).unwrap();
        let ack = sim
            .replace_order("tok", &placed.order_id, &req)
            .await
            .unwrap();
        assert_eq!(ack.new_order_id, placed.order_id);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(snap.state, "filled", "{snap:?}");
        let prices: Vec<_> = snap.legs.iter().map(|l| l.executions[0].price).collect();
        assert_eq!(prices, vec![Decimal::new(250, 2), Decimal::new(150, 2)]);
        quote("2026-07-06T14:31:30Z", -200);
        let again = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(again.legs, snap.legs);
    }

    /// A calendar fills off its net as a spread at one expiry does, and each
    /// leg leaves the account at its own expiry: the near one alone at its.
    #[tokio::test]
    async fn a_calendar_fills_and_each_leg_settles_at_its_own_expiry() {
        use taji_brokerage::intent::{Leg as SpreadLeg, NetPrice, PositionIntentEffect};
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T14:30:30Z")));
        let mark = (
            taji_brokerage::spread::NetQuote::new(
                Decimal::new(95, 2),
                Decimal::new(105, 2),
                Some(ts("2026-07-06T14:31:05Z")),
            ),
            vec![Decimal::new(200, 2), Decimal::new(300, 2)],
        );
        let marks = Arc::new(NetMarks(Mutex::new(Some(mark))));
        let sim = SimBroker::with_marks(Clock::Virtual(vc.clone()), marks);
        let mut intent = tests_support::condor_intent("calendar");
        let leg = |contract: &str, side| SpreadLeg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        if let OrderKind::Spread { legs, net, .. } = &mut intent.kind {
            *legs = vec![
                leg("SPXW260717C06000000", Side::Sell),
                leg("SPX260821C06000000", Side::Buy),
            ];
            *net = NetPrice::Debit(Decimal::ONE);
        }
        let placed = sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T14:31:05Z"));
        assert_eq!(state(&sim, &placed.order_id).await, "filled");
        let listed = async || {
            let mut ids: Vec<_> = (sim.positions("tok", &intent.account).await.unwrap())
                .into_iter()
                .map(|p| p.instrument_id)
                .collect();
            ids.sort();
            ids
        };
        assert_eq!(
            listed().await,
            ["SPX260821C06000000", "SPXW260717C06000000"]
        );
        let settled = |day| {
            taji_brokerage::calendar::session_end_utc(day).unwrap()
                + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS)
        };
        vc.set(settled(jiff::civil::date(2026, 7, 17)));
        assert_eq!(listed().await, ["SPX260821C06000000"], "the near leg alone");
        vc.set(settled(jiff::civil::date(2026, 8, 21)));
        assert_eq!(listed().await, Vec::<String>::new());
    }

    /// A spread whose quotes carry no time could never fill: it is refused, as
    /// a lone option with no bars is, never left working.
    #[tokio::test]
    async fn a_spread_off_undated_quotes_is_refused() {
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T14:30:30Z")));
        let undated = taji_brokerage::spread::NetQuote::new(
            Decimal::new(-135, 2),
            Decimal::new(-125, 2),
            None,
        );
        let marks = NetMarks(Mutex::new(Some((undated, Vec::new()))));
        let sim = SimBroker::with_marks(Clock::Virtual(vc), Arc::new(marks));
        let refused = sim
            .place_order("tok", &tests_support::condor_intent("vertical"))
            .await
            .unwrap_err();
        assert_eq!(
            refused.to_string(),
            BrokerageError::unsent(
                "taji_sim",
                "an option spread whose quotes carry no time (link a brokerage that quotes options)"
            )
            .to_string()
        );
    }

    /// A Market buy fills at a usable ask; with none, or one older than 5 s,
    /// it rests until one comes, never at its `ref_price`.
    #[tokio::test]
    async fn a_market_buy_fills_at_the_ask_and_rests_without_one() {
        let c = |cents| Decimal::new(cents, 2);
        let market = || tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market);
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:02Z");
        let bare = sim.place_order("tok", &market()).await.unwrap();
        assert_eq!(state(&sim, &bare.order_id).await, "confirmed", "no quote");

        let placed = sim.place_order("tok", &market()).await.unwrap();
        marks.quote_at("SPY", "2026-07-06T14:30:03Z", c(10010), c(10020));
        vc.set(ts("2026-07-06T14:30:04Z"));
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, c(10020), "the ask");
        marks.quote_at("SPY", "2026-07-06T14:30:05Z", c(10110), c(10120));
        let again = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&again).0, c(10020), "sticky");

        let late = sim.place_order("tok", &market()).await.unwrap();
        vc.set(ts("2026-07-06T14:30:11Z"));
        assert_eq!(state(&sim, &late.order_id).await, "confirmed", "stale");
        marks.quote_at("SPY", "2026-07-06T14:30:11Z", c(10130), c(10140));
        for order in [&late, &bare] {
            let snap = sim.order_status("tok", &order.order_id).await.unwrap();
            assert_eq!(
                execution(&snap),
                (
                    c(10140),
                    "2026-07-06T14:30:11Z".to_string(),
                    format!("{}-eq-exec", order.order_id)
                ),
                "the first quote that comes"
            );
        }
    }

    /// A Market takes the book standing when it arrives, a buy its ask and
    /// a sell its bid, not the ref_price (the last), even when the quote is older
    /// than the order. Compared 2026-11-19:
    /// - Robinhood (no paper account): a market order takes "the next available price"; the price shown is the last trade, which "might not be the best available price" (support market-order-update).
    /// - Schwab paperMoney: its fill rule unread, every schwab.com page answered 403.
    /// - Massive, Databento: data vendors; they fill no order.
    #[tokio::test]
    async fn a_market_takes_the_quote_standing_when_it_arrives() {
        let c = |cents| Decimal::new(cents, 2);
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:02Z");
        marks.quote_at("SPY", "2026-07-06T14:30:01Z", c(10010), c(10020));
        for (side, px) in [(Side::Buy, c(10020)), (Side::Sell, c(10010))] {
            let market = tests_support::equity_intent("SPY", side, Decimal::ONE, Exec::Market);
            let placed = sim.place_order("tok", &market).await.unwrap();
            vc.set(ts("2026-07-06T14:30:03Z"));
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(execution(&snap).0, px, "{side:?}");
        }
    }

    /// A crypto Market fills at its quote, in any hour, else the newest print
    /// after it, else rests: never at its `ref_price`, which a client's spot
    /// of 1 once made the fill.
    #[tokio::test]
    async fn a_crypto_market_fills_at_its_quote_never_its_ref_price() {
        let d = Decimal::from;
        let (sim, vc, marks) = marked_sim("2026-07-04T07:00:00Z");
        let mut market = crypto(super::Exec::Market, Tif::Gtc, Decimal::ONE, None);
        market.ref_price = Decimal::ONE;
        let bare = sim.place_order("tok", &market).await.unwrap();
        assert_eq!(state(&sim, &bare.order_id).await, "confirmed", "no price");

        marks.quote_at("BTC/USD", "2026-07-04T07:00:01Z", d(60_000), d(60_010));
        vc.set(ts("2026-07-04T07:00:02Z"));
        let placed = sim.place_order("tok", &market).await.unwrap();
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, d(60_010), "the ask");

        vc.set(ts("2026-07-04T07:00:30Z"));
        let late = sim.place_order("tok", &market).await.unwrap();
        marks.print_at("BTC/USD", "2026-07-04T07:00:31Z", d(60_005));
        let snap = sim.order_status("tok", &late.order_id).await.unwrap();
        assert_eq!(
            execution(&snap).0,
            d(60_005),
            "the print after a stale quote"
        );
    }

    /// Each resting word places, rests through a quote that does not reach
    /// it, then fills whole at its side of the first quote through it (the
    /// ask for a buy, the bid for a sell, at the price or better), at the
    /// quote's instant -- and the fill is sticky once the quote moves on.
    #[tokio::test]
    async fn each_resting_word_fills_at_its_side_of_the_first_quote_through_it() {
        let d = Decimal::from;
        // (side, exec, the quote [bid, ask], the price it fills at)
        let cases = [
            (Side::Buy, Exec::Limit(d(99)), [98, 99], d(99)),
            (Side::Buy, Exec::Limit(d(99)), [96, 97], d(97)),
            (Side::Sell, Exec::Limit(d(101)), [101, 102], d(101)),
            (Side::Sell, Exec::Limit(d(101)), [103, 104], d(103)),
            (Side::Buy, Exec::Stop(d(101)), [100, 101], d(101)),
            (Side::Buy, Exec::Stop(d(101)), [102, 103], d(103)),
            (Side::Sell, Exec::Stop(d(99)), [99, 100], d(99)),
            (Side::Sell, Exec::Stop(d(99)), [97, 98], d(97)),
        ];
        for (side, exec, [bid, ask], price) in cases {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let placed = sim
                .place_order(
                    "tok",
                    &resting(side, exec.clone(), Tif::Day, EquitySession::Regular),
                )
                .await
                .unwrap_or_else(|e| panic!("{exec:?} places: {e:?}"));
            quote(&vc, &marks, "2026-07-06T14:30:01Z", 100, 100);
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(snap.state, "confirmed", "{exec:?}");
            quote(&vc, &marks, "2026-07-06T14:30:02Z", bid, ask);
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            let id = format!("{}-live-exec", placed.order_id);
            assert_eq!(
                execution(&snap),
                (price, "2026-07-06T14:30:02Z".to_string(), id.clone()),
                "{exec:?}"
            );
            quote(&vc, &marks, "2026-07-06T14:30:03Z", 150, 150);
            let again = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(
                execution(&again),
                (price, "2026-07-06T14:30:02Z".into(), id)
            );
            let held = sim.positions("tok", "5RH00000").await.unwrap();
            let signed = if side == Side::Buy { d(1) } else { d(-1) };
            assert_eq!(held[0].side_quantity, signed, "{exec:?}: posted once");
        }
    }

    fn resting_future(side: Side, exec: super::Exec, tif: Tif) -> OrderIntent {
        let mut intent = tests_support::future_intent(side, Decimal::ONE);
        if let OrderKind::Order {
            entry: at, tif: t, ..
        } = &mut intent.kind
        {
            *at = Some(exec);
            *t = tif;
        }
        intent
    }

    /// A future Limit, Stop and StopLimit each rest through a bar that does not
    /// reach them, then fill off the one that does -- outside RTH, since a
    /// future trades near all day.
    #[tokio::test]
    async fn a_resting_future_fills_off_the_bar_that_trades_through_it() {
        let d = Decimal::from;
        let cases = [
            (
                Side::Buy,
                super::Exec::Limit(d(99)),
                [100, 101, 98, 100],
                d(99),
            ),
            (
                Side::Sell,
                super::Exec::Stop(d(99)),
                [100, 101, 98, 99],
                d(99),
            ),
            (
                Side::Buy,
                super::Exec::StopLimit {
                    stop: d(101),
                    limit: d(102),
                },
                [101, 103, 99, 102],
                d(101),
            ),
        ];
        for (side, exec, bar, price) in cases {
            // 19:00 ET, past the equity close.
            let (sim, _vc, marks) = marked_sim("2026-07-06T23:00:00Z");
            let placed = sim
                .place_order("tok", &resting_future(side, exec.clone(), Tif::Gtc))
                .await
                .unwrap_or_else(|e| panic!("{exec:?} places: {e:?}"));
            marks.set("MNQZ26", "2026-07-06T23:00:00Z", [100, 100, 100, 100]);
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(snap.state, "confirmed", "{exec:?}");
            marks.set("MNQZ26", "2026-07-06T23:01:00Z", bar);
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(
                execution(&snap),
                (
                    price,
                    "2026-07-06T23:02:00Z".to_string(),
                    format!("{}-bar-exec", placed.order_id)
                ),
                "{exec:?}"
            );
            let held = sim.positions("tok", "5RH00000").await.unwrap();
            let signed = if side == Side::Buy { d(1) } else { d(-1) };
            assert_eq!(held[0].instrument_id, "MNQZ26");
            assert_eq!(held[0].side_quantity, signed, "{exec:?}");
        }
    }

    /// Closed bars and quotes, the bar forming, the symbols watched, why there
    /// are no live bars, and why no quotes stream.
    #[derive(Debug, Default)]
    struct LiveMarks {
        bars: TestMarks,
        forming: Mutex<Option<super::Mark>>,
        watched: Mutex<Vec<String>>,
        barless: Option<String>,
        unquoted: Option<String>,
    }

    impl super::Marks for LiveMarks {
        fn last(&self, symbol: &str) -> Option<super::Mark> {
            self.bars.last(symbol)
        }

        fn quote(&self, symbol: &str) -> Option<super::Quote> {
            self.bars.quote(symbol)
        }

        fn quote_source(&self, _symbol: &str) -> Result<(), String> {
            match &self.unquoted {
                Some(why) => Err(why.clone()),
                None => Ok(()),
            }
        }

        fn since(&self, symbol: &str, after: jiff::Timestamp) -> Vec<super::Mark> {
            self.bars.since(symbol, after)
        }

        fn watch(&self, symbol: &str) {
            self.watched.lock().unwrap().push(symbol.into());
        }

        fn forming(&self, _symbol: &str) -> Option<super::Mark> {
            *self.forming.lock().unwrap()
        }

        fn live_source(&self, symbol: &str) -> Result<(), String> {
            match &self.barless {
                Some(why) if !symbol.starts_with("MNQ") => Err(why.clone()),
                _ => Ok(()),
            }
        }
    }

    impl LiveMarks {
        fn form(&self, open_at: &str, [open, high, low, close]: [i64; 4]) {
            *self.forming.lock().unwrap() = Some(super::Mark {
                open_at: ts(open_at),
                open: Decimal::from(open),
                high: Decimal::from(high),
                low: Decimal::from(low),
                close: Decimal::from(close),
            });
        }
    }

    fn live_sim(start: &str) -> (SimBroker, Arc<LiveMarks>) {
        let vc = Arc::new(VirtualClock::new(ts(start)));
        let marks = Arc::new(LiveMarks::default());
        (
            SimBroker::with_marks(Clock::Virtual(vc), marks.clone()),
            marks,
        )
    }

    /// A resting order is watched from placement, an equity as a future.
    #[tokio::test]
    async fn a_resting_order_is_watched_from_placement() {
        let (sim, marks) = live_sim("2026-07-06T23:00:00Z");
        sim.place_order(
            "tok",
            &resting(
                Side::Buy,
                Exec::Limit(Decimal::from(99)),
                Tif::Gtc,
                EquitySession::Regular,
            ),
        )
        .await
        .expect("an equity limit places");
        sim.place_order(
            "tok",
            &resting_future(Side::Buy, super::Exec::Limit(Decimal::from(99)), Tif::Gtc),
        )
        .await
        .expect("a future limit places");
        assert_eq!(
            *marks.watched.lock().unwrap(),
            vec!["SPY".to_string(), "MNQZ26".to_string()]
        );
    }

    /// The sim's book outlives the process: a second sim on the same file
    /// lists the first's orders under their ids, mints past them, watches what
    /// still rests, and re-posts no fill it already booked.
    #[tokio::test]
    async fn the_book_survives_a_relaunch() {
        let book = tempfile::tempdir().unwrap().keep().join("book");
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T23:00:00Z")));
        let relaunch = |marks: Arc<LiveMarks>| {
            SimBroker::with_marks(Clock::Virtual(vc.clone()), marks).with_book(book.clone())
        };
        let first = Arc::new(LiveMarks::default());
        let sim = relaunch(first.clone());
        let limit = |price| {
            resting_future(
                Side::Buy,
                super::Exec::Limit(Decimal::from(price)),
                Tif::Gtc,
            )
        };
        let equity = sim
            .place_order(
                "tok",
                &resting(
                    Side::Buy,
                    Exec::Limit(Decimal::from(99)),
                    Tif::Gtc,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        let future = sim.place_order("tok", &limit(90)).await.unwrap();
        let filled = sim.place_order("tok", &limit(99)).await.unwrap();
        first
            .bars
            .set("MNQZ26", "2026-07-06T23:01:00Z", [100, 101, 98, 100]);
        vc.advance(180);
        let listed = |orders: Vec<super::OrderSnapshot>| {
            let mut ids: Vec<(String, String)> =
                orders.into_iter().map(|o| (o.order_id, o.state)).collect();
            ids.sort();
            ids
        };
        let before = listed(
            sim.orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
                .await
                .unwrap(),
        );
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held[0].side_quantity, Decimal::ONE, "{held:?}");
        drop(sim);

        let second = Arc::new(LiveMarks::default());
        let sim = relaunch(second.clone());
        let mut watched = second.watched.lock().unwrap().clone();
        watched.sort();
        assert_eq!(watched, ["MNQZ26", "SPY"]);
        let after = listed(
            sim.orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
                .await
                .unwrap(),
        );
        assert_eq!(after, before);
        assert!(
            [&equity, &future]
                .iter()
                .all(|o| after.contains(&(o.order_id.clone(), "confirmed".into()))),
            "{after:?}"
        );
        assert!(
            after.contains(&(filled.order_id.clone(), "filled".into())),
            "{after:?}"
        );
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1, "{held:?}");
        assert_eq!(held[0].side_quantity, Decimal::ONE, "the fill posts once");
        let next = sim.place_order("tok", &limit(80)).await.unwrap();
        assert!(
            after.iter().all(|(id, _)| *id != next.order_id),
            "{} is minted fresh",
            next.order_id
        );
        let _ = std::fs::remove_file(&book);
    }

    /// A book that does not parse is set aside as `<book>.corrupt-<secs>`
    /// before the sim starts empty, so a save never writes over it; a later
    /// set-aside keeps the earlier, and one that cannot be made saves nothing.
    #[tokio::test]
    async fn an_unreadable_book_is_set_aside_before_a_save() {
        let book = tempfile::tempdir().unwrap().keep().join("book");
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T23:00:00Z")));
        let open = || {
            SimBroker::with_marks(Clock::Virtual(vc.clone()), Arc::new(LiveMarks::default()))
                .with_book(book.clone())
        };
        let corrupt = |secs: i64| {
            let mut path = book.clone().into_os_string();
            path.push(format!(".corrupt-{secs}"));
            std::path::PathBuf::from(path)
        };
        let read = |path: &std::path::PathBuf| std::fs::read_to_string(path).unwrap();
        let order = resting(
            Side::Buy,
            Exec::Limit(Decimal::from(99)),
            Tif::Gtc,
            EquitySession::Regular,
        );
        open().place_order("tok", &order).await.unwrap();
        let written = read(&book);
        assert!(written.contains(r#""session":"regular""#), "{written}");
        let unparsed = written.replace(r#""session":"regular""#, r#""extended":false"#);
        std::fs::write(&book, &unparsed).unwrap();
        let first = vc.now().as_second();

        open().place_order("tok", &order).await.unwrap();
        assert_eq!(read(&corrupt(first)), unparsed);
        assert_ne!(read(&book), unparsed, "a fresh book");

        let unparsed_again = format!("{unparsed} ");
        std::fs::write(&book, &unparsed_again).unwrap();
        vc.advance(1);
        open().place_order("tok", &order).await.unwrap();
        assert_eq!(
            read(&corrupt(first)),
            unparsed,
            "the first set-aside survives"
        );
        assert_eq!(
            read(&corrupt(first + 1)),
            unparsed_again,
            "the second beside it"
        );

        // Its set-aside name is taken this second, so it stays where it is.
        let unsettable = format!("{unparsed}  ");
        std::fs::write(&book, &unsettable).unwrap();
        open().place_order("tok", &order).await.unwrap();
        assert_eq!(read(&book), unsettable, "not set aside, never saved over");
        assert_eq!(read(&corrupt(first + 1)), unparsed_again);
        for path in [book.clone(), corrupt(first), corrupt(first + 1)] {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Walk D (2026-11): the keyless sim refused every resting equity order
    /// for want of live bars. With no live bars a limit rests on the quote
    /// stream, fills when a quote crosses it, and its `why` names the quote's
    /// source and instant and says delayed as the tick does; with no quote
    /// stream it is refused, and a future (its own source) still rests.
    /// A market with no usable quote is not called delayed for want of live
    /// bars; it rests until a price comes, and its `why` names that price.
    /// Delayed is the tick's own word, as `plugins/yahoo/README.md` "Others on a
    /// delayed feed" compared (fetched 2026-10-27); Taji follows Schwab:
    /// - Schwab: each `/quotes` entry carries `realtime` true or false.
    /// - Robinhood: says its data "can" lag 15 minutes.
    /// - Massive: names a delayed feed by its host.
    /// - Databento: lists no delayed feed.
    #[tokio::test]
    async fn an_equity_fill_says_its_source_and_delayed_only_as_the_tick_does() {
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T14:30:00Z")));
        let marks = Arc::new(LiveMarks {
            barless: Some("no linked provider streams equity bars".into()),
            ..LiveMarks::default()
        });
        let sim = SimBroker::with_marks(Clock::Virtual(vc.clone()), marks.clone());
        let market = async || {
            let market = resting(Side::Buy, Exec::Market, Tif::Day, EquitySession::Regular);
            let placed = sim.place_order("tok", &market).await.unwrap();
            sim.order_status("tok", &placed.order_id).await.unwrap()
        };
        let bare = market().await;
        assert_eq!(bare.state, "confirmed", "{bare:?}");
        assert_eq!(bare.why, None, "no live bars is not a delayed price");
        marks
            .bars
            .delayed
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let limit = resting(
            Side::Buy,
            Exec::Limit(Decimal::from(99)),
            Tif::Day,
            EquitySession::Regular,
        );
        let placed = sim.place_order("tok", &limit).await.expect("a limit rests");
        let asked = async |at: &str, ask: i64| {
            quote(&vc, &marks.bars, at, ask - 1, ask);
            sim.order_status("tok", &placed.order_id).await.unwrap()
        };
        assert_eq!(asked("2026-07-06T14:30:01Z", 100).await.state, "confirmed");
        let bare = sim.order_status("tok", &bare.order_id).await.unwrap();
        assert_eq!(execution(&bare).0, Decimal::from(100), "{bare:?}");
        assert_eq!(
            bare.why.as_deref(),
            Some("filled at alpaca's ask of 2026-07-06T14:30:01Z, delayed")
        );
        let snap = asked("2026-07-06T14:30:02Z", 99).await;
        assert_eq!(
            execution(&snap),
            (
                Decimal::from(99),
                "2026-07-06T14:30:02Z".to_string(),
                format!("{}-live-exec", placed.order_id)
            )
        );
        assert_eq!(
            snap.why.as_deref(),
            Some("filled at alpaca's ask of 2026-07-06T14:30:02Z, delayed")
        );
        let again = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(again.why, snap.why, "a re-read says the same");

        marks
            .bars
            .delayed
            .store(false, std::sync::atomic::Ordering::Relaxed);
        quote(&vc, &marks.bars, "2026-07-06T14:30:03Z", 98, 99);
        let snap = market().await;
        assert_eq!(
            snap.why.as_deref(),
            Some("filled at alpaca's ask of 2026-07-06T14:30:03Z")
        );

        let unquoted = Arc::new(LiveMarks {
            unquoted: Some("no linked provider streams equity quotes".into()),
            ..LiveMarks::default()
        });
        let sim = SimBroker::with_marks(Clock::Virtual(vc), unquoted);
        let refused = sim.place_order("tok", &limit).await.expect_err("refused");
        assert!(
            refused.to_string().contains(
                "a resting equity order without a quote stream \
                 (no linked provider streams equity quotes)"
            ),
            "{refused}"
        );
        sim.place_order(
            "tok",
            &resting_future(Side::Buy, super::Exec::Limit(Decimal::from(99)), Tif::Gtc),
        )
        .await
        .expect("a future limit places");
    }

    /// A forming bar fills a resting future at the limit before it closes; one
    /// above the limit rests it, and a later update of the same minute that
    /// trades through fills it.
    #[tokio::test]
    async fn a_forming_bar_fills_a_resting_future_and_its_minute_is_judged_again() {
        let limit = super::Exec::Limit(Decimal::from(99));
        let (sim, marks) = live_sim("2026-07-06T23:00:30Z");
        let placed = sim
            .place_order("tok", &resting_future(Side::Buy, limit.clone(), Tif::Gtc))
            .await
            .expect("placed");
        marks.form("2026-07-06T23:01:00Z", [100, 101, 98, 100]);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(99));

        let (sim, marks) = live_sim("2026-07-06T23:00:30Z");
        let placed = sim
            .place_order("tok", &resting_future(Side::Buy, limit, Tif::Gtc))
            .await
            .expect("placed");
        marks.form("2026-07-06T23:01:00Z", [100, 101, 100, 100]);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed", "above the limit it rests");
        marks.form("2026-07-06T23:01:00Z", [100, 101, 98, 99]);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(99));
    }

    /// A future Day order works to 17:00 ET, not to the equity close.
    #[tokio::test]
    async fn a_future_day_order_expires_at_the_cme_close() {
        let (sim, vc, _marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = sim
            .place_order(
                "tok",
                &resting_future(Side::Buy, super::Exec::Limit(Decimal::from(50)), Tif::Day),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T20:59:59Z"));
        assert_eq!(state(&sim, &placed.order_id).await, "confirmed");
        vc.set(ts("2026-07-06T21:00:00Z"));
        assert_eq!(state(&sim, &placed.order_id).await, "expired");
    }

    fn crypto(exec: super::Exec, tif: Tif, qty: Decimal, notional: Option<Decimal>) -> OrderIntent {
        OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC/USD".into(),
                },
                side: Side::Buy,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market)
        }
    }

    fn call(exec: super::Exec) -> OrderIntent {
        OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Option {
                    root: "SPY".into(),
                    expiry: jiff::civil::date(2026, 7, 17),
                    strike: Decimal::from(500),
                    right: taji_brokerage::intent::OptionRight::Call,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            },
            ..tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market)
        }
    }

    /// An option past its expiry is refused for that cause, before any
    /// question of its source.
    #[tokio::test]
    async fn an_expired_option_is_refused_as_expired() {
        let (sim, _vc) = sim_with_clock_at("2026-07-20T14:00:00Z");
        let err = sim
            .place_order("tok", &call(super::Exec::Limit(Decimal::ONE)))
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            BrokerageError::OrderRejected("sim: SPY260717C00500000 expired on 2026-07-17".into())
                .to_string()
        );
    }

    /// The sim has no fill rule for a vol order and says so by name.
    #[tokio::test]
    async fn a_vol_order_is_unsent_by_name() {
        let (sim, _vc) = sim_with_clock_at("2026-07-06T14:00:00Z");
        let err = sim
            .place_order(
                "tok",
                &call(super::Exec::Vol {
                    volatility: Decimal::new(25, 2),
                    per: taji_brokerage::VolPer::Annual,
                    continuous: false,
                    reference: taji_brokerage::VolReference::NbboAverage,
                    stock_range: None,
                    hedge: None,
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            BrokerageError::unsent("taji_sim", "vol").to_string()
        );
    }

    /// A crypto limit rests through a bar that does not reach it and fills off
    /// the one that does, on a Saturday; a notional market order is sized at
    /// place.
    #[tokio::test]
    async fn a_crypto_limit_fills_off_the_bar_that_trades_through_it() {
        let d = Decimal::from;
        let (sim, _vc, marks) = marked_sim("2026-07-04T07:00:00Z");
        let placed = sim
            .place_order(
                "tok",
                &crypto(super::Exec::Limit(d(99)), Tif::Gtc, Decimal::ONE, None),
            )
            .await
            .unwrap();
        marks.set("BTC/USD", "2026-07-04T07:00:00Z", [100, 100, 100, 100]);
        assert_eq!(state(&sim, &placed.order_id).await, "confirmed");
        marks.set("BTC/USD", "2026-07-04T07:01:00Z", [100, 101, 98, 100]);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            execution(&snap),
            (
                d(99),
                "2026-07-04T07:02:00Z".to_string(),
                format!("{}-bar-exec", placed.order_id)
            )
        );
        marks.quote_at("BTC/USD", "2026-07-04T07:00:00Z", d(99), d(101));
        let dollars = sim
            .place_order(
                "tok",
                &crypto(super::Exec::Market, Tif::Ioc, Decimal::ZERO, Some(d(50))),
            )
            .await
            .unwrap();
        let snap = sim.order_status("tok", &dollars.order_id).await.unwrap();
        assert_eq!(only_leg(&snap).executions[0].quantity, Decimal::new(5, 1));
    }

    /// A spot pair never goes short: a crypto sell past what the account
    /// holds, less what its working sells already offer, is refused at
    /// place, from flat too, and nothing moves the book.
    #[tokio::test]
    async fn a_crypto_sell_past_the_holding_is_refused() {
        let d = Decimal::from;
        let (sim, _vc, marks) = marked_sim("2026-07-04T07:00:00Z");
        marks.quote_at("BTC/USD", "2026-07-04T07:00:00Z", d(99), d(101));
        let sell_at = |exec, qty| {
            let mut intent = crypto(exec, Tif::Gtc, qty, None);
            if let OrderKind::Order { side, .. } = &mut intent.kind {
                *side = Side::Sell;
            }
            intent
        };
        let sell = |qty| sell_at(super::Exec::Market, qty);
        let refused = sim.place_order("tok", &sell(Decimal::ONE)).await;
        assert_eq!(
            refused.unwrap_err().to_string(),
            BrokerageError::OrderRejected(
                "sim: a sell of 1 BTC/USD is past the 0 free to sell: a spot pair sells only \
                 what it holds"
                    .into()
            )
            .to_string()
        );
        let bought = sim
            .place_order(
                "tok",
                &crypto(super::Exec::Market, Tif::Gtc, Decimal::ONE, None),
            )
            .await
            .unwrap();
        assert_eq!(state(&sim, &bought.order_id).await, "filled");
        let offered = sim
            .place_order("tok", &sell_at(super::Exec::Limit(d(150)), Decimal::ONE))
            .await
            .unwrap();
        assert_eq!(state(&sim, &offered.order_id).await, "confirmed");
        assert!(sim.place_order("tok", &sell(Decimal::ONE)).await.is_err());
        sim.cancel_order("tok", &offered.order_id).await.unwrap();
        assert!(sim.place_order("tok", &sell(d(2))).await.is_err());
        let sold = sim.place_order("tok", &sell(Decimal::ONE)).await.unwrap();
        assert_eq!(state(&sim, &sold.order_id).await, "filled");
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());
    }

    /// What a venue refuses the sim refuses: a contract cut in half, a price
    /// off its tick, and a stop already through the market.
    #[tokio::test]
    async fn the_sim_refuses_what_a_venue_refuses() {
        let d = Decimal::from;
        let refused = |placed: Result<OrderSnapshot, BrokerageError>| match placed {
            Err(BrokerageError::OrderRejected(why)) => why,
            other => panic!("expected a refusal, got {other:?}"),
        };
        let sim = SimBroker::new();
        let half = tests_support::future_intent(Side::Buy, Decimal::new(5, 1));
        assert_eq!(
            refused(sim.place_order("tok", &half).await),
            "sim: qty 0.5 is off the step of 1"
        );
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let spy = |side, exec| tests_support::equity_intent("SPY", side, Decimal::ONE, exec);
        let sub_penny = spy(Side::Buy, Exec::Limit(Decimal::new(100_123, 3)));
        assert_eq!(
            refused(sim.place_order("tok", &sub_penny).await),
            "sim: 100.123 is off the tick of 0.01"
        );
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 101);
        assert_eq!(
            refused(
                sim.place_order("tok", &spy(Side::Buy, Exec::Stop(d(99))))
                    .await
            ),
            "sim: a buy stop at 99 is under the ask 101"
        );
        let stop_limit = Exec::StopLimit {
            stop: d(102),
            limit: d(101),
        };
        assert_eq!(
            refused(sim.place_order("tok", &spy(Side::Sell, stop_limit)).await),
            "sim: a sell stop at 102 is over the bid 100"
        );
        assert!(
            sim.place_order("tok", &spy(Side::Buy, Exec::Stop(d(105))))
                .await
                .is_ok()
        );
    }

    /// A resting crypto order fills off live 1m bars: with none it is
    /// refused, as an option's is, never left working with no price to fill.
    #[tokio::test]
    async fn a_resting_crypto_order_without_live_bars_is_refused() {
        let vc = Arc::new(VirtualClock::new(ts("2026-07-04T07:00:00Z")));
        let marks = Arc::new(LiveMarks {
            barless: Some("no linked provider streams crypto bars".into()),
            ..LiveMarks::default()
        });
        let sim = SimBroker::with_marks(Clock::Virtual(vc), marks);
        let limit = crypto(
            super::Exec::Limit(Decimal::from(70_000)),
            Tif::Gtc,
            Decimal::ONE,
            None,
        );
        assert_eq!(
            sim.place_order("tok", &limit)
                .await
                .unwrap_err()
                .to_string(),
            BrokerageError::unsent(
                "taji_sim",
                "a resting crypto order without a live source \
                 (no linked provider streams crypto bars)"
            )
            .to_string()
        );
    }

    /// A notional order at a zero ref price is refused, never a division by
    /// zero.
    #[tokio::test]
    async fn a_notional_order_at_a_zero_ref_price_is_refused() {
        let (sim, _vc, _marks) = marked_sim("2026-07-04T07:00:00Z");
        let mut intent = crypto(
            super::Exec::Market,
            Tif::Gtc,
            Decimal::ZERO,
            Some(Decimal::from(50)),
        );
        intent.ref_price = Decimal::ZERO;
        let placed = sim.place_order("tok", &intent).await;
        assert!(
            matches!(placed, Err(BrokerageError::OrderRejected(_))),
            "{placed:?}"
        );
    }

    /// An option limit rests on its OCC symbol: bars of the underlying never
    /// fill it, so without the contract's own marks it expires unfilled; with
    /// them it fills as any resting order does.
    #[tokio::test]
    async fn an_option_limit_fills_only_off_its_own_contracts_bars() {
        let d = Decimal::from;
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let unmarked = sim
            .place_order("tok", &call(super::Exec::Limit(d(2))))
            .await
            .unwrap();
        marks.set("SPY", "2026-07-06T14:30:00Z", [1, 1, 1, 1]);
        assert_eq!(state(&sim, &unmarked.order_id).await, "confirmed");
        vc.set(ts("2026-07-06T20:00:00Z"));
        assert_eq!(state(&sim, &unmarked.order_id).await, "expired");

        let (sim, _vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let marked = sim
            .place_order("tok", &call(super::Exec::Limit(d(2))))
            .await
            .unwrap();
        marks.set("SPY260717C00500000", "2026-07-06T14:30:00Z", [3, 3, 1, 2]);
        let snap = sim.order_status("tok", &marked.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, d(2));
        assert_eq!(only_leg(&snap).instrument_id, "SPY260717C00500000");
    }

    /// A buy StopLimit triggers on an ask at its stop and fills there at its
    /// limit or better; triggered by an ask past its limit, it rests and fills
    /// at the limit when a later ask comes back to it.
    #[tokio::test]
    async fn a_stop_limit_triggers_on_its_side_and_fills_inside_its_limit() {
        let d = Decimal::from;
        let exec = Exec::StopLimit {
            stop: d(101),
            limit: d(102),
        };
        let place = async |sim: &SimBroker| {
            sim.place_order(
                "tok",
                &resting(Side::Buy, exec.clone(), Tif::Day, EquitySession::Regular),
            )
            .await
            .unwrap()
        };

        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = place(&sim).await;
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 100, 101);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, d(101), "the ask at the stop");

        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = place(&sim).await;
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 104, 105);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed", "triggered over its limit");
        quote(&vc, &marks, "2026-07-06T14:30:02Z", 100, 100);
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            execution(&snap).0,
            d(100),
            "the limit rule alone, triggered"
        );
    }

    /// A pre-market quote or print fills an extended-hours order and not an
    /// RTH one.
    #[tokio::test]
    async fn an_extended_hours_quote_fills_only_an_extended_order() {
        // 07:00 ET.
        let (sim, vc, marks) = marked_sim("2026-07-06T11:00:00Z");
        let limit = Exec::Limit(Decimal::from(99));
        let rth = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit.clone(), Tif::Day, EquitySession::Regular),
            )
            .await
            .unwrap();
        let ext = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit, Tif::Day, EquitySession::Extended),
            )
            .await
            .unwrap();
        quote(&vc, &marks, "2026-07-06T11:05:00Z", 98, 98);
        marks.print_at("SPY", "2026-07-06T11:05:00Z", Decimal::from(98));
        let snap = sim.order_status("tok", &rth.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed", "07:05 ET is outside RTH");
        let snap = sim.order_status("tok", &ext.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(98));
    }

    /// A `24h` limit fills on a 22:00 ET quote or print, where an extended
    /// one does not.
    #[tokio::test]
    async fn a_24h_limit_fills_at_night() {
        // Sunday 21:00 ET, Monday 2026-07-06's night.
        let (sim, vc, marks) = marked_sim("2026-07-06T01:00:00Z");
        let limit = Exec::Limit(Decimal::from(99));
        let ext = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit.clone(), Tif::Day, EquitySession::Extended),
            )
            .await
            .unwrap();
        let h24 = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit, Tif::Day, EquitySession::H24),
            )
            .await
            .unwrap();
        quote(&vc, &marks, "2026-07-06T02:00:00Z", 98, 98);
        marks.print_at("SPY", "2026-07-06T02:00:00Z", Decimal::from(98));
        let snap = sim.order_status("tok", &ext.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed", "22:00 ET is outside extended");
        let snap = sim.order_status("tok", &h24.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(98));
    }

    /// `24h` runs Sunday 20:00 to Friday 20:00 ET, the night the next day's,
    /// stops where that day is closed and at a half day's 17:00 ET.
    #[test]
    fn the_24h_week_runs_sunday_to_friday_night() {
        for (at, open) in [
            ("2026-07-05T23:59:00Z", false), // Sunday 19:59
            ("2026-07-06T00:00:00Z", true),  // Sunday 20:00
            ("2026-07-06T07:59:00Z", true),  // Monday 03:59
            ("2026-07-06T15:00:00Z", true),  // Monday 11:00
            ("2026-07-10T23:59:00Z", true),  // Friday 19:59
            ("2026-07-11T00:00:00Z", false), // Friday 20:00
            ("2026-07-11T16:00:00Z", false), // Saturday
            ("2026-07-03T02:00:00Z", false), // Thursday 22:00, July 3 closed
            ("2024-11-29T21:59:00Z", true),  // half day 16:59
            ("2024-11-29T23:00:00Z", false), // half day 18:00
        ] {
            assert_eq!(in_session(ts(at), EquitySession::H24), open, "{at}");
        }
    }

    /// An unfilled Day order expires at the close and is no longer cancelable;
    /// a Gtc beside it works on.
    #[tokio::test]
    async fn a_day_order_expires_at_the_close() {
        let (sim, vc, _marks) = marked_sim("2026-07-06T14:30:00Z");
        let limit = Exec::Limit(Decimal::from(50));
        let day = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit.clone(), Tif::Day, EquitySession::Regular),
            )
            .await
            .unwrap();
        let gtc = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit, Tif::Gtc, EquitySession::Regular),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T19:59:59Z"));
        let snap = sim.order_status("tok", &day.order_id).await.unwrap();
        assert_eq!((snap.state.as_str(), snap.cancelable), ("confirmed", true));
        vc.set(ts("2026-07-06T20:00:00Z"));
        let snap = sim.order_status("tok", &day.order_id).await.unwrap();
        assert_eq!((snap.state.as_str(), snap.cancelable), ("expired", false));
        let snap = sim.order_status("tok", &gtc.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed");
    }

    /// A Gtd through a date the market does not trade is refused at place; a
    /// Gtd order expires at its date's close.
    #[tokio::test]
    async fn gtd_is_refused_off_a_session_day_and_expires_at_its_close() {
        let (sim, vc, _marks) = marked_sim("2026-07-06T14:30:00Z");
        let limit = Exec::Limit(Decimal::from(50));
        // 2026-07-11 is a Saturday.
        let saturday = Tif::Gtd(taji_brokerage::GoodTill::Date(jiff::civil::date(
            2026, 7, 11,
        )));
        let refused = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit.clone(), saturday, EquitySession::Regular),
            )
            .await;
        assert!(
            matches!(refused, Err(BrokerageError::OrderRejected(_))),
            "{refused:?}"
        );
        let tuesday = Tif::Gtd(taji_brokerage::GoodTill::Date(jiff::civil::date(
            2026, 7, 7,
        )));
        let gtd = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit, tuesday, EquitySession::Regular),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T20:00:00Z"));
        let snap = sim.order_status("tok", &gtd.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed", "works through Monday's close");
        vc.set(ts("2026-07-07T20:00:00Z"));
        let snap = sim.order_status("tok", &gtd.order_id).await.unwrap();
        assert_eq!(snap.state, "expired");
    }

    #[tokio::test]
    async fn gtd_at_an_instant_expires_at_it() {
        let (sim, vc, _marks) = marked_sim("2026-07-06T14:30:00Z");
        let at = Tif::Gtd(taji_brokerage::GoodTill::At(ts("2026-07-06T16:00:00Z")));
        let limit = Exec::Limit(Decimal::from(50));
        let gtd = sim
            .place_order(
                "tok",
                &resting(Side::Buy, limit, at, EquitySession::Regular),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T15:59:00Z"));
        let snap = sim.order_status("tok", &gtd.order_id).await.unwrap();
        assert_eq!(snap.state, "confirmed");
        vc.set(ts("2026-07-06T16:00:00Z"));
        let snap = sim.order_status("tok", &gtd.order_id).await.unwrap();
        assert_eq!(snap.state, "expired");
    }

    /// A Market fill on the marked sim carries the placing instant.
    #[tokio::test]
    async fn a_market_fill_on_the_marked_sim_carries_the_placing_instant() {
        let (sim, vc, marks) = marked_sim("2026-07-06T15:07:00Z");
        quote(&vc, &marks, "2026-07-06T15:07:00Z", 100, 100);
        let placed = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market),
            )
            .await
            .unwrap();
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).1, "2026-07-06T15:07:00Z");
    }

    /// A trailing stop follows the extreme across quotes and trades when its
    /// side reaches the stop that extreme sets: by dollars on a sell, by
    /// percent on a buy.
    #[tokio::test]
    async fn a_trailing_stop_follows_the_extreme_then_fills() {
        let d = Decimal::from;
        for (side, trail, prices, price) in [
            // Bids 101 -> 105 raise the stop to 103; the third reaches it.
            (Side::Sell, Trail::Amount(d(2)), [101, 105, 103], d(103)),
            // Asks 100 -> 90 lower the stop to 99; the third is past it.
            (Side::Buy, Trail::Percent(d(10)), [100, 90, 100], d(100)),
        ] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let placed = sim
                .place_order(
                    "tok",
                    &resting(
                        side,
                        Exec::TrailingStop(trail),
                        Tif::Day,
                        EquitySession::Regular,
                    ),
                )
                .await
                .unwrap();
            for (i, px) in prices.into_iter().enumerate() {
                quote(
                    &vc,
                    &marks,
                    &format!("2026-07-06T14:30:0{}Z", i + 1),
                    px,
                    px,
                );
                let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
                // A re-read of the same quote answers as the first read did.
                let again = sim.order_status("tok", &placed.order_id).await.unwrap();
                assert_eq!(snap, again, "{trail:?} quote {i}");
                if i < 2 {
                    assert_eq!(snap.state, "confirmed", "{trail:?} quote {i}");
                } else {
                    assert_eq!(execution(&snap).0, price, "{trail:?}");
                }
            }
        }
    }

    /// A limit on the cross fills at the cross price where it admits it, and
    /// expires unfilled where it does not.
    #[tokio::test]
    async fn loo_and_loc_fill_at_the_cross_only_inside_their_limit() {
        let d = Decimal::from;
        // 15:48 ET: the close's cutoff is still open. `ref_price` is 100.
        let (sim, vc, _marks) = marked_sim("2026-07-06T19:48:00Z");
        let inside = sim
            .place_order(
                "tok",
                &resting(
                    Side::Buy,
                    Exec::Loc(d(101)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        let outside = sim
            .place_order(
                "tok",
                &resting(
                    Side::Sell,
                    Exec::Loc(d(101)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T20:00:00Z"));
        let snap = sim.order_status("tok", &inside.order_id).await.unwrap();
        assert_eq!(
            execution(&snap),
            (
                d(100),
                "2026-07-06T20:00:00Z".into(),
                format!("{}-auc-exec", inside.order_id)
            )
        );
        let snap = sim.order_status("tok", &outside.order_id).await.unwrap();
        assert_eq!((snap.state.as_str(), snap.cancelable), ("expired", false));

        // The open's auction, placed that evening.
        vc.set(ts("2026-07-06T23:30:00Z"));
        let loo = sim
            .place_order(
                "tok",
                &resting(
                    Side::Sell,
                    Exec::Loo(d(99)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-07T13:30:00Z"));
        let snap = sim.order_status("tok", &loo.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, d(100));
    }

    /// Ioc and Fok take the first quote they could trade on, or cancel there;
    /// a Market Ioc fills as a Market does.
    #[tokio::test]
    async fn ioc_and_fok_fill_on_the_first_quote_or_cancel() {
        let d = Decimal::from;
        for (tif, [bid, ask], filled) in [
            (Tif::Ioc, [98, 99], true),
            (Tif::Ioc, [100, 100], false),
            (Tif::Fok, [98, 99], true),
            (Tif::Fok, [100, 100], false),
        ] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let placed = sim
                .place_order(
                    "tok",
                    &resting(Side::Buy, Exec::Limit(d(99)), tif, EquitySession::Regular),
                )
                .await
                .unwrap();
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(snap.state, "confirmed", "no quote yet: {tif:?}");
            quote(&vc, &marks, "2026-07-06T14:30:01Z", bid, ask);
            let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
            if filled {
                assert_eq!(execution(&snap).0, d(99), "{tif:?}");
            } else {
                assert_eq!((snap.state.as_str(), snap.cancelable), ("canceled", false));
                // A later quote that would have filled it finds it canceled.
                quote(&vc, &marks, "2026-07-06T14:30:02Z", 90, 90);
                let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
                assert_eq!(snap.state, "canceled", "{tif:?}");
            }
        }
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let placed = sim
            .place_order(
                "tok",
                &resting(Side::Buy, Exec::Market, Tif::Ioc, EquitySession::Regular),
            )
            .await
            .unwrap();
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(execution(&snap).0, d(100));
    }

    /// Dollars become shares at place, truncated to six places; a sell to open
    /// from flat fills and leaves the book short.
    #[tokio::test]
    async fn a_notional_order_and_a_sell_to_open_fill() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        marks.quote_at(
            "QQQ",
            "2026-07-06T14:30:00Z",
            Decimal::from(100),
            Decimal::from(100),
        );
        let mut dollars =
            tests_support::equity_intent("SPY", Side::Buy, Decimal::ZERO, Exec::Market);
        let mut short = tests_support::equity_intent("QQQ", Side::Sell, Decimal::TWO, Exec::Market);
        if let (OrderKind::Order { notional, .. }, OrderKind::Order { effect, .. }) =
            (&mut dollars.kind, &mut short.kind)
        {
            // $10 at 100.00 is 0.1 share; $33.3333333 is 0.333333.
            *notional = Some(Decimal::new(333_333_333, 7));
            *effect = Some(PositionIntentEffect::Open);
        }
        let placed = sim.place_order("tok", &dollars).await.unwrap();
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        let exec = &only_leg(&snap).executions[0];
        assert_eq!(exec.quantity, Decimal::new(333_333, 6));
        let placed = sim.place_order("tok", &short).await.unwrap();
        let snap = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(snap.state, "filled");
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        let qqq = held.iter().find(|p| p.instrument_id == "QQQ").unwrap();
        assert_eq!(qqq.side_quantity, -Decimal::TWO);
    }

    fn pair(take: i64, stop: i64) -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::from(take)),
            stop: Stop {
                price: Decimal::from(stop),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    /// One share of SPY on `side` behind `entry` (`None` an OCO), exiting at `exit`.
    fn spy(side: Side, entry: Option<Exec>, exit: Tranche) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side,
            qty: Decimal::ONE,
            entry,
            exits: vec![exit],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// A group of one share of SPY at `ref_price` 100.
    fn group(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            kind,
            ..tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market)
        }
    }

    fn bracket(entry: Exec) -> OrderIntent {
        group(spy(Side::Buy, Some(entry), pair(105, 95)))
    }

    async fn state(sim: &SimBroker, order_id: &str) -> String {
        sim.order_status("tok", order_id).await.unwrap().state
    }

    async fn held(sim: &SimBroker) -> Decimal {
        sim.positions("tok", "5RH00000")
            .await
            .unwrap()
            .iter()
            .find(|p| p.instrument_id == "SPY")
            .map_or(Decimal::ZERO, |p| p.side_quantity)
    }

    /// A bracket's entry fill mints its two exits, which the venue lists under
    /// the parent alone; the take-profit's fill cancels the stop, and the
    /// stop's the take-profit.
    #[tokio::test]
    async fn a_bracket_mints_its_exits_on_the_entry_fill_and_one_exit_cancels_the_other() {
        for ([bid, ask], filled, canceled, px) in [
            ([105, 106], "sim-ord-2", "sim-ord-3", 105),
            ([95, 96], "sim-ord-3", "sim-ord-2", 95),
        ] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let parent = sim
                .place_order("tok", &bracket(Exec::Limit(Decimal::from(99))))
                .await
                .unwrap();
            assert_eq!(parent.order_id, "sim-ord-1");
            quote(&vc, &marks, "2026-07-06T14:30:01Z", 98, 99);
            let snap = sim.order_status("tok", &parent.order_id).await.unwrap();
            assert_eq!(execution(&snap).0, Decimal::from(99));
            assert_eq!(held(&sim).await, Decimal::ONE);
            // The exits work from after the entry's quote, not on it.
            assert_eq!(state(&sim, "sim-ord-2").await, "confirmed");
            assert_eq!(state(&sim, "sim-ord-3").await, "confirmed");
            let listed = sim
                .orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
                .await
                .unwrap();
            assert_eq!(
                listed
                    .iter()
                    .map(|o| o.order_id.as_str())
                    .collect::<Vec<_>>(),
                ["sim-ord-1"]
            );

            quote(&vc, &marks, "2026-07-06T14:30:02Z", bid, ask);
            // Reading the parent reads its group.
            assert_eq!(state(&sim, &parent.order_id).await, "filled");
            let snap = sim.order_status("tok", filled).await.unwrap();
            assert_eq!(execution(&snap).0, Decimal::from(px), "{filled}");
            assert_eq!(only_leg(&snap).side, Side::Sell);
            let snap = sim.order_status("tok", canceled).await.unwrap();
            assert_eq!((snap.state.as_str(), snap.cancelable), ("canceled", false));
            assert_eq!(held(&sim).await, Decimal::ZERO, "flat after the exit");
        }
    }

    /// A buy stop bracket on a flat book rests below its stop; a print
    /// through the stop fills the entry and arms both exits, and a print
    /// through the take fills it and cancels the stop.
    #[tokio::test]
    async fn a_stop_entry_bracket_arms_its_exits_at_the_stop() {
        for entry in [
            Exec::Stop(Decimal::from(101)),
            Exec::StopLimit {
                stop: Decimal::from(101),
                limit: Decimal::from(102),
            },
        ] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let print = |at: &str, px: i64| {
                vc.set(ts(at));
                marks.print_at("SPY", at, Decimal::from(px));
            };
            let parent = sim
                .place_order("tok", &bracket(entry.clone()))
                .await
                .unwrap();
            print("2026-07-06T14:30:01Z", 100);
            assert_eq!(
                state(&sim, &parent.order_id).await,
                "confirmed",
                "{entry:?}"
            );
            assert_eq!(held(&sim).await, Decimal::ZERO);

            print("2026-07-06T14:30:02Z", 101);
            let snap = sim.order_status("tok", &parent.order_id).await.unwrap();
            assert_eq!(execution(&snap).0, Decimal::from(101), "{entry:?}");
            assert_eq!(held(&sim).await, Decimal::ONE);
            assert_eq!(state(&sim, "sim-ord-2").await, "confirmed");
            assert_eq!(state(&sim, "sim-ord-3").await, "confirmed");

            print("2026-07-06T14:30:03Z", 105);
            assert_eq!(state(&sim, &parent.order_id).await, "filled");
            let snap = sim.order_status("tok", "sim-ord-2").await.unwrap();
            assert_eq!(execution(&snap).0, Decimal::from(105), "{entry:?}");
            assert_eq!(state(&sim, "sim-ord-3").await, "canceled");
            assert_eq!(held(&sim).await, Decimal::ZERO, "flat after the take");
        }
    }

    /// The parent's snapshot carries a filled exit's execution, as a venue's
    /// nested read does, so reconcile journals it under the group's intent.
    #[tokio::test]
    async fn a_brackets_parent_carries_its_filled_exits_execution() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let parent = sim
            .place_order("tok", &bracket(Exec::Limit(Decimal::from(99))))
            .await
            .unwrap();
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 98, 99);
        sim.order_status("tok", &parent.order_id).await.unwrap();
        quote(&vc, &marks, "2026-07-06T14:30:02Z", 95, 96);
        let snap = sim.order_status("tok", &parent.order_id).await.unwrap();
        let [entry, _take, exit] = snap.legs.as_slice() else {
            panic!("the entry, the take and the filled stop: {:?}", snap.legs)
        };
        assert_eq!(entry.side, Side::Buy);
        assert_eq!(exit.side, Side::Sell);
        let [ex] = exit.executions.as_slice() else {
            panic!("one execution: {:?}", exit.executions)
        };
        assert_eq!(ex.execution_id.as_deref(), Some("sim-ord-3-live-exec"));
        assert_eq!((ex.price, ex.quantity), (Decimal::from(95), Decimal::ONE));
        let listed = sim
            .orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
            .await
            .unwrap();
        assert_eq!(listed.len(), 1, "parents only");
        assert_eq!(listed[0].legs.len(), 3, "the listing reads the group too");
    }

    /// Every member of a group is a named leg of its parent's snapshot,
    /// executions or none: a resting stop works, a filled one carries its
    /// execution, and its fill cancels the take.
    #[tokio::test]
    async fn a_brackets_parent_names_every_member_and_its_state() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let parent = sim
            .place_order("tok", &bracket(Exec::Limit(Decimal::from(99))))
            .await
            .unwrap();
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 98, 99);
        let snap = sim.order_status("tok", &parent.order_id).await.unwrap();
        let [entry, take, stop] = snap.legs.as_slice() else {
            panic!("the entry and both exits: {:?}", snap.legs)
        };
        assert_eq!(
            (entry.role, entry.order_id.as_deref()),
            (Some(super::LegRole::Entry), None)
        );
        assert_eq!(entry.executions.len(), 1);
        assert_eq!(take.role, Some(super::LegRole::Take));
        assert_eq!(stop.role, Some(super::LegRole::Stop));
        assert!(stop.order_id.is_some() && stop.order_id != take.order_id);
        assert!(stop.executions.is_empty(), "{stop:?}");
        assert!(
            !matches!(stop.state.as_deref(), Some("filled" | "canceled") | None),
            "a resting stop works: {stop:?}"
        );

        quote(&vc, &marks, "2026-07-06T14:30:02Z", 95, 96);
        let snap = sim.order_status("tok", &parent.order_id).await.unwrap();
        let [_, take, stop] = snap.legs.as_slice() else {
            panic!("the entry and both exits: {:?}", snap.legs)
        };
        assert_eq!(stop.state.as_deref(), Some("filled"));
        assert_eq!(stop.executions.len(), 1);
        assert_eq!(take.state.as_deref(), Some("canceled"));
        assert!(take.executions.is_empty());
    }

    /// A MultiBracket fans out as one bracket per tranche under one ack, and
    /// reads back as one parent: each member's legs carry its tranche, the
    /// parent's state is derived from the members', a tranche's leg reprices
    /// on its own member, and a cancel takes every member.
    #[tokio::test]
    async fn a_multibracket_is_one_parent_over_a_bracket_per_tranche() {
        use taji_brokerage::amend::ReplaceRequest;
        use taji_brokerage::execution::fan_out;

        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let tranches = vec![pair(105, 95), pair(108, 94), pair(110, 93)];
        let mut kind = spy(
            Side::Buy,
            Some(Exec::Limit(Decimal::from(99))),
            pair(105, 95),
        );
        if let OrderKind::Order { qty, exits, .. } = &mut kind {
            *qty = Decimal::from(3);
            exits.clone_from(&tranches);
        }
        let intent = group(kind);
        let ack = sim
            .place_order("tok", &intent)
            .await
            .expect("the sim fans out");
        let members = fan_out::members(&ack.order_id).expect("a fanned-out parent");
        assert_eq!(members.len(), 3, "{ack:?}");
        assert_eq!(ack.ref_id, sim.expected_ref(&intent));
        let once = sim
            .orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
            .await
            .unwrap();
        assert_eq!(
            once.iter().map(|o| o.order_id.as_str()).collect::<Vec<_>>(),
            [ack.order_id.as_str()],
            "one parent, no member listed alone"
        );

        quote(&vc, &marks, "2026-07-06T14:30:01Z", 98, 99);
        let snap = sim.order_status("tok", &ack.order_id).await.unwrap();
        assert_eq!(snap.state, "filled", "every entry filled: {snap:?}");
        let by_role = |snap: &OrderSnapshot, role| {
            snap.legs
                .iter()
                .filter(|l| l.role == Some(role))
                .map(|l| l.tranche)
                .collect::<Vec<_>>()
        };
        let all = vec![Some(0), Some(1), Some(2)];
        assert_eq!(by_role(&snap, super::LegRole::Entry), all);
        assert_eq!(by_role(&snap, super::LegRole::Take), all);
        assert_eq!(by_role(&snap, super::LegRole::Stop), all);
        assert_eq!(
            snap.legs
                .iter()
                .filter(|l| !l.executions.is_empty())
                .count(),
            3,
            "one execution per member's entry"
        );
        assert_eq!(crate::reconcile::terminal_of(&snap), None, "the exits work");

        let moved = ReplaceRequest {
            tranche: Some(1),
            ..ReplaceRequest::new(Some(Leg::Stop), None, Some(Decimal::from(96))).unwrap()
        };
        let replaced = sim
            .replace_order("tok", &ack.order_id, &moved)
            .await
            .expect("the member's stop moves");
        let snap = sim.order_status("tok", &ack.order_id).await.unwrap();
        let stop = snap
            .legs
            .iter()
            .find(|l| l.order_id.as_deref() == Some(replaced.new_order_id.as_str()))
            .expect("the replacement stays in its member");
        assert_eq!(
            (stop.role, stop.tranche),
            (Some(super::LegRole::Stop), Some(1))
        );
        let whole = ReplaceRequest::new(None, Some(Decimal::from(98)), None).unwrap();
        assert!(
            matches!(
                sim.replace_order("tok", &ack.order_id, &whole).await,
                Err(BrokerageError::NotInPlace(_))
            ),
            "a fanned-out entry does not reprice"
        );

        quote(&vc, &marks, "2026-07-06T14:30:02Z", 105, 106);
        let snap = sim.order_status("tok", &ack.order_id).await.unwrap();
        let take = |i| {
            snap.legs
                .iter()
                .find(|l| l.role == Some(super::LegRole::Take) && l.tranche == Some(i))
                .unwrap()
        };
        assert_eq!(take(0).executions.len(), 1, "tranche 0's take filled");
        assert!(take(1).executions.is_empty() && take(2).executions.is_empty());
        assert_eq!(
            crate::reconcile::terminal_of(&snap),
            None,
            "two tranches work"
        );
        assert_eq!(held(&sim).await, Decimal::TWO);

        sim.cancel_order("tok", &ack.order_id).await.unwrap();
        let snap = sim.order_status("tok", &ack.order_id).await.unwrap();
        assert!(
            snap.legs
                .iter()
                .filter_map(|l| l.state.as_deref())
                .all(|s| matches!(s, "filled" | "canceled")),
            "no member works: {snap:?}"
        );
        assert_eq!(
            crate::reconcile::terminal_of(&snap),
            Some(crate::event::TerminalState::Filled)
        );
    }

    /// A replaced take-profit stays in its group: the stop's fill cancels the
    /// replacement, and reading the parent reads it.
    #[tokio::test]
    async fn a_replaced_child_stays_in_its_group() {
        use taji_brokerage::amend::ReplaceRequest;

        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let parent = sim
            .place_order("tok", &bracket(Exec::Market))
            .await
            .unwrap();
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        let ack = sim
            .replace_order(
                "tok",
                "sim-ord-2",
                &ReplaceRequest::new(None, Some(Decimal::from(110)), None).unwrap(),
            )
            .await
            .unwrap();
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 95, 96);
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        assert_eq!(state(&sim, "sim-ord-3").await, "filled");
        assert_eq!(state(&sim, &ack.new_order_id).await, "canceled");
        assert_eq!(held(&sim).await, Decimal::ZERO);
    }

    /// A replaced OCO parent hands its stop to the successor: cancelling the
    /// successor takes the stop.
    #[tokio::test]
    async fn a_replaced_oco_parent_keeps_its_stop() {
        use taji_brokerage::amend::ReplaceRequest;

        let (sim, _vc, _marks) = marked_sim("2026-07-06T14:30:00Z");
        let oco = sim
            .place_order("tok", &group(spy(Side::Sell, None, pair(105, 95))))
            .await
            .unwrap();
        let ack = sim
            .replace_order(
                "tok",
                &oco.order_id,
                &ReplaceRequest::new(None, Some(Decimal::from(110)), None).unwrap(),
            )
            .await
            .unwrap();
        sim.cancel_order("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(state(&sim, &ack.new_order_id).await, "canceled");
        assert_eq!(state(&sim, "sim-ord-2").await, "canceled");
    }

    fn leg_move(leg: Leg, px: i64) -> ReplaceRequest {
        let px = Some(Decimal::from(px));
        match leg {
            Leg::Take => ReplaceRequest::new(Some(leg), px, None),
            Leg::Stop => ReplaceRequest::new(Some(leg), None, px),
        }
        .unwrap()
    }

    /// A filled bracket's exits reprice through the parent, and the moved stop
    /// still cancels the moved take-profit on its fill.
    #[tokio::test]
    async fn a_filled_brackets_legs_reprice_through_the_parent() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let parent = sim
            .place_order("tok", &bracket(Exec::Market))
            .await
            .unwrap();
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        let target = sim
            .replace_order("tok", &parent.order_id, &leg_move(Leg::Take, 110))
            .await
            .unwrap();
        assert_eq!(target.replaced_order_id, "sim-ord-2");
        let stop = sim
            .replace_order("tok", &parent.order_id, &leg_move(Leg::Stop, 90))
            .await
            .unwrap();
        assert_eq!(stop.replaced_order_id, "sim-ord-3");
        let asked = |snap: OrderSnapshot| snap.asked.map(|a| (a.limit, a.stop));
        assert_eq!(
            asked(sim.order_status("tok", &stop.new_order_id).await.unwrap()),
            Some((None, Some(Decimal::from(90))))
        );

        // Through the old stop at 95, not the new one at 90.
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 95, 96);
        assert_eq!(state(&sim, &stop.new_order_id).await, "confirmed");
        quote(&vc, &marks, "2026-07-06T14:30:02Z", 90, 91);
        let snap = sim.order_status("tok", &stop.new_order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(90));
        assert_eq!(state(&sim, &target.new_order_id).await, "canceled");
        assert_eq!(held(&sim).await, Decimal::ZERO);
    }

    /// An OCO's take-profit is its parent and its stop the one child: both
    /// reprice, and a fill on either successor cancels the other.
    #[tokio::test]
    async fn an_ocos_legs_reprice_and_still_cancel_each_other() {
        for ([bid, ask], fills_target) in [([110, 111], true), ([90, 91], false)] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            let oco = sim
                .place_order("tok", &group(spy(Side::Sell, None, pair(105, 95))))
                .await
                .unwrap();
            let target = sim
                .replace_order("tok", &oco.order_id, &leg_move(Leg::Take, 110))
                .await
                .unwrap();
            assert_eq!(target.replaced_order_id, oco.order_id, "the parent itself");
            let stop = sim
                .replace_order("tok", &target.new_order_id, &leg_move(Leg::Stop, 90))
                .await
                .unwrap();
            assert_eq!(stop.replaced_order_id, "sim-ord-2", "the minted stop");

            quote(&vc, &marks, "2026-07-06T14:30:01Z", bid, ask);
            let (filled, canceled, px) = if fills_target {
                (&target.new_order_id, &stop.new_order_id, 110)
            } else {
                (&stop.new_order_id, &target.new_order_id, 90)
            };
            let snap = sim.order_status("tok", filled).await.unwrap();
            assert_eq!(execution(&snap).0, Decimal::from(px), "{filled}");
            assert_eq!(state(&sim, canceled).await, "canceled", "{canceled}");
        }
    }

    /// An entry that has not filled has minted no exits, and an OTO holds no
    /// target: neither leg is there to move, so the ask is refused for the
    /// caller's cancel + place.
    #[tokio::test]
    async fn a_leg_not_minted_is_refused() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let unfilled = sim
            .place_order("tok", &bracket(Exec::Limit(Decimal::from(96))))
            .await
            .unwrap();
        let oto = sim
            .place_order(
                "tok",
                &group(OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: "SPY".into(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Market),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        take: None,
                        stop: pair(105, 95).stop,
                        oca: OcaMode::default(),
                    }],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .unwrap();
        assert_eq!(state(&sim, &oto.order_id).await, "filled");
        for (id, leg) in [
            (&unfilled.order_id, Leg::Stop),
            (&unfilled.order_id, Leg::Take),
            (&oto.order_id, Leg::Take),
        ] {
            assert!(
                matches!(
                    sim.replace_order("tok", id, &leg_move(leg, 100)).await,
                    Err(BrokerageError::NotInPlace(_))
                ),
                "{id} {leg:?}"
            );
        }
    }

    /// A resting stop reprices in place and fills at its new price alone.
    #[tokio::test]
    async fn a_resting_stop_reprices() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let placed = sim
            .place_order(
                "tok",
                &resting(
                    Side::Sell,
                    Exec::Stop(Decimal::from(99)),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await
            .unwrap();
        let ack = sim
            .replace_order(
                "tok",
                &placed.order_id,
                &ReplaceRequest::new(None, None, Some(Decimal::from(97))).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(state(&sim, &placed.order_id).await, "replaced");
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 99, 100);
        assert_eq!(state(&sim, &ack.new_order_id).await, "confirmed");
        quote(&vc, &marks, "2026-07-06T14:30:02Z", 97, 98);
        let snap = sim.order_status("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(97));
    }

    /// An OTO's entry mints its stop alone, which fills.
    #[tokio::test]
    async fn an_oto_mints_its_stop_on_the_entry_fill() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let parent = sim
            .place_order(
                "tok",
                &group(OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: "SPY".into(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Market),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        take: None,
                        stop: pair(105, 95).stop,
                        oca: OcaMode::default(),
                    }],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .unwrap();
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        quote(&vc, &marks, "2026-07-06T14:30:01Z", 95, 96);
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        let snap = sim.order_status("tok", "sim-ord-2").await.unwrap();
        assert_eq!(execution(&snap).0, Decimal::from(95));
        assert_eq!(held(&sim).await, Decimal::ZERO);
    }

    /// An OCO over a held position: the take-profit is the parent, and either
    /// leg's fill cancels the other.
    #[tokio::test]
    async fn an_oco_on_a_held_position_takes_one_exit() {
        for ([bid, ask], parent_state, stop_state, px) in [
            ([105, 106], "filled", "canceled", 105),
            ([95, 96], "canceled", "filled", 95),
        ] {
            let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
            quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
            let entry = sim
                .place_order(
                    "tok",
                    &tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market),
                )
                .await
                .unwrap();
            assert_eq!(state(&sim, &entry.order_id).await, "filled");
            let oco = sim
                .place_order("tok", &group(spy(Side::Sell, None, pair(105, 95))))
                .await
                .unwrap();
            assert_eq!(oco.order_id, "sim-ord-2");
            assert_eq!(state(&sim, "sim-ord-3").await, "confirmed");
            quote(&vc, &marks, "2026-07-06T14:30:01Z", bid, ask);
            let snap = sim.order_status("tok", &oco.order_id).await.unwrap();
            let stop = sim.order_status("tok", "sim-ord-3").await.unwrap();
            // A stop fill cancels the parent on the read after it.
            let snap = if parent_state == "canceled" {
                sim.order_status("tok", &oco.order_id).await.unwrap()
            } else {
                snap
            };
            assert_eq!(snap.state, parent_state);
            assert_eq!(stop.state, stop_state);
            let exit = if parent_state == "filled" {
                &snap
            } else {
                &stop
            };
            assert_eq!(execution(exit).0, Decimal::from(px));
            assert_eq!(held(&sim).await, Decimal::ZERO);
        }
    }

    /// A flatten that consumes the held quantity takes the OCO protecting it:
    /// both legs read cancelled, and a quote through either price fills neither.
    #[tokio::test]
    async fn flattening_a_held_position_cancels_its_oco() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let buy = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market);
        let entry = sim.place_order("tok", &buy).await.unwrap();
        assert_eq!(state(&sim, &entry.order_id).await, "filled");
        let oco = sim
            .place_order("tok", &group(spy(Side::Sell, None, pair(105, 95))))
            .await
            .unwrap();
        let sell = tests_support::equity_intent("SPY", Side::Sell, Decimal::ONE, Exec::Market);
        let flatten = sim.place_order("tok", &sell).await.unwrap();
        assert_eq!(state(&sim, &flatten.order_id).await, "filled");
        assert_eq!(held(&sim).await, Decimal::ZERO);
        assert_eq!(state(&sim, &oco.order_id).await, "canceled");
        assert_eq!(state(&sim, "sim-ord-3").await, "canceled");

        for (at, px) in [("2026-07-06T14:30:01Z", 106), ("2026-07-06T14:30:02Z", 94)] {
            quote(&vc, &marks, at, px, px);
            assert_eq!(state(&sim, &oco.order_id).await, "canceled");
            assert_eq!(state(&sim, "sim-ord-3").await, "canceled");
        }
        assert_eq!(
            held(&sim).await,
            Decimal::ZERO,
            "no leg filled after the flatten"
        );
    }

    /// Cancelling a bracket's parent cancels the exits it minted; cancelled
    /// before its entry fills, it mints none.
    #[tokio::test]
    async fn a_cancelled_parent_takes_its_unfilled_children() {
        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        quote(&vc, &marks, "2026-07-06T14:30:00Z", 100, 100);
        let parent = sim
            .place_order("tok", &bracket(Exec::Market))
            .await
            .unwrap();
        assert_eq!(state(&sim, &parent.order_id).await, "filled");
        sim.cancel_order("tok", &parent.order_id).await.unwrap();
        for (at, px) in [("2026-07-06T14:30:01Z", 106), ("2026-07-06T14:30:02Z", 94)] {
            quote(&vc, &marks, at, px, px);
            assert_eq!(state(&sim, &parent.order_id).await, "filled");
            assert_eq!(state(&sim, "sim-ord-2").await, "canceled");
            assert_eq!(state(&sim, "sim-ord-3").await, "canceled");
        }
        assert_eq!(held(&sim).await, Decimal::ONE, "the entry stands");

        let (sim, vc, marks) = marked_sim("2026-07-06T14:30:00Z");
        let parent = sim
            .place_order("tok", &bracket(Exec::Limit(Decimal::from(96))))
            .await
            .unwrap();
        sim.cancel_order("tok", &parent.order_id).await.unwrap();
        quote(&vc, &marks, "2026-07-06T14:30:03Z", 89, 89);
        assert_eq!(state(&sim, &parent.order_id).await, "canceled");
        assert_eq!(held(&sim).await, Decimal::ZERO);
        let next = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market),
            )
            .await
            .unwrap();
        assert_eq!(next.order_id, "sim-ord-2", "no exit was minted");
    }

    /// A stop needs venue time: a clockless sim refuses it loudly.
    #[tokio::test]
    async fn a_clockless_sim_refuses_a_stop() {
        let placed = SimBroker::new()
            .place_order(
                "tok",
                &resting(
                    Side::Sell,
                    Exec::Stop(Decimal::ONE),
                    Tif::Day,
                    EquitySession::Regular,
                ),
            )
            .await;
        assert!(
            matches!(placed, Err(BrokerageError::Unsupported(_))),
            "{placed:?}"
        );
    }

    // ── equity auction tests ────────────

    /// Test 1: poll count can NEVER fill an auction order before the cross.
    #[tokio::test]
    async fn equity_moc_fill_invisible_before_auction_instant() {
        // 15:48 ET (19:48Z) submit -> auction at 16:00 ET (20:00Z).
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(10, 0), Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(placed.state, "confirmed");
        // Poll many times at three PRE-cross stops.
        for stop in [
            "2026-07-06T19:48:00Z", // 15:48 ET
            "2026-07-06T19:55:00Z", // 15:55 ET
            "2026-07-06T19:59:59Z", // 15:59:59 ET
        ] {
            vc.set(ts(stop));
            for _ in 0..70u32 {
                let s = sim.order_status("tok", &placed.order_id).await.unwrap();
                assert_eq!(
                    s.state, "confirmed",
                    "poll count must never fill an auction order pre-cross ({stop})"
                );
                assert!(only_leg(&s).executions.is_empty());
            }
        }
    }

    /// Test 2: the fill materializes EXACTLY at the close instant, poll-stable.
    #[tokio::test]
    async fn equity_moc_fills_exactly_at_close_instant() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(10, 0), Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T20:00:00Z")); // 16:00 ET close cross
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");
        let leg = only_leg(&s);
        assert_eq!(leg.side, Side::Buy);
        assert_eq!(leg.executions.len(), 1);
        let ex = &leg.executions[0];
        assert_eq!(ex.price, Decimal::new(10000, 2)); // ref_price 100.00
        assert_eq!(ex.quantity, Decimal::new(10, 0));
        assert_eq!(ex.timestamp, "2026-07-06T20:00:00Z");
        let want_exec_id = format!("{}-auc-exec", placed.order_id);
        assert_eq!(ex.execution_id.as_deref(), Some(want_exec_id.as_str()));
        // Repeated polls re-deliver the IDENTICAL execution_id (journal dedup).
        let s2 = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(only_leg(&s2).executions[0].execution_id, ex.execution_id);
    }

    /// Test 3: MOO assignment -- same-day before cutoff, next-session after 19:00.
    #[tokio::test]
    async fn equity_moo_assignment() {
        // opg 08:00 ET (12:00Z), before the 09:28 cutoff -> same-day 09:30.
        let (sim, vc) = sim_with_clock_at("2026-07-06T12:00:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(5, 0), Exec::Moo);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T13:29:59Z")); // 09:29:59 ET, pre-cross
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "confirmed"
        );
        vc.set(ts("2026-07-06T13:30:00Z")); // 09:30:00 ET cross
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "filled");
        assert_eq!(only_leg(&s).executions[0].timestamp, "2026-07-06T13:30:00Z");

        // opg 20:00 ET on the 6th (00:00Z on the 7th), after the 19:00 ET reopen
        // -> next session (Tue 2026-07-07) 09:30 open = 13:30Z on the 7th.
        let (sim2, vc2) = sim_with_clock_at("2026-07-07T00:00:00Z");
        let intent2 = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(5, 0), Exec::Moo);
        let placed2 = sim2.place_order("tok", &intent2).await.unwrap();
        vc2.set(ts("2026-07-07T13:29:59Z"));
        assert_eq!(
            sim2.order_status("tok", &placed2.order_id)
                .await
                .unwrap()
                .state,
            "confirmed"
        );
        vc2.set(ts("2026-07-07T13:30:00Z"));
        let s2 = sim2.order_status("tok", &placed2.order_id).await.unwrap();
        assert_eq!(s2.state, "filled");
        assert_eq!(
            only_leg(&s2).executions[0].timestamp,
            "2026-07-07T13:30:00Z"
        );
    }

    /// Test 4: cutoff-miss fails closed at place; after-reopen assigns forward.
    #[tokio::test]
    async fn equity_auction_cutoff_refuses() {
        // cls 15:51 ET (19:51Z), in the dead window -> OrderRejected at place.
        let (sim, _vc) = sim_with_clock_at("2026-07-06T19:51:00Z");
        let moc = tests_support::equity_intent("SPY", Side::Sell, Decimal::new(3, 0), Exec::Moc);
        let err = sim.place_order("tok", &moc).await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "cls past cutoff must reject: {err:?}"
        );
        // Nothing stored: the next placed order still gets sim-ord-1 (the refused
        // order consumed no sequence number).
        let mkt = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Market);
        let placed = sim.place_order("tok", &mkt).await.unwrap();
        assert_eq!(
            placed.order_id, "sim-ord-1",
            "a refused auction order must store nothing"
        );

        // opg 09:29 ET (13:29Z) -> OrderRejected.
        let (sim_o, _v) = sim_with_clock_at("2026-07-06T13:29:00Z");
        let opg = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moo);
        assert!(matches!(
            sim_o.place_order("tok", &opg).await.unwrap_err(),
            BrokerageError::OrderRejected(_)
        ));

        // cls 19:01 ET (23:01Z), after reopen -> assigned to NEXT session close
        // (Tue 2026-07-07 16:00 ET = 20:00Z); place succeeds and fills there.
        let (sim_n, vc_n) = sim_with_clock_at("2026-07-06T23:01:00Z");
        let moc_n = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed_n = sim_n.place_order("tok", &moc_n).await.unwrap();
        vc_n.set(ts("2026-07-07T20:00:00Z"));
        let sn = sim_n.order_status("tok", &placed_n.order_id).await.unwrap();
        assert_eq!(sn.state, "filled");
        assert_eq!(
            only_leg(&sn).executions[0].timestamp,
            "2026-07-07T20:00:00Z"
        );

        // Half-day: cls 12:51 ET (17:51Z) on 2026-11-27 (close 13:00 ET), past
        // the DERIVED 12:50 cutoff -> refused.
        let (sim_h, _vh) = sim_with_clock_at("2026-11-27T17:51:00Z");
        let moc_h = tests_support::equity_intent("SPY", Side::Sell, Decimal::ONE, Exec::Moc);
        assert!(matches!(
            sim_h.place_order("tok", &moc_h).await.unwrap_err(),
            BrokerageError::OrderRejected(_)
        ));
    }

    /// Test 5: auction orders REQUIRE a clock; incompatible scripts loud-fail.
    #[tokio::test]
    async fn equity_auction_requires_clock() {
        // Moc on a clockless new() sim -> Unsupported, naming with_clock.
        let sim = SimBroker::new();
        let moc = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        match sim.place_order("tok", &moc).await.unwrap_err() {
            BrokerageError::Unsupported(m) => {
                assert!(m.contains("with_clock"), "must name with_clock: {m}")
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        // A poll-fill script on an auction order loud-fails at place (a silent
        // lookahead trapdoor otherwise).
        let (sim_c, _vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let moc2 = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        sim_c.script(&moc2.intent_id.to_string(), Script::FillAfterPolls(1));
        assert!(
            matches!(
                sim_c.place_order("tok", &moc2).await.unwrap_err(),
                BrokerageError::Unsupported(_)
            ),
            "a poll-fill script on an auction order must loud-fail"
        );
    }

    /// Test 6: Market equity fills on the futures-shaped poll path, no clock.
    #[tokio::test]
    async fn equity_market_order_fills_like_futures() {
        let sim = SimBroker::new(); // no clock needed for Market
        let intent =
            tests_support::equity_intent("SPY", Side::Sell, Decimal::new(4, 0), Exec::Market);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(placed.state, "confirmed");
        assert!(
            only_leg(&placed).executions.is_empty(),
            "not filled on place"
        );
        let s = sim.order_status("tok", &placed.order_id).await.unwrap(); // poll 1
        assert_eq!(s.state, "filled");
        let leg = only_leg(&s);
        assert_eq!(leg.instrument_id, "SPY");
        assert_eq!(leg.side, Side::Sell);
        assert_eq!(leg.executions[0].price, Decimal::new(10000, 2));
        assert_eq!(leg.executions[0].quantity, Decimal::new(4, 0));
    }

    /// Test 7: cancel BEFORE the cross cancels; cancel AFTER, the fill wins.
    #[tokio::test]
    async fn equity_cancel_before_cross_cancels_after_cross_fill_wins() {
        // Cancel BEFORE the cross -> canceled.
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T19:50:00Z")); // 15:50 ET, pre-cross
        sim.cancel_order("tok", &placed.order_id).await.unwrap();
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "canceled");
        assert!(only_leg(&s).executions.is_empty());

        // A different order: cancel AFTER the cross -> fill wins.
        let (sim2, vc2) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent2 = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed2 = sim2.place_order("tok", &intent2).await.unwrap();
        vc2.set(ts("2026-07-06T20:00:00Z")); // cross
        sim2.cancel_order("tok", &placed2.order_id).await.unwrap();
        let s2 = sim2.order_status("tok", &placed2.order_id).await.unwrap();
        assert_eq!(
            s2.state, "filled",
            "a cancel after the cross loses to the fill"
        );
    }

    /// REGRESSION. A cancel granted BEFORE the cross must stay canceled on
    /// every later poll, and must never post a phantom into the venue book.
    ///
    /// Comparing `now < auction_at` on each poll would report the SAME order
    /// "canceled" at 15:50 (which a pass terminal-journals) and then
    /// "filled" on any post-close poll. `orders_since` re-projects every stored
    /// equity order, so a post-close reconcile does exactly that -- and the
    /// fabricated fill materializes into `positions()`, where
    /// Phase E reads it as either a per-leg mismatch (false GLOBAL halt) or a
    /// permanent phantom foreign leg.
    #[tokio::test]
    async fn a_cancel_granted_pre_cross_stays_canceled_after_the_cross() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();

        vc.set(ts("2026-07-06T19:50:00Z")); // 15:50 ET, pre-cross
        sim.cancel_order("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "canceled"
        );

        // Cross, then a POST-CLOSE re-poll -- the reconcile path.
        vc.set(ts("2026-07-06T20:05:00Z"));
        let after = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            after.state, "canceled",
            "a pre-cross cancel must win PERMANENTLY; flipping to filled on a \
             re-poll fabricates a fill the ledger already terminalized as canceled"
        );
        assert!(only_leg(&after).executions.is_empty());

        // And the venue book must be untouched -- this is the half that halts.
        let pos = sim.positions("tok", "5RH00000").await.unwrap();
        assert!(
            pos.is_empty(),
            "a canceled order must not post into broker truth, got {pos:?}"
        );
    }

    /// REGRESSION, futures arm. `future_status_for` did not consult
    /// `st.canceled` AT ALL, so a granted cancel was ignored and the order filled
    /// anyway -- posting a position the ledger terminalized as canceled.
    #[tokio::test]
    async fn a_canceled_futures_order_does_not_fill_or_post() {
        let sim = SimBroker::new();
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        sim.cancel_order("tok", &placed.order_id).await.unwrap();

        // `default_fill_after_polls` is 1, so without the guard the very next
        // status read fills.
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(
            s.state, "canceled",
            "a granted cancel must be honored on the futures arm too"
        );
        assert!(only_leg(&s).executions.is_empty());
        let pos = sim.positions("tok", "5RH00000").await.unwrap();
        assert!(
            pos.is_empty(),
            "a canceled futures order must not become broker truth, got {pos:?}"
        );
    }

    /// Pins the seam CONTRACT — see `set_positions` for why clearing the posting guard is wrong.
    ///
    /// `set_positions` is authoritative: the venue's truth becomes exactly the
    /// seeded list, and an already-posted fill does NOT re-post on a later poll.
    /// That is what makes `set_positions(acct, vec![])` after a fill a usable
    /// human-flatten drill instead of a self-erasing one, and it is what keeps a
    /// seed that DOES include the fill from being double-counted
    /// into `Irreconcilable`.
    #[tokio::test]
    async fn seeding_the_book_is_authoritative_and_a_posted_fill_does_not_repost() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let intent = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        vc.set(ts("2026-07-06T20:00:00Z")); // cross -> fills and posts
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "filled"
        );
        assert_eq!(sim.positions("tok", "5RH00000").await.unwrap().len(), 1);

        // Model a human flatten: the venue now holds nothing.
        sim.set_positions("5RH00000", vec![]);
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());

        // Re-polling still reports filled (the order's own history is unchanged),
        // but the venue must STAY flat -- otherwise the drill silently repairs the
        // divergence it exists to detect.
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "filled"
        );
        assert!(
            sim.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "a seeded venue must remain authoritative; re-posting the fill would \
             erase the modelled human flatten and, when the seed DOES include the \
             fill, double-count it into a false Irreconcilable"
        );
    }

    /// Listing EVERY stored equity order regardless of its account, a
    /// multi-account sim would leak a sibling's orders -- and
    /// reconcile reads an unrecognized listed order as FOREIGN activity.
    #[tokio::test]
    async fn orders_since_lists_only_the_requested_accounts_equity_orders() {
        let (sim, _vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let epoch = jiff::Timestamp::from_second(0).unwrap();

        let mine = tests_support::equity_intent("SPY", Side::Buy, Decimal::ONE, Exec::Moc);
        let placed_mine = sim.place_order("tok", &mine).await.unwrap();

        let mut theirs = tests_support::equity_intent("QQQ", Side::Buy, Decimal::ONE, Exec::Moc);
        theirs.account = "OTHER-ACCT".to_string();
        let placed_theirs = sim.place_order("tok", &theirs).await.unwrap();

        let listed = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
        assert!(
            listed.iter().any(|o| o.order_id == placed_mine.order_id),
            "this account's own order must be listed"
        );
        assert!(
            !listed.iter().any(|o| o.order_id == placed_theirs.order_id),
            "another account's order must NOT be listed; reconcile would read it \
             as foreign activity on this account"
        );
    }

    /// Test 8: placed equity orders project into orders_since (the reconcile
    /// fill-discovery path).
    #[tokio::test]
    async fn placed_equity_orders_appear_in_orders_since() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        let moc = tests_support::equity_intent("SPY", Side::Buy, Decimal::new(2, 0), Exec::Moc);
        let placed = sim.place_order("tok", &moc).await.unwrap();
        // Pre-cross: listed as "confirmed" with NO set_orders.
        let pre = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
        let p = pre
            .iter()
            .find(|o| o.order_id == placed.order_id)
            .expect("placed equity order appears in listing");
        assert_eq!(p.state, "confirmed");
        // Post-cross: listed as "filled" with NO set_orders.
        vc.set(ts("2026-07-06T20:00:00Z"));
        let post = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
        let f = post
            .iter()
            .find(|o| o.order_id == placed.order_id)
            .expect("still listed post-cross");
        assert_eq!(f.state, "filled");
        let want_exec_id = format!("{}-auc-exec", placed.order_id);
        assert_eq!(
            f.legs[0].executions[0].execution_id.as_deref(),
            Some(want_exec_id.as_str())
        );
    }

    /// The venue submits AckOnly (`actor.rs:184`) and never polls. Place, then
    /// only the reads reconcile makes: the fill must be discoverable and posted.
    #[tokio::test]
    async fn a_futures_order_the_venue_never_polls_is_discovered_by_orders_since() {
        let (sim, _vc) = sim_with_clock_at("2026-07-06T14:30:00Z");
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        for _ in 0..3 {
            let listed = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
            let snap = listed
                .iter()
                .find(|o| o.order_id == placed.order_id)
                .expect("a placed futures order is listed on a clocked sim");
            assert_eq!(snap.state, "filled");
            assert_eq!(
                snap.legs[0].executions[0].execution_id.as_deref(),
                Some(format!("{}-fut-exec", placed.order_id).as_str())
            );
        }
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].instrument_id, "MNQZ26");
        assert_eq!(
            held[0].side_quantity,
            Decimal::ONE,
            "three discovery reads of one fill is still one lot"
        );
    }

    /// The other half of the same contract: a clockless sim has no fill instant
    /// to project from, so it stays poll-gated, and a listing is the poll.
    #[tokio::test]
    async fn a_clockless_sim_fills_a_future_on_the_listing_that_crosses_its_poll() {
        let sim = SimBroker::with_fill_after_polls(2);
        let intent = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        let state = async || {
            let listed = sim.orders_since("tok", "5RH00000", epoch).await.unwrap();
            let order = listed
                .iter()
                .find(|o| o.order_id == placed.order_id)
                .unwrap();
            order.state.clone()
        };
        assert_eq!(state().await, "confirmed");
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());
        assert_eq!(state().await, "filled");
        assert_eq!(sim.positions("tok", "5RH00000").await.unwrap().len(), 1);
    }

    // ── Option orders and their listed legs ────────────────────────────────

    /// `SimBroker::new()` NEVER fills an unscripted condor, at any poll depth:
    /// three golden suites depend on it.
    #[tokio::test]
    async fn new_never_fills_an_unscripted_condor() {
        let sim = SimBroker::new();
        let intent = tests_support::condor_intent("");
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(placed.state, "confirmed");
        for poll in 1..200u32 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(s.state, "confirmed", "poll {poll} must still be working");
            assert!(s.cancelable);
            assert_eq!(s.legs.len(), 4);
            assert!(s.legs.iter().all(|l| l.executions.is_empty()));
            assert_eq!(s.legs[0].instrument_id, "XSP260706P09023000");
        }
    }

    /// The core property: a paper-filled option leg is LISTED while the
    /// contract lives and STOPS being listed once it expires and cash settles —
    /// the venue behaviour this sim did not model, which left the settlement
    /// venue-flat gate waiting on a drop that could never come and took the
    /// first paper lifecycle to `SettlementOverdue`.
    ///
    /// The drop instant is the expiry date's NYSE close plus
    /// `SETTLED_DROP_LAG_SECS`. Both bounds are asserted, and the lag is the
    /// safety-relevant one: at the close itself the leg must STILL be listed,
    /// because a reconcile pass whose `now` predates the close by microseconds
    /// reads positions strictly later, and a venue that had already dropped
    /// would fail Phase E suppression and fabricate a `HumanFlatten`.
    #[tokio::test]
    async fn an_expired_option_leg_stops_being_listed_shortly_after_the_close() {
        let vc = Arc::new(VirtualClock::new(ts(PAPER_NOW)));
        let sim = SimBroker::with_clock(Clock::Virtual(vc.clone()));

        let intent = tests_support::condor_intent("");
        sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "filled"
        );

        // Mid-session: the venue lists all four legs, so reconcile sees broker
        // truth that matches the ledger and the stop path stays reconcilable.
        assert_eq!(
            sim.positions("tok", "5RH00000").await.unwrap().len(),
            4,
            "a live 0DTE leg must be listed all session"
        );

        let close = taji_brokerage::calendar::session_end_utc(jiff::civil::date(2026, 7, 6))
            .expect("2026-07-06 is a full NYSE session");
        assert_eq!(
            close,
            ts("2026-07-06T20:00:00Z"),
            "the pinned close instant"
        );
        let listed = async |at: jiff::Timestamp| {
            vc.set(at);
            sim.positions("tok", "5RH00000").await.unwrap().len()
        };

        // AT the close: still listed. This is the assertion that closes the
        // straddle -- a pass that captured `now` just before the close and read
        // positions just after must not see a flat venue.
        assert_eq!(
            listed(close).await,
            4,
            "at the closing bell the venue still lists it"
        );
        assert_eq!(
            listed(close + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS - 1)).await,
            4,
            "one second short of the drop lag it is still listed"
        );

        // At close + lag, and forever after: gone.
        assert_eq!(
            listed(close + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS)).await,
            0,
            "once the venue has settled it no longer lists a cash-settled leg"
        );
        // Still before a settlement driver's first read at close + 120s, and
        // well inside the suppression window that ends at the next open.
        assert_eq!(
            listed(ts("2026-07-06T20:02:00Z")).await,
            0,
            "flat by the settlement read"
        );
        assert_eq!(
            listed(ts("2026-07-07T13:35:00Z")).await,
            0,
            "and it never comes back"
        );
    }

    /// Fail-closed arm: an expiry on a date the NYSE calendar has no session
    /// for. No listed option expires on a Saturday, so this is unreachable in
    /// practice — but the arm is a deliberate refusal to guess, and a refusal
    /// asserted only in prose is a refusal nobody has tested. Keeping the leg
    /// listed stalls settlement loudly; dropping it would release a position the
    /// venue may still hold.
    #[tokio::test]
    async fn an_expiry_the_calendar_has_no_session_for_never_drops() {
        let vc = Arc::new(VirtualClock::new(ts(PAPER_NOW)));
        let sim = SimBroker::with_clock(Clock::Virtual(vc.clone()));

        // 2026-07-11 is a Saturday.
        let saturday = jiff::civil::date(2026, 7, 11);
        assert!(
            taji_brokerage::calendar::session_end_utc(saturday).is_none(),
            "fixture premise: the calendar has no session on 2026-07-11"
        );
        let mut intent = tests_support::condor_intent("");
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            for l in legs.iter_mut() {
                if let Instrument::Option { expiry, .. } = &mut l.instrument {
                    *expiry = saturday;
                }
            }
        } else {
            panic!("condor_intent is a spread");
        }
        sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "filled"
        );

        vc.set(ts("2027-01-04T15:00:00Z")); // months later
        assert_eq!(
            sim.positions("tok", "5RH00000").await.unwrap().len(),
            4,
            "with no session to settle against the sim refuses to guess and keeps listing"
        );
    }

    /// A later fill that REUSES an already-settled
    /// row's instrument_id must open a fresh row, not resurrect the corpse.
    ///
    /// Production ids are venue `option_id`s and encode the expiry, so this is
    /// unreachable there — but every fixture in this repo mints ids from strike
    /// alone, so the property is enforced rather than argued. Without the
    /// `!settled_away` guard on the merge search, day 2's -1 lands on day 1's
    /// dead -1 and the venue reports -2 where the truth is -1, which reconcile
    /// reads as a per-leg mismatch and escalates to a GLOBAL halt.
    #[tokio::test]
    async fn a_later_fill_reusing_a_settled_leg_id_opens_a_fresh_row() {
        let vc = Arc::new(VirtualClock::new(ts(PAPER_NOW)));
        let sim = SimBroker::with_clock(Clock::Virtual(vc.clone()));

        // Day 1 (expiry 2026-07-06) fills, then settles away.
        let day1 = tests_support::condor_intent("");
        sim.script(&day1.intent_id.to_string(), Script::FillAfterPolls(1));
        let p1 = sim.place_order("tok", &day1).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &p1.order_id).await.unwrap().state,
            "filled"
        );
        let day1_close =
            taji_brokerage::calendar::session_end_utc(jiff::civil::date(2026, 7, 6)).unwrap();
        vc.set(day1_close + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS));
        assert!(
            sim.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "day 1 settled"
        );

        // Day 2: the sim's scripted legs carry the same ids.
        vc.set(ts("2026-07-07T14:30:00Z"));
        let mut day2 = tests_support::condor_intent("");
        if let OrderKind::Spread { legs, .. } = &mut day2.kind {
            for l in legs.iter_mut() {
                if let Instrument::Option { expiry, .. } = &mut l.instrument {
                    *expiry = jiff::civil::date(2026, 7, 7);
                }
            }
        } else {
            panic!("condor_intent is a spread");
        }
        sim.script(&day2.intent_id.to_string(), Script::FillAfterPolls(1));
        let p2 = sim.place_order("tok", &day2).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &p2.order_id).await.unwrap().state,
            "filled"
        );

        let mut got = sim.positions("tok", "5RH00000").await.unwrap();
        got.sort_by(|a, b| a.instrument_id.cmp(&b.instrument_id));
        assert_eq!(got.len(), 4, "day 2 lists its own four legs, not eight");
        // The scripted legs: Sell, Buy, Sell, Buy at qty 1.
        let want = [
            ("XSP260706C09016000", -1),
            ("XSP260706C09017000", 1),
            ("XSP260706P09022000", 1),
            ("XSP260706P09023000", -1),
        ];
        for (row, (id, qty)) in got.iter().zip(want) {
            assert_eq!(row.instrument_id, id);
            assert_eq!(
                row.side_quantity,
                Decimal::from(qty),
                "{id} must carry ONLY day 2's delta -- day 1's settled row is inert history, \
                 and doubling it would read as a per-leg mismatch and halt GLOBAL"
            );
        }

        // Day 2 in turn settles on ITS own close, not day 1's.
        let day2_close =
            taji_brokerage::calendar::session_end_utc(jiff::civil::date(2026, 7, 7)).unwrap();
        vc.set(day2_close + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS));
        assert!(
            sim.positions("tok", "5RH00000").await.unwrap().is_empty(),
            "the fresh row was dated day 2, so it settles a day later"
        );
    }

    /// Boundary: `set_positions` seeds UNDATED broker truth, and undated
    /// truth never expires. Every reconcile battery in this workspace seeds its
    /// venue through this seam — dating those rows would silently rewrite what
    /// they assert.
    #[tokio::test]
    async fn a_seeded_position_is_never_expired_away() {
        let vc = Arc::new(VirtualClock::new(ts(PAPER_NOW)));
        let sim = SimBroker::with_clock(Clock::Virtual(vc.clone()));
        sim.set_positions(
            "5RH00000",
            vec![super::InstrumentPosition {
                instrument_id: "spxw-p480".into(), // an option id, deliberately
                side_quantity: Decimal::from(-1),
                avg_entry_price: None,
                current_price: None,
            }],
        );
        vc.set(ts("2027-01-04T15:00:00Z")); // months past any plausible expiry
        assert_eq!(
            sim.positions("tok", "5RH00000").await.unwrap().len(),
            1,
            "a seeded row carries no expiry, so no clock can retire it"
        );
    }

    /// A `with_clock` sim behaves IDENTICALLY to `new()`
    /// for every futures/options flow -- the clock is read ONLY by the equity
    /// path. (The `new()`-default guard `new_preserves_fill_after_polls_default_
    /// of_one` above is unchanged.)
    #[tokio::test]
    async fn clock_presence_does_not_perturb_futures_options() {
        let vc = Arc::new(VirtualClock::new(ts("2026-07-06T19:48:00Z")));
        let clocked = SimBroker::with_clock(Clock::Virtual(vc));

        // Options: a FillAfterPolls(2) condor fills its 4 legs at poll 2.
        let opt = tests_support::condor_intent("");
        clocked.script(&opt.intent_id.to_string(), Script::FillAfterPolls(2));
        let po = clocked.place_order("tok", &opt).await.unwrap();
        assert_eq!(
            clocked
                .order_status("tok", &po.order_id)
                .await
                .unwrap()
                .state,
            "confirmed"
        );
        let of = clocked.order_status("tok", &po.order_id).await.unwrap();
        assert_eq!(of.state, "filled");
        assert_eq!(of.legs.len(), 4);

        // Options reject-on-place is unchanged.
        let rej = tests_support::condor_intent("");
        clocked.script(&rej.intent_id.to_string(), Script::RejectImmediate);
        assert!(matches!(
            clocked.place_order("tok", &rej).await.unwrap_err(),
            BrokerageError::OrderRejected(_)
        ));

        // Futures: an unscripted order fills at poll 1 at ref_price (the new()
        // default), unchanged by clock presence.
        let fut = tests_support::future_intent(Side::Buy, Decimal::ONE);
        let pf = clocked.place_order("tok", &fut).await.unwrap();
        let sf = clocked.order_status("tok", &pf.order_id).await.unwrap();
        assert_eq!(sf.state, "filled");
        assert_eq!(sf.legs.len(), 1);
        assert_eq!(sf.legs[0].executions[0].price, Decimal::new(2100000, 2));
    }

    // ── The resting equity Limit, its reprice, and the fabricated cross miss ──

    const LIM: Decimal = Decimal::from_parts(9950, 0, 0, false, 2); // 99.50

    fn limit_intent(symbol: &str, qty: i64, limit: Decimal) -> super::OrderIntent {
        tests_support::equity_intent(symbol, Side::Buy, Decimal::new(qty, 0), Exec::Limit(limit))
    }

    /// A Limit RESTS. No poll count, no marketability, no session bound: the
    /// desk's rails are watch/reprice/cancel, and an order that filled itself
    /// would preempt every one of them.
    #[tokio::test]
    async fn equity_limit_rests_confirmed_and_cancelable_for_any_number_of_polls() {
        let sim = SimBroker::new();
        let placed = sim
            .place_order("tok", &limit_intent("AAPL", 100, LIM))
            .await
            .expect("an equity Limit is placeable on a clockless sim");
        assert_eq!(placed.state, "confirmed");
        for _ in 0..5 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(s.state, "confirmed");
            assert!(s.cancelable);
            assert!(only_leg(&s).executions.is_empty());
        }
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());
    }

    /// The listing path carries what was asked, which is what lets a reader
    /// show a resting order it did not place.
    #[tokio::test]
    async fn orders_since_carries_the_asked_limit() {
        let sim = SimBroker::new();
        sim.place_order("tok", &limit_intent("AAPL", 100, LIM))
            .await
            .unwrap();
        let listed = sim
            .orders_since("tok", "5RH00000", jiff::Timestamp::from_second(0).unwrap())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        let asked = listed[0].asked.as_ref().expect("an equity order asks");
        assert_eq!(asked.symbol, "AAPL");
        assert_eq!(asked.side, Side::Buy);
        assert_eq!(asked.qty, Decimal::new(100, 0));
        assert_eq!(asked.limit, Some(LIM));
        assert_eq!(asked.stop, None);
        assert_eq!(asked.tif, None, "the sim keeps no TIF");
    }

    #[tokio::test]
    async fn equity_limit_cancel_is_terminal_and_sticky() {
        let sim = SimBroker::new();
        let placed = sim
            .place_order("tok", &limit_intent("AAPL", 100, LIM))
            .await
            .unwrap();
        sim.cancel_order("tok", &placed.order_id).await.unwrap();
        for _ in 0..3 {
            let s = sim.order_status("tok", &placed.order_id).await.unwrap();
            assert_eq!(s.state, "canceled");
            assert!(!s.cancelable);
            assert!(only_leg(&s).executions.is_empty());
        }
    }

    /// The reprice lineage, end to end: a NEW id under a NEW ref, the old id
    /// retired as `replaced`, and the replacement carrying the NEW price --
    /// observed both on the snapshot's `asked` and through a scripted fill.
    #[tokio::test]
    async fn equity_limit_replace_mints_a_new_order_and_retires_the_old_as_replaced() {
        use taji_brokerage::amend::ReplaceRequest;

        let sim = SimBroker::new();
        let intent = limit_intent("AAPL", 100, LIM);
        let old_ref = intent.intent_id.to_string();
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let up = Decimal::new(10025, 2); // 100.25
        let ack = sim
            .replace_order(
                "tok",
                &placed.order_id,
                &ReplaceRequest::new(None, Some(up), None).unwrap(),
            )
            .await
            .expect("a resting equity Limit is repriceable");
        assert_eq!(ack.replaced_order_id, placed.order_id);
        assert_ne!(ack.new_order_id, placed.order_id);
        assert_eq!(ack.state, "confirmed");
        let new_ref = ack.new_ref.clone().expect("the sim mints a fresh ref");
        assert_ne!(new_ref, old_ref, "a replacement carries its own ref");

        let old = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(old.state, "replaced");
        assert!(!old.cancelable);
        assert!(only_leg(&old).executions.is_empty());
        let new = sim.order_status("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(new.state, "confirmed");
        assert_eq!(
            new.asked.as_ref().and_then(|a| a.limit),
            Some(up),
            "the replacement reports the NEW limit as what was asked"
        );

        sim.script(&new_ref, Script::FillAfterPolls(1));
        let f = sim.order_status("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(f.state, "filled");
        let ex = &only_leg(&f).executions;
        assert_eq!(ex.len(), 1);
        assert_eq!(ex[0].price, up, "the replacement carried its NEW limit");
        assert_eq!(ex[0].quantity, Decimal::new(100, 0));
        let held = sim.positions("tok", "5RH00000").await.unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].side_quantity, Decimal::new(100, 0));

        let again = sim.order_status("tok", &ack.new_order_id).await.unwrap();
        assert_eq!(again.state, "filled");
        assert_eq!(
            only_leg(&again).executions[0].execution_id,
            ex[0].execution_id
        );
        assert_eq!(
            sim.positions("tok", "5RH00000").await.unwrap()[0].side_quantity,
            Decimal::new(100, 0),
            "a re-poll re-projects the same fill, it does not post it twice"
        );
    }

    #[tokio::test]
    async fn equity_replace_is_refused_for_terminal_and_unrepriceable_requests() {
        use taji_brokerage::amend::ReplaceRequest;
        use taji_brokerage::order::Leg;

        let up = Decimal::new(10025, 2);
        let mv = || ReplaceRequest::new(None, Some(up), None).unwrap();

        // Canceled -> OrderRejected (the actor resolves the old id to
        // AlreadyTerminal(Canceled) from here).
        let sim = SimBroker::new();
        let canceled = sim
            .place_order("tok", &limit_intent("AAPL", 100, LIM))
            .await
            .unwrap();
        sim.cancel_order("tok", &canceled.order_id).await.unwrap();
        assert!(matches!(
            sim.replace_order("tok", &canceled.order_id, &mv()).await,
            Err(BrokerageError::OrderRejected(_))
        ));

        // Already replaced -> OrderRejected.
        let once = sim
            .place_order("tok", &limit_intent("MSFT", 100, LIM))
            .await
            .unwrap();
        let ack = sim
            .replace_order("tok", &once.order_id, &mv())
            .await
            .unwrap();
        assert!(matches!(
            sim.replace_order("tok", &once.order_id, &mv()).await,
            Err(BrokerageError::OrderRejected(_))
        ));
        assert!(
            sim.replace_order("tok", &ack.new_order_id, &mv())
                .await
                .is_ok(),
            "the LIVE id in the lineage is still repriceable"
        );

        // A Moc is not repriceable -> NotInPlace, so the caller may cancel + place.
        let (clocked, _vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        let moc = clocked
            .place_order(
                "tok",
                &tests_support::equity_intent("SPY", Side::Buy, Decimal::new(10, 0), Exec::Moc),
            )
            .await
            .unwrap();
        assert!(matches!(
            clocked.replace_order("tok", &moc.order_id, &mv()).await,
            Err(BrokerageError::NotInPlace(_))
        ));

        // A leg of a plain order, and a stop on a Limit -> NotInPlace.
        let resting = sim
            .place_order("tok", &limit_intent("NVDA", 100, LIM))
            .await
            .unwrap();
        let legged = ReplaceRequest::new(Some(Leg::Take), Some(up), None).unwrap();
        assert!(matches!(
            sim.replace_order("tok", &resting.order_id, &legged).await,
            Err(BrokerageError::NotInPlace(_))
        ));
        let stopped = ReplaceRequest::new(None, Some(up), Some(Decimal::new(9900, 2))).unwrap();
        assert!(matches!(
            sim.replace_order("tok", &resting.order_id, &stopped).await,
            Err(BrokerageError::NotInPlace(_))
        ));

        // A future -> NotInPlace, naming the classes the sim does reprice.
        let future = sim
            .place_order(
                "tok",
                &tests_support::future_intent(Side::Buy, Decimal::ONE),
            )
            .await
            .unwrap();
        match sim.replace_order("tok", &future.order_id, &mv()).await {
            Err(BrokerageError::NotInPlace(why)) => {
                assert!(why.contains("not an equity or option order"), "{why}");
            }
            other => panic!("a future is not repriced in place: {other:?}"),
        }
    }

    /// A served fill never un-fills. The granted-cancel hazard in the Limit arm's shape:
    /// a cancel granted after a fill must not flip the same order back to
    /// terminal-canceled and strand a posted position.
    #[tokio::test]
    async fn equity_limit_served_fill_is_sticky_against_a_later_cancel() {
        let sim = SimBroker::new();
        let intent = limit_intent("AAPL", 100, LIM);
        sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
        let placed = sim.place_order("tok", &intent).await.unwrap();
        assert_eq!(
            sim.order_status("tok", &placed.order_id)
                .await
                .unwrap()
                .state,
            "filled"
        );
        sim.cancel_order("tok", &placed.order_id).await.unwrap();
        let after = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(after.state, "filled");
        assert_eq!(only_leg(&after).executions.len(), 1);
        assert_eq!(
            sim.positions("tok", "5RH00000").await.unwrap()[0].side_quantity,
            Decimal::new(100, 0)
        );
    }

    /// The fabricated cross miss -- the whole point of the knob. A shortfall
    /// under the order's qty delivers the remainder and terminalizes PARTIAL,
    /// which is the state word the sweep's fold reads a missed name out of.
    #[tokio::test]
    async fn auction_shortfall_makes_the_cross_a_terminal_partial() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        sim.set_auction_shortfall("AAPL", Decimal::new(40, 0));
        let missed = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("AAPL", Side::Buy, Decimal::new(100, 0), Exec::Moc),
            )
            .await
            .unwrap();
        // A sibling name on the same sim, with no shortfall of its own.
        let whole = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("SPY", Side::Buy, Decimal::new(10, 0), Exec::Moc),
            )
            .await
            .unwrap();
        assert_eq!(
            sim.order_status("tok", &missed.order_id)
                .await
                .unwrap()
                .state,
            "confirmed",
            "the knob does nothing before the cross"
        );

        vc.set(ts("2026-07-06T20:00:00Z"));
        let s = sim.order_status("tok", &missed.order_id).await.unwrap();
        assert_eq!(s.state, "terminal_partial");
        let ex = &only_leg(&s).executions;
        assert_eq!(ex.len(), 1);
        assert_eq!(ex[0].quantity, Decimal::new(60, 0), "100 asked, 40 missed");
        assert_eq!(ex[0].timestamp, "2026-07-06T20:00:00Z");

        let w = sim.order_status("tok", &whole.order_id).await.unwrap();
        assert_eq!(w.state, "filled", "the knob is keyed by symbol");
        assert_eq!(only_leg(&w).executions[0].quantity, Decimal::new(10, 0));

        let held = sim.positions("tok", "5RH00000").await.unwrap();
        let aapl = held.iter().find(|p| p.instrument_id == "AAPL").unwrap();
        assert_eq!(aapl.side_quantity, Decimal::new(60, 0));

        // Re-poll and re-projection are identical, and neither posts again.
        let again = sim.order_status("tok", &missed.order_id).await.unwrap();
        assert_eq!(again.state, "terminal_partial");
        assert_eq!(
            only_leg(&again).executions[0].execution_id,
            ex[0].execution_id
        );
        let listed = sim
            .orders_since("tok", "5RH00000", ts("2026-07-06T00:00:00Z"))
            .await
            .unwrap();
        let projected = listed
            .iter()
            .find(|o| o.order_id == missed.order_id)
            .expect("the projection lists the placed order");
        assert_eq!(projected.state, "terminal_partial");
        assert_eq!(
            projected.legs[0].executions[0].quantity,
            Decimal::new(60, 0)
        );
        assert_eq!(
            sim.positions("tok", "5RH00000")
                .await
                .unwrap()
                .iter()
                .find(|p| p.instrument_id == "AAPL")
                .unwrap()
                .side_quantity,
            Decimal::new(60, 0)
        );
    }

    /// A shortfall at or above the qty is a cross that delivered NOTHING --
    /// `expired`, the same word a zero-fill auction gets live.
    #[tokio::test]
    async fn auction_shortfall_at_or_above_qty_expires_the_order_without_a_fill() {
        let (sim, vc) = sim_with_clock_at("2026-07-06T19:48:00Z");
        sim.set_auction_shortfall("AAPL", Decimal::new(100, 0));
        let placed = sim
            .place_order(
                "tok",
                &tests_support::equity_intent("AAPL", Side::Buy, Decimal::new(100, 0), Exec::Moc),
            )
            .await
            .unwrap();
        vc.set(ts("2026-07-06T20:00:00Z"));
        let s = sim.order_status("tok", &placed.order_id).await.unwrap();
        assert_eq!(s.state, "expired");
        assert!(!s.cancelable);
        assert!(only_leg(&s).executions.is_empty());
        assert!(sim.positions("tok", "5RH00000").await.unwrap().is_empty());
    }
}
