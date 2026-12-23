//! Block 4c: the one door every bar comes through — the live plane and the
//! history plane, over one client per provider.
//!
//! LIVE: ONE vendor upstream per (provider, symbol, timeframe), fanned out to
//! every consumer in this process.
//!
//! A vendor subscription is scarce — one socket per keyed source's key, one stream
//! per gateway sign-in — so none is replicated. The first consumer to ask
//! for a wire opens it; every later one attaches to the same
//! [`feed::bar_relay`], and the last to detach closes it and unsubscribes the
//! vendor ([`Hub::leave`]). A dead
//! upstream is `Lapsed` to everyone attached and its relay never restarts. A
//! consumer that wants the wire again asks [`Hub::stream`], which opens a
//! fresh upstream in its place; that relay starts on a fresh watermark, so the
//! consumer reads its own gap and drops the bars it already folded.
//!
//! HISTORY: [`HistoryPlane`] is the whole of what the reads above ask of this
//! module — [`Hub::fetch`] (bars over a span, quotes now), one snapshot, and
//! every other data product ([`products`]). The store ([`store`]) answers first, and only the
//! part of an ask its span does not cover reaches a provider; what comes back
//! is stored under the provider that gave it. There is no second resolver: every
//! credential a bar is fetched over is read here.
//!
//! The streaming clients are built ONCE, at [`crate::TradingRoot`] boot, from
//! the vault's records for the venues the account rows name; a REST client is
//! built on its first ask and kept. Nothing above this module can reach one:
//! [`Hub::stream`] hands back a [`Feed`], `read` hands back rows.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::chain::ChainRow;
use taji_brokerage::data_request::{Access, Ties};
use taji_brokerage::egress::{Egress, Login};
use taji_brokerage::intent::Leg;
use taji_brokerage::option_model;
use taji_brokerage::spread::{Net, NetLeg};
use taji_brokerage::traits::LiveStream;
use taji_brokerage::{
    Answer, DataProduct, EquitySession, Get, HeldSpan, HistoricalData, InstrumentClass, Interval,
    Lane, Miss, Policy, ProviderId, QuoteTick, ReadError, Skipped, StreamAsk, Subject, TradeTick,
    Update, adjustment_word,
};
pub(crate) use taji_plugin::vendor::ticks::now_ns;
use taji_plugin::vendor::{VendorError, vendor_error};
use taji_secrets::UnlockedVault;
use taji_types::{Adjustment, OHLCV, Timeframe, Venue};
use tokio::sync::broadcast;
use zeroize::Zeroizing;

use crate::accounts::Account;
use crate::config::{Arm, Env, TradingConfig};
use crate::error::TradingError;

mod assets;
pub mod budget;
mod compose;
mod constituents;
mod contracts;
pub mod coverage;
mod derived;
pub mod details;
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
pub(crate) mod feed;
pub mod flow;
mod gate;
mod get;
pub mod grants;
pub mod history;
mod join;
pub mod listings;
mod option_flow;
mod options;
pub(crate) mod plugin;
pub mod products;
mod raw;
mod read;
pub mod reference;
pub mod source;
pub mod sources {
    pub mod economic;
    #[cfg(test)]
    mod extended;
}
pub mod series;
pub mod store;
mod stream;
mod tape;
pub mod ties;

use store::{Paid, Provenance, Series, Store};

pub use contracts::{PREFETCH, TradesAs, front_only, trades_as};
pub use feed::{FeedEvent, Session, bar_events, base, in_session, session_end};
#[cfg(any(test, feature = "test-support"))]
pub use get::age_cursor;
pub use get::{
    DEFAULT_LIMIT, MAX_LIMIT, Page, answer, got, held_spans, next_page, page, quote_row,
    schema as answer_schema,
};
pub use plugin::{
    bars_cap, book_scope, capacity, capped, declared_options, home as plugin_home, offer, options,
    sampled, seat, seats,
};
#[cfg(any(test, feature = "test-support"))]
pub use read::{bars_answer, held_bars_at, native_answer, netted, priced_answer, read_over};
pub use read::{
    class_of, held_bars, net_book_ts, read_net, reason, sole_body, sole_part, stated_gaps, unit,
};
pub(crate) use read::{facts, instrument};
pub use stream::{
    Composed, Feed, TickEvent, TickRx, TickTx, WeakTickTx, conflates, schema as stream_schema,
    streamed, tick_channel,
};

/// What one hub registers: fresh sources and the arms ([`Vendors::seat`]).
type Seat = (Vec<Arc<dyn plugin::Source>>, Vec<Arc<dyn plugin::VenueArm>>);

/// The sources and venue arms the kernel registers: what every hub it boots
/// holds, each source made fresh for that hub. A clone is the same handle, so
/// a [`Vendors::swap`] reaches every holder.
#[derive(Clone, Default)]
pub struct Vendors(Arc<RwLock<Registered>>);

/// What one [`Vendors`] handle holds.
#[derive(Clone, Default)]
struct Registered {
    /// Each source's id and its maker.
    makers: Vec<(&'static str, plugin::Make)>,
    arms: Vec<Arc<dyn plugin::VenueArm>>,
    /// Each linking venue's verdict on a candidate.
    auths: Vec<Arc<dyn plugin::Auth>>,
    /// The kernel's maker of a source's Python worker.
    workers: Option<plugin::Workers>,
    ties: &'static Ties,
    /// Each hub booted on this handle, enrolled with its seat ([`Hub::boot`]).
    hubs: Vec<std::sync::Weak<Hub>>,
    /// Each source of a plugin the kernel refused, with the refusal ([`Vendors::refuse`]).
    refused: Vec<(ProviderId, String)>,
}

impl Registered {
    /// Fresh sources and the arms: what one hub registers.
    fn seat(&self) -> Seat {
        (
            self.makers.iter().map(|(_, make)| make()).collect(),
            self.arms.clone(),
        )
    }

    /// `sources` joined to these makers, each id once: their facts, for
    /// [`plugin::swap`] to admit.
    fn join(&mut self, sources: Vec<plugin::Make>) -> Result<Vec<&'static plugin::Facts>, String> {
        let mut facts = Vec::new();
        for make in sources {
            let made = make().facts();
            ProviderId::register(made.id)?;
            if self.makers.iter().any(|(id, _)| *id == made.id) {
                return Err(format!("source {}: registered twice", made.id));
            }
            self.makers.push((made.id, make));
            facts.push(made);
        }
        Ok(facts)
    }
}

impl Vendors {
    /// In this crate's own tests, the moved plugins' sources, arms and auths
    /// (dev-dependencies) through [`Self::add`]; none otherwise.
    ///
    /// # Panics
    /// [`Self::add`] refusing them.
    #[must_use]
    pub fn builtin() -> Self {
        #[cfg(test)]
        fn made<S: plugin::Source>(make: fn() -> S) -> plugin::Make {
            Arc::new(move || Arc::new(make()))
        }
        let makers: Vec<plugin::Make> = vec![
            #[cfg(test)]
            made(taji_massive::source::Massive::default),
            #[cfg(test)]
            made(taji_ibkr::source::Ibkr::default),
            #[cfg(test)]
            made(taji_alpaca::source::Alpaca::default),
            #[cfg(test)]
            made(taji_fred::source::Fred::default),
            #[cfg(test)]
            made(taji_databento::source::Databento::default),
            #[cfg(test)]
            made(taji_tradestation::source::TradeStation::default),
            #[cfg(test)]
            made(|| taji_tradovate::source::Tradovate),
            #[cfg(test)]
            made(taji_edgar::source::Edgar::default),
            #[cfg(test)]
            made(taji_yahoo::source::Yahoo::default),
            #[cfg(test)]
            made(taji_schwab::source::Schwab::default),
            #[cfg(test)]
            made(taji_robinhood::source::RobinhoodAgentic::default),
        ];
        let arms: Vec<Arc<dyn plugin::VenueArm>> = vec![
            #[cfg(test)]
            Arc::new(taji_alpaca::venue::Arm),
            #[cfg(test)]
            Arc::new(taji_tradestation::venue::Arm),
            #[cfg(test)]
            Arc::new(taji_ibkr::venue::Arm::default()),
            #[cfg(test)]
            Arc::new(taji_tradovate::venue::Arm),
            #[cfg(test)]
            Arc::new(taji_schwab::venue::Arm),
            #[cfg(test)]
            Arc::new(taji_robinhood::venue::Arm),
        ];
        let mut vendors = Self(Arc::new(RwLock::new(Registered {
            ties: ties::build(),
            ..Registered::default()
        })));
        (vendors.add(makers, arms, crate::arms::auths())).unwrap_or_else(|why| panic!("{why}"));
        vendors
    }

    fn held(&self) -> std::sync::RwLockReadGuard<'_, Registered> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn held_mut(&self) -> std::sync::RwLockWriteGuard<'_, Registered> {
        self.0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The order among these vendors' providers where facts leave them equal.
    pub fn ties(&mut self, ties: &'static Ties) {
        self.held_mut().ties = ties;
    }

    /// Each hub's sources' Python workers made by `workers` ([`plugin::Cx::worker`]).
    pub fn workers(&mut self, workers: plugin::Workers) {
        self.held_mut().workers = Some(workers);
    }

    /// One plugin's `sources`, `arms` and `auths`, registered together or not
    /// at all: a refusal leaves these vendors and the facts tables
    /// ([`plugin::admit`], [`crate::venues::admit`]) as they were. One arm a
    /// venue: `Hub::venue` takes the first arm of an id, so a second would be
    /// handed the first's login.
    ///
    /// # Errors
    /// A second source, arm or auth of one id; a source id
    /// [`ProviderId::register`] or an arm id [`Venue::check_id`] refuses; an
    /// arm id that is a provider's word, not a venue's, unless these sources
    /// hold it; facts another source holds; venue facts
    /// [`crate::venues::admit`] refuses; an auth whose venue declares no link;
    /// an arm whose admitted facts declare a link with no auth of its id.
    pub fn add(
        &mut self,
        sources: Vec<plugin::Make>,
        arms: Vec<Arc<dyn plugin::VenueArm>>,
        auths: Vec<Arc<dyn plugin::Auth>>,
    ) -> Result<(), String> {
        let mut held = self.held_mut();
        let mut next = held.clone();
        let facts = next.join(sources)?;
        let mut declared = Vec::new();
        for arm in arms {
            let id = arm.id();
            Venue::check_id(id)?;
            if crate::venues::provider_only(id) && !facts.iter().any(|made| made.id == id) {
                return Err(format!("venue {id}: {id} is a data provider's word"));
            }
            if next.arms.iter().any(|a| a.id() == id) {
                return Err(format!("venue {id}: registered twice"));
            }
            declared.push((id, arm.facts()));
            next.arms.push(arm);
        }
        for auth in auths {
            let id = auth.id();
            let facts = (declared.iter().find(|(arm, _)| *arm == id))
                .map(|(_, facts)| *facts)
                .or_else(|| Venue::from_wire(id).map(crate::venues::facts));
            if facts.is_none_or(|facts| facts.link.is_none()) {
                return Err(format!("auth {id}: its venue declares no link"));
            }
            if next.auths.iter().any(|a| a.id() == id) {
                return Err(format!("auth {id}: registered twice"));
            }
            next.auths.push(auth);
        }
        for (id, facts) in crate::venues::admissible(&declared)? {
            if facts.link.is_some() && !next.auths.iter().any(|auth| auth.id() == id) {
                return Err(format!("venue {id}: declares a link and registers no auth"));
            }
        }
        plugin::admissible(&facts)?;
        // Venues first: a source's facts admitted alone make a venue of its id
        // read as a provider's word (`venues::provider_only`, which reads the
        // two tables in the other order), its rows skipped.
        crate::venues::admit(&declared)?;
        plugin::admit(&facts)?;
        // Last, so a refused plugin's arm names no venue; `check_id` passed.
        for (id, _) in &declared {
            Venue::register(id)?;
        }
        *held = next;
        Ok(())
    }

    /// Takes `out`'s sources away and adds `sources`, facts included
    /// ([`plugin::swap`]), all or nothing: a refusal leaves the makers, the
    /// facts table and every hub as they were. Then, outside the lock, every
    /// live hub booted on this handle unseats each of `out`
    /// ([`Hub::unseat_source`]) and seats each of `sources`, made fresh for it
    /// ([`Hub::seat_source`]): an update is both.
    ///
    /// # Errors
    /// A second source of one id; a source id [`ProviderId::register`]
    /// refuses; facts another source holds.
    pub fn swap(&self, out: &[&str], sources: Vec<plugin::Make>) -> Result<(), String> {
        let mut held = self.held_mut();
        let mut next = held.clone();
        next.makers.retain(|(id, _)| !out.contains(id));
        let makes = sources.clone();
        let facts = next.join(sources)?;
        plugin::swap(out, &facts)?;
        held.makers = next.makers;
        let hubs: Vec<Arc<Hub>> = (held.hubs.iter())
            .filter_map(std::sync::Weak::upgrade)
            .collect();
        drop(held);
        for hub in hubs {
            for id in out {
                if let Some(p) = ProviderId::from_wire(id) {
                    hub.unseat_source(p, &format!("the {id} source was taken out"));
                }
            }
            for make in &makes {
                hub.seat_source(make());
            }
        }
        Ok(())
    }

    /// The vendors of these `sources` and `arms`, each source made as itself,
    /// through [`Self::add`]'s checks. Tests only.
    ///
    /// # Panics
    /// A second source or arm of one id.
    #[cfg(test)]
    pub(crate) fn of(
        sources: Vec<Arc<dyn plugin::Source>>,
        arms: Vec<Arc<dyn plugin::VenueArm>>,
    ) -> Self {
        let makers = (sources.into_iter())
            .map(|source| Arc::new(move || source.clone()) as plugin::Make)
            .collect();
        let mut vendors = Self::default();
        vendors
            .add(makers, arms, Vec::new())
            .expect("one source and one arm an id");
        vendors
    }

    /// The arm registered for venue `id`.
    #[must_use]
    pub fn venue(&self, id: &str) -> Option<Arc<dyn plugin::VenueArm>> {
        self.held().arms.iter().find(|arm| arm.id() == id).cloned()
    }

    /// The auth registered for venue `id`.
    #[must_use]
    pub fn auth(&self, id: &str) -> Option<Arc<dyn plugin::Auth>> {
        self.held()
            .auths
            .iter()
            .find(|auth| auth.id() == id)
            .cloned()
    }

    /// `p`'s source unseated on every hub booted after: its plugin was refused for `why`.
    pub fn refuse(&mut self, p: ProviderId, why: String) {
        self.held_mut().refused.push((p, why));
    }

    /// Fresh sources and the arms: what one hub registers.
    #[must_use]
    pub fn seat(&self) -> Seat {
        self.held().seat()
    }

    /// These vendors' providers and what each is seated on, in registration order.
    #[must_use]
    pub fn seats(&self) -> Vec<(ProviderId, taji_plugin::vendor::Seat)> {
        (self.held().makers.iter())
            .filter_map(|(id, _)| {
                let p = ProviderId::from_wire(id)?;
                Some((p, seat(p)?))
            })
            .collect()
    }

    /// [`capped`] of these vendors' providers alone.
    #[must_use]
    pub fn capped(
        &self,
    ) -> Vec<(
        ProviderId,
        &'static taji_brokerage::data_request::ProviderCap,
    )> {
        let held = self.held();
        (capped().into_iter())
            .filter(|(p, _)| held.makers.iter().any(|(id, _)| *id == p.wire()))
            .collect()
    }

    /// A fresh source of `p`, where one is registered.
    fn make(&self, p: ProviderId) -> Option<Arc<dyn plugin::Source>> {
        (self.held().makers.iter())
            .find(|(id, _)| *id == p.wire())
            .map(|(_, make)| make())
    }
}

/// Each of `sources`' facts admitted ([`plugin::admit`]): no hub holds a
/// source the facts table lacks.
///
/// # Panics
/// A source whose id another source's facts hold: a boot defect, as two
/// plugins on one claim are.
fn facts_of(sources: &[Arc<dyn plugin::Source>]) {
    let facts: Vec<_> = sources.iter().map(|source| source.facts()).collect();
    if let Err(e) = plugin::admit(&facts) {
        panic!("{e}");
    }
}

/// How many events one upstream buffers per consumer. A closed 1m bar is one
/// event a minute and a forming republish is at most one a second, so this is a
/// full RTH session of closed bars and four minutes of forming ones — room for
/// a consumer that drains on its own minute cadence, which the runner does.
const DEPTH: usize = 512;

use taji_plugin::vendor::read::h24_bounds;
pub use taji_plugin::vendor::read::{extended_bounds, session_bounds};

/// The trade session of the `class` item `symbol` that `now` falls in ([`feed::trade_session`]).
#[must_use]
pub fn trade_session(symbol: &str, class: InstrumentClass, now: i64) -> Option<Session> {
    feed::trade_session(symbol, class, jiff::Timestamp::from_second(now).ok()?)
}

/// The `(open, close)` of an equity's `session` on the day `time` falls in:
/// the pre-market the extended open to the regular open, the post-market the
/// regular close to the extended close, `24h` the 24/5 day ([`h24_bounds`]).
#[must_use]
pub fn equity_bounds(session: EquitySession, time: i64) -> Option<(i64, i64)> {
    match session {
        EquitySession::Regular => session_bounds(time),
        EquitySession::Extended => extended_bounds(time),
        EquitySession::H24 => h24_bounds(time),
        EquitySession::Pre => Some((extended_bounds(time)?.0, session_bounds(time)?.0)),
        EquitySession::Post => Some((session_bounds(time)?.1, extended_bounds(time)?.1)),
    }
}

/// Each New York date's `session` bounds from `from`'s date to `to`'s
/// ([`equity_bounds`] at the date's noon), cut to `[from, to)`, in time
/// order; `24h` the span whole.
#[must_use]
pub fn windows(session: EquitySession, (from, to): (i64, i64)) -> Vec<(i64, i64)> {
    if session == EquitySession::H24 {
        return vec![(from, to)];
    }
    let date = |t: i64| {
        let ts = jiff::Timestamp::from_second(t).ok()?;
        Some(ts.in_tz("America/New_York").ok()?.date())
    };
    let (Some(mut day), Some(last)) = (date(from), date(to)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    while day <= last {
        let noon = (day.at(12, 0, 0, 0).in_tz("America/New_York")).map(|at| at.timestamp());
        if let Some((open, close)) = noon
            .ok()
            .and_then(|t| equity_bounds(session, t.as_second()))
            && open.max(from) < close.min(to)
        {
            out.push((open.max(from), close.min(to)));
        }
        let Ok(next) = day.tomorrow() else {
            break;
        };
        day = next;
    }
    out
}

/// Whether a tick at `secs` is in an equity's `session`: regular closes
/// inclusive, so a 16:00:00 closing print is regular; `24h` is every
/// instant, as [`store::cut`] reads it: a tick a `24h` read was answered with
/// is kept even where [`equity_bounds`] puts no trading day (a weekend print).
#[must_use]
pub fn in_equity_session(session: EquitySession, secs: i64) -> bool {
    let Ok(ts) = jiff::Timestamp::from_second(secs) else {
        return false;
    };
    match session {
        EquitySession::Regular => feed::in_session(ts),
        EquitySession::H24 => true,
        session => {
            equity_bounds(session, secs).is_some_and(|(open, close)| (open..close).contains(&secs))
        }
    }
}

/// The `[open, close)` of the session of the `class` item `symbol` that `time` falls in, the one
/// its chart counts intraday bars from: an equity's `session`
/// ([`equity_bounds`]); a future's `Regular` its
/// calendar's RTH on `time`'s New York date; an option's `Extended`
/// [`calendar::option_extended`] (an index option's to Cboe's 17:00 Curb end,
/// any other's 07:30 to 16:15 ET); a pair's forex day
/// ([`calendar::forex_day`]); else its [`trade_session`] (an option's
/// regular one, to 16:15 ET for an index or ETF option, an index's to 16:10).
/// `None` outside one.
#[must_use]
pub fn chart_session(
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
    time: i64,
) -> Option<(i64, i64)> {
    let span = match class {
        InstrumentClass::Equity => equity_bounds(session, time),
        InstrumentClass::Future if session == EquitySession::Regular => {
            let cal = SessionCalendar::of_class(class, symbol)?;
            let rth = calendar::session_at(cal, jiff::Timestamp::from_second(time).ok()?)?;
            Some((rth.open.as_second(), rth.close.as_second()))
        }
        InstrumentClass::Option if session == EquitySession::Extended => {
            let at = jiff::Timestamp::from_second(time).ok()?;
            let day = calendar::session_at(SessionCalendar::UsEquities, at)?;
            let (open, close) = calendar::option_extended(symbol, day.date)?;
            Some((open.as_second(), close.as_second()))
        }
        InstrumentClass::Forex => {
            let day = calendar::forex_day(jiff::Timestamp::from_second(time).ok()?)?;
            Some((day.open.as_second(), day.close.as_second()))
        }
        _ => trade_session(symbol, class, time).map(|s| (s.open, s.close)),
    }?;
    (span.0..span.1).contains(&time).then_some(span)
}

/// Each instant's [`chart_session`] open, the session held across calls so a
/// run of bars inside one costs one calendar read: what
/// [`taji_types::aggregate_from`] takes.
pub fn session_opens(
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
) -> impl FnMut(i64) -> Option<i64> + '_ {
    let mut held: Option<(i64, i64)> = None;
    move |time| {
        if !held.is_some_and(|(open, close)| (open..close).contains(&time)) {
            held = chart_session(symbol, class, session, time);
        }
        held.map(|(open, _)| open)
    }
}

/// Whether `symbol`'s minute at `time` counts toward its bars above 1m: an
/// option's, an index's or a pair's inside its [`chart_session`], a future's
/// in `Regular` inside its RTH. A pair's tape holds its weekend's prints and a
/// future's its whole Globex session, and in an epoch bucket such a print
/// would sit out of order, past the close its bar is knowable at.
#[must_use]
pub fn counted(symbol: &str, class: InstrumentClass, session: EquitySession, time: i64) -> bool {
    let cut = match class {
        InstrumentClass::Option | InstrumentClass::Index | InstrumentClass::Forex => true,
        InstrumentClass::Future => session == EquitySession::Regular,
        _ => false,
    };
    !cut || chart_session(symbol, class, session, time).is_some()
}

/// `rows` of `symbol` aggregated to `tf`: intraday, the [`counted`] minutes,
/// each bucket from its [`chart_session`]'s open.
#[must_use]
pub fn aggregate_session(
    rows: &[OHLCV],
    tf: Timeframe,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
) -> Vec<OHLCV> {
    let kept: Vec<OHLCV>;
    let rows = if tf.is_intraday() {
        kept = rows
            .iter()
            .filter(|bar| counted(symbol, class, session, bar.time))
            .copied()
            .collect();
        &kept
    } else {
        rows
    };
    taji_types::aggregate_from(rows, tf, session_opens(symbol, class, session))
}

/// [`aggregate_session`] of a read's `rows` from `from`, less the bar `from`
/// falls inside: that one began before the rows do.
pub(crate) fn whole_from(
    rows: &[OHLCV],
    from: i64,
    tf: Timeframe,
    (symbol, class, session): On<'_>,
) -> Vec<OHLCV> {
    let mut bars = aggregate_session(rows, tf, symbol, class, session);
    bars.retain(|bar| bar.time >= from);
    bars
}

/// The start of the `tf` bar of `symbol` that `time` falls in, an intraday one
/// counted from its [`chart_session`]'s open.
#[must_use]
pub fn bar_start(
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
    time: i64,
    tf: Timeframe,
) -> i64 {
    match chart_session(symbol, class, session, time) {
        Some((open, _)) => taji_types::bar_start_from(time, tf, open),
        None => taji_types::bar_start(time, tf),
    }
}

/// The start of the bar after the `tf` one, no intraday size, starting at
/// `start`: [`Timeframe::seconds`] is a month's or a year's nominal length.
pub(crate) fn next_start(start: i64, tf: Timeframe) -> i64 {
    let mut next = start + tf.seconds();
    while taji_types::bar_start(next, tf) == start {
        next += 86_400;
    }
    taji_types::bar_start(next, tf)
}

/// Whether `symbol` trades at `now` ([`feed::trade_live`]).
#[must_use]
pub fn trade_live(symbol: &str, class: InstrumentClass, now: i64) -> bool {
    jiff::Timestamp::from_second(now).is_ok_and(|ts| feed::trade_live(symbol, class, ts))
}

/// Whether `now` is in US equities' overnight session
/// ([`taji_brokerage::calendar::overnight`]).
#[must_use]
pub fn overnight(now: i64) -> bool {
    jiff::Timestamp::from_second(now).is_ok_and(taji_brokerage::calendar::overnight)
}

/// Whether the `tf` bar of `symbol` stamped `bar_time` shows forming at
/// `now`: an intraday one until it is knowable ([`store::knowable::bar`], a
/// session-short last bucket at the session's close), a coarser one as
/// [`feed::forming`] says (a daily one until its [`session_end`]).
#[must_use]
pub fn shown_forming(
    symbol: &str,
    class: InstrumentClass,
    tf: Timeframe,
    session: EquitySession,
    bar_time: i64,
    now: i64,
) -> bool {
    if tf.is_intraday() {
        return store::knowable::bar(tf, symbol, class, session, bar_time) > now;
    }
    jiff::Timestamp::from_second(now).is_ok_and(|ts| feed::forming(symbol, class, tf, bar_time, ts))
}

/// `bars` as the vendor answered `ask`, each volume [`taji_types::px::count`]ed
/// (a vendor's fraction of a share or contract rounded), each vwap at the
/// store's places ([`store::db::price_places`]), and every figure one the
/// store holds.
///
/// # Errors
/// [`TradingError::Vendor`] naming the first bar with a figure the store
/// cannot hold, a negative volume included.
fn storable(ask: &HistoryAsk, mut bars: Vec<OHLCV>) -> Result<Vec<OHLCV>, TradingError> {
    let coin = ask.item.class() == Some(InstrumentClass::Crypto);
    let symbol = ask.item.key();
    for bar in &mut bars {
        // A negative volume is left for `unfit` to refuse by name.
        bar.volume = taji_types::px::count(&symbol, bar.volume, coin).unwrap_or(bar.volume);
        bar.vwap = bar.vwap.map(store::db::price_places);
    }
    if let Some((bar, field)) = bars.iter().find_map(|bar| {
        taji_brokerage::read::unfit([bar.open, bar.high, bar.low, bar.close, bar.volume])
            .map(|field| (bar, field))
    }) {
        let unpriced = taji_brokerage::read::Unpriced {
            series: 0,
            open: bar.time * 1_000_000,
            field,
        };
        return Err(TradingError::Vendor(unpriced.reason(&symbol)));
    }
    Ok(bars)
}

/// A vendor's `bars` at `timeframe` as `ask`'s series holds them, at its tier.
///
/// A keyed source may stamp a daily bar at ET midnight; the store keys it at UTC
/// midnight, so the stored and fetched copies of a day meet on one key.
/// `snap`, not `enforce`: an unmeasured vendor stamp heals and warns rather
/// than panicking a debug kernel.
/// A tape wider than the session (SIP's pre and post minutes, an index's or an
/// option's past its close) is cut here ([`store::cut`]), so a series holds one session's bars
/// and nothing reads it wider. A future or a pair keeps its whole tape at 30m
/// and finer; an hour tier keeps its own bars alone ([`hour_bar`]).
fn shaped(
    ask: &HistoryAsk,
    provider: ProviderId,
    class: InstrumentClass,
    mut bars: Vec<OHLCV>,
    timeframe: Timeframe,
) -> Vec<OHLCV> {
    let interval = Interval::of_item(ask.timeframe, &ask.item);
    let tier = interval.timeframe();
    // A vendor's hour bars count from the session's open, off the UTC grid.
    if !matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour) {
        taji_types::snap_canonical(&mut bars, timeframe, provider.wire());
    }
    let mut bars = if interval.is_intraday() {
        store::cut(bars, &ask.item.key(), class, ask.session)
    } else {
        bars
    };
    bars.sort_by_key(|bar| bar.time);
    let symbol = ask.item.key();
    // A native tier drops the minutes a fold would not count (an option's
    // 08:40 or 16:10 bar), so asked native or folded it holds the same bars.
    let mut bars = if timeframe != tier {
        aggregate_session(&bars, tier, &symbol, class, ask.session)
    } else if tier.is_intraday() && tier != feed::base(tier) {
        bars.into_iter()
            .filter(|bar| counted(&symbol, class, ask.session, bar.time))
            .collect()
    } else {
        bars
    };
    if interval.is_hours() {
        bars.retain(|bar| hour_bar((&symbol, class, ask.session), tier, bar.time));
    }
    bars
}

/// Whether a `tf` bar stamped `t` is one of an hour tier's own: a bar on
/// another grid (09:00 for 09:30) is a different bar, and one outside every
/// session (a consolidated feed's 23:00 hour, a free source's week-end futures hours, a pair's
/// weekend hours) is no chart's.
fn hour_bar((symbol, class, session): On<'_>, tf: Timeframe, t: i64) -> bool {
    chart_session(symbol, class, session, t).is_some()
        && bar_start(symbol, class, session, t, tf) == t
}

/// The item a series is of, and the session it is read in: what an hour
/// tier's grid turns on ([`bar_start`]).
pub type On<'a> = (&'a str, InstrumentClass, EquitySession);

/// `on` in the session its `interval` series is stored under ([`EquitySession::tape`]).
fn tape(on: On<'_>, interval: Interval) -> On<'_> {
    (on.0, on.1, on.2.tape(on.1, interval.timeframe()))
}

/// The start of the `interval` bar holding `t` on `on`: an hour tier's counted
/// from its session's open ([`bar_start`]), any other's on the clock's grid.
fn tier_floor(on: On<'_>, interval: Interval, t: i64) -> i64 {
    let tf = interval.timeframe();
    if interval.is_hours() {
        bar_start(on.0, on.1, on.2, t, tf)
    } else {
        t - t.rem_euclid(tf.seconds())
    }
}

/// The first `interval` bar start of `on` at or after `t` ([`tier_floor`]).
fn tier_ceil(on: On<'_>, interval: Interval, t: i64) -> i64 {
    if !interval.is_hours() {
        return ceil_to(t, interval.timeframe().seconds());
    }
    let start = tier_floor(on, interval, t);
    if start == t {
        return t;
    }
    // A bar the close cuts short ends there: no bar starts before the next open.
    let next = start + interval.timeframe().seconds();
    match chart_session(on.0, on.1, on.2, t) {
        Some((_, close)) if close < next => close,
        _ => next,
    }
}

/// What a pull fetched at `at_utc` makes of `span`, as [`serve`] and its merge
/// make it: the rows it stores and the span they hold, no period not yet closed.
///
/// # Errors
/// A bar with a figure the store cannot hold.
fn pull_piece(
    ask: &HistoryAsk,
    provider: ProviderId,
    grants: &grants::Grants,
    bars: Vec<OHLCV>,
    timeframe: Timeframe,
    at_utc: i64,
    span: (i64, i64),
) -> Result<(Vec<OHLCV>, (i64, i64)), String> {
    let class = ask.class().map_err(|e| e.to_string())?;
    let interval = Interval::of_item(ask.timeframe, &ask.item);
    let bars =
        storable(ask, shaped(ask, provider, class, bars, timeframe)).map_err(|e| e.to_string())?;
    let symbol = ask.item.key().to_uppercase();
    let on = (symbol.as_str(), class, ask.session);
    let span = (
        span.0,
        held_to(provider, on, interval, grants, span.1, at_utc),
    );
    let span = (
        span.0,
        returned_through(
            on,
            interval.timeframe(),
            provider,
            grants,
            span,
            &bars,
            at_utc,
        ),
    );
    Ok((
        bars.into_iter()
            .filter(|bar| (span.0..span.1).contains(&bar.time))
            .collect(),
        span,
    ))
}

/// The store's algorithm, with the vendor handed in: the stored span first, the
/// gaps of the ask against `held` alone from `fetch` ([`pieces`]), each piece
/// merged into the series as it lands.
///
/// Fetches of one series run at once unless they share a piece: a miss claims
/// its pieces ([`store::Fetching`]) for its vendor calls, and an ask whose piece
/// is in flight waits for that fetch, reads again and buys only what is still
/// uncovered; a piece still queued is fetched again. A merge takes the series'
/// short merge lock, re-reads what is stored, checks the overlap against it,
/// and queues the union.
///
/// `now` is a parameter rather than the clock because what may be STORED turns
/// on it: a bar still forming is answered and never committed.
///
/// A piece refused as rate limited after an earlier one landed, or a first one
/// where the store holds bars inside the ask, answers what is stored, with
/// `rest_after` saying when the rest may be asked; a piece whose pages were
/// refused part way keeps the pages that landed.
///
/// `refresh` asks the vendor for the ask's window whatever is held, and its
/// copy wins there: the daily closer's re-ask of a day first answered empty.
///
/// # Errors
/// The vendor's own refusal, the store's words on a write that failed, or
/// [`TradingError::FetchFirst`] where a metered vendor restated the overlap.
#[allow(clippy::too_many_arguments)]
pub async fn serve<F: Future<Output = Result<Vec<OHLCV>, TradingError>>>(
    ask: &HistoryAsk,
    provider: ProviderId,
    grants: &grants::Grants,
    store: &Store,
    paid: &Paid,
    now: i64,
    vendor: (Option<String>, Option<String>),
    refresh: bool,
    fetch: impl Fn(Timeframe, i64, i64) -> F,
) -> Result<History, TradingError> {
    let class = ask.class()?;
    // Below the peel a future's view is its tape: a stray `Regular` must not
    // cut what is stored.
    let ask = &HistoryAsk {
        session: ask.session.tape(class, ask.timeframe),
        ..ask.clone()
    };
    let interval = Interval::of_item(ask.timeframe, &ask.item);
    // The series is held at the read's tier and a 15m or a 2h read folds from
    // it on the way out. The vendor is asked at `base`, folded to the tier
    // before the write where it is finer.
    let tier = interval.timeframe();
    let base = fetched(provider, class, ask.session, interval);
    let key = Series {
        symbol: ask.item.key().to_uppercase(),
        class,
        interval,
        adjustment: ask.adjustment,
        provider,
        session: ask.session,
    };
    let lock = store.series_lock(&key);
    let unread = |e: ReadError| TradingError::Config(read::reason(&e).to_string());
    let fetching = store.fetching(&key);
    // The series as found under the read lock: while the claim holds, no
    // other fetch writes inside the ask, and a merge over held rows re-reads
    // them under its own.
    let (pieces, _claim, series) = loop {
        let busy = {
            // Held only for the read: a series is rewritten whole, and a read
            // beside that write would see part of it. A claim ends with its
            // serve: a piece it queued and not yet landed is fetched again.
            let _read = lock.lock().await;
            let looked = fetching.ended();
            let series = found(ask, Some(provider), store);
            if !refresh
                && let Some(cached) =
                    held_of(ask, series.as_ref(), Some(provider), store).map_err(unread)?
            {
                return Ok(cached);
            }
            let pieces = asked_pieces(ask, provider, grants, series.as_ref(), store, now, refresh)?;
            if pieces.is_empty() {
                break (pieces, None, series);
            }
            match fetching.claim(&pieces) {
                Ok(claim) if fetching.ended() == looked => break (pieces, Some(claim), series),
                Ok(_) => continue,
                Err(busy) => busy,
            }
        };
        // That fetch has ended once its lock is free: read again.
        drop(busy.lock().await);
    };
    // Every session's spans: a piece none of them reaches is merged unread.
    let mut whole = series
        .clone()
        .or_else(|| store.find_id(&store::series_id(&key)));
    let shape = |bars, timeframe| shaped(ask, provider, class, bars, timeframe);
    let on = (key.symbol.as_str(), class, ask.session);
    let ceiling = reach(on, interval, ceiling(provider, class, grants, now));
    let fetch = |timeframe, from, to| {
        let asked = fetch(
            timeframe,
            from,
            vendor_end(on, interval, timeframe, to, ceiling),
        );
        async move {
            match asked.await {
                Ok(bars) => storable(ask, shape(bars, timeframe)),
                Err(TradingError::RateLimitedPart {
                    retry_after_ms,
                    bars,
                    from,
                }) => {
                    let mut bars = shape(bars, timeframe);
                    // A folded bar before the tier's first whole one holds
                    // only the minutes that landed.
                    let from = if timeframe == tier {
                        from
                    } else {
                        let whole = tier_ceil(on, interval, from);
                        bars.retain(|bar| bar.time >= whole);
                        whole
                    };
                    Err(TradingError::RateLimitedPart {
                        retry_after_ms,
                        bars: storable(ask, bars)?,
                        from,
                    })
                }
                Err(e) => Err(e),
            }
        }
    };

    let merge = Merge {
        ask,
        key: &key,
        store,
        grants,
        now,
        ceiling,
        vendor: &vendor,
        held: match &series {
            Some(p) if !refresh => p.held(),
            _ => &[],
        },
        refresh,
    };
    let mut answered: BTreeMap<i64, OHLCV> = BTreeMap::new();
    let mut last: Option<Provenance> = None;
    let mut rest_after = None;
    let mut spent = None;
    let rest = |retry_after_ms: u64| now.saturating_add(retry_after_ms.div_ceil(1000) as i64);
    // Everything the vendor could answer is held; the part past the ceiling
    // is not out yet.
    let from_store = pieces.is_empty();
    // What is held answers the ask outside the pieces; each merge answers its own.
    if let Some((p, rows)) = stored_inside(ask, &key, series.as_ref(), store) {
        answered.extend(rows.into_iter().map(|bar| (bar.time, bar)));
        if from_store {
            last = Some(p);
        }
    }
    for (from, to) in pieces {
        log::info!(
            "hub: {} bars {} {base} asks {from}..{to}",
            provider.wire(),
            key.symbol
        );
        let (from, bars, cut) = match fetch(base, from, to).await {
            Ok(bars) => (from, bars, false),
            // The pages that landed are a piece of their own; the rest
            // waits for `rest_after`.
            Err(TradingError::RateLimitedPart {
                retry_after_ms,
                bars,
                from: landed,
            }) => {
                rest_after = Some(rest(retry_after_ms));
                (landed.max(from), bars, true)
            }
            Err(TradingError::RateLimited { retry_after_ms }) if last.is_some() => {
                rest_after = Some(rest(retry_after_ms));
                break;
            }
            Err(TradingError::RateLimited { retry_after_ms }) => {
                let Some((p, rows)) = stored_inside(ask, &key, series.as_ref(), store) else {
                    return Err(TradingError::RateLimited { retry_after_ms });
                };
                answered.extend(rows.into_iter().map(|bar| (bar.time, bar)));
                last = Some(p);
                rest_after = Some(rest(retry_after_ms));
                break;
            }
            Err(e) => return Err(e),
        };
        // What was paid is told once, on the first piece the ask stored.
        let cost = if last.is_some() {
            Decimal::ZERO
        } else {
            paid.cost_usd
        };
        if let Some(merged) = merge
            .merged(&lock, (from, to), &bars, whole.as_ref(), cut)
            .await?
        {
            // Answered now, written behind.
            store.extend(merged.write).map_err(TradingError::Config)?;
            answered.extend(merged.union.into_iter().map(|bar| (bar.time, bar)));
            whole = Some(merged.answered.clone());
            last = Some(merged.answered);
            spent = spent.or((cost > Decimal::ZERO).then_some(cost));
        } else {
            // The vendor told the overlap differently: a split or a
            // correction. The ask's window is fetched again outside the merge
            // lock and REPLACES the series.
            let window = (ask.from, ask.to.min(ceiling));
            let restated = fetch(base, window.0, window.1).await.map_err(|e| match e {
                TradingError::RateLimitedPart { retry_after_ms, .. } => {
                    TradingError::RateLimited { retry_after_ms }
                }
                e => e,
            })?;
            let (p, union) = merge.replaced(lock.lock().await, window, &restated)?;
            answered = union.into_iter().map(|bar| (bar.time, bar)).collect();
            last = Some(p);
            spent = spent.or((cost > Decimal::ZERO).then_some(cost));
            break;
        }
        if rest_after.is_some() {
            break;
        }
    }
    let rows: Vec<OHLCV> = answered
        .into_values()
        .filter(|bar| (ask.from..ask.to).contains(&bar.time))
        .collect();
    let rows = if ask.timeframe == tier {
        rows
    } else {
        whole_from(&rows, ask.from, ask.timeframe, on)
    };
    if let Some(p) = &mut last {
        store.pulled(p);
    }
    let mut answer = match &last {
        Some(p) if from_store => answer_of(p, rows, "cache".to_string()),
        Some(p) => answer_of(p, rows, provider.wire().to_string()),
        // Nothing held and nothing the vendor could be asked yet.
        None => History {
            rows,
            source: provider.wire().to_string(),
            adjustment: None,
            dataset_id: None,
            provenance: None,
            rest_after: None,
            spent: None,
        },
    };
    answer.rest_after = rest_after;
    answer.spent = spent;
    Ok(answer)
}

/// One ask's vendor calls, each a pull of its series naming the buy's buyer;
/// what was paid goes on the first, taken off the buy's reservation as its row
/// is written.
pub(crate) struct SeriesPulls<'a> {
    ask: &'a HistoryAsk,
    provider: ProviderId,
    store: Store,
    dataset: String,
    interval: Interval,
    paid: Paid,
    priced: std::sync::atomic::AtomicBool,
    now: i64,
    vendor: (Option<String>, Option<String>),
}

impl<'a> SeriesPulls<'a> {
    pub(crate) fn new(
        ask: &'a HistoryAsk,
        provider: ProviderId,
        store: &'a Store,
        paid: &Paid,
        now: i64,
        vendor: (Option<String>, Option<String>),
    ) -> Result<Self, TradingError> {
        let interval = Interval::of_item(ask.timeframe, &ask.item);
        Ok(Self {
            ask,
            provider,
            store: store.buying(paid.buyer.as_ref()),
            dataset: store::series_id(&Series {
                symbol: ask.item.key().to_uppercase(),
                class: ask.class()?,
                interval,
                adjustment: ask.adjustment,
                provider,
                session: ask.session,
            }),
            interval,
            paid: paid.clone(),
            priced: std::sync::atomic::AtomicBool::new(false),
            now,
            vendor,
        })
    }

    /// The vendor call `op` over `[from, to)` at `timeframe`, begun.
    fn begin(
        &self,
        op: &str,
        timeframe: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<store::Pull, TradingError> {
        let first = !self.priced.swap(true, std::sync::atomic::Ordering::Relaxed);
        let cost_usd = if first {
            self.paid.cost_usd
        } else {
            Decimal::ZERO
        };
        let mut pull = self
            .store
            .pull_held(
                &self.pull_ask(timeframe, from, to, cost_usd),
                self.paid.reserved.as_deref(),
            )
            .map_err(TradingError::Config)?;
        pull.call(serde_json::json!({ "op": op }));
        Ok(pull)
    }

    /// A vendor call over `[from, to)` at `timeframe`, as the log words it.
    fn pull_ask(
        &self,
        timeframe: Timeframe,
        from: i64,
        to: i64,
        cost_usd: Decimal,
    ) -> store::PullAsk<'_> {
        store::PullAsk {
            at_utc: self.now,
            provider: self.provider.wire(),
            product: DataProduct::Bars.wire(),
            dataset: &self.dataset,
            ask: self.asked(serde_json::json!({
                "from": from,
                "to": to,
                "timeframe": timeframe.to_string(),
            })),
            cost_usd,
        }
    }

    /// `span`, the ask's words beside it.
    fn asked(&self, mut span: serde_json::Value) -> serde_json::Value {
        span["symbol"] = self.ask.item.key().to_uppercase().into();
        span["class"] = self.ask.class().ok().map(InstrumentClass::wire).into();
        span["interval"] = self.interval.wire().into();
        span["adjustment"] = taji_brokerage::adjustment_word(self.ask.adjustment).into();
        span["session"] = self.ask.session.wire().into();
        span["vendor_dataset"] = self.vendor.0.clone().into();
        span["tier"] = self.vendor.1.clone().into();
        span
    }

    /// `vendor`'s answer to `get_bars_session` over `[from, to)`, as one pull.
    pub(crate) async fn called(
        &self,
        timeframe: Timeframe,
        from: i64,
        to: i64,
        vendor: impl Future<Output = Result<Vec<OHLCV>, impl Into<TradingError>>>,
    ) -> Result<Vec<OHLCV>, TradingError> {
        let pull = self.begin("get_bars_session", timeframe, from, to)?;
        let answer = vendor.await.map_err(Into::into);
        pull.ended(&answer, Vec::len);
        answer
    }

    /// [`Self::called`], the vendor's answer raw and kept on the pull, even where it
    /// does not parse; a metered provider's such answer is read again, not bought
    /// again, unless `refresh`.
    async fn called_raw(
        &self,
        (timeframe, from, to): (Timeframe, i64, i64),
        refresh: bool,
        vendor: impl Future<Output = Result<taji_brokerage::traits::Raw, VendorError>>,
    ) -> Result<Vec<OHLCV>, TradingError> {
        let pulled = store::bars::Pulled {
            timeframe,
            session: (self.ask.class()).map_or(self.ask.session, |c| self.ask.session.vendor(c)),
            span: (from, to),
            now: self.now,
        };
        if products::metered(self.provider) && !refresh {
            let asked = self.pull_ask(timeframe, from, to, Decimal::ZERO);
            let kept = self.store.unparsed(&asked).map_err(TradingError::Config)?;
            if let Some(paid) = kept {
                let then = store::bars::Pulled {
                    now: paid.at_utc,
                    ..pulled
                };
                let bars = store::bars::parse(&paid.format, &[paid.pages], &self.ask.item, then)
                    .map_err(|why| products::not_bought_again(&why))?;
                self.store.parsed(paid.id, bars.len());
                return Ok(bars);
            }
        }
        let mut pull = self.begin("get_bars_session", timeframe, from, to)?;
        let raw = match vendor.await {
            Ok(raw) => raw,
            Err(e) => {
                let e = TradingError::from(e);
                pull.refused(&e);
                return Err(e);
            }
        };
        match store::bars::parse_raw(&raw, &self.ask.item, pulled) {
            Ok(bars) => {
                pull.stored(bars.len(), &raw);
                Ok(bars)
            }
            Err(why) => {
                let e = TradingError::Vendor(why);
                pull.unparsed(&raw, &e);
                Err(e)
            }
        }
    }

    /// Whether the vendor lists the symbol (`probe`'s answer), as one free pull.
    async fn listed(
        &self,
        probe: impl Future<Output = Result<Option<bool>, VendorError>>,
    ) -> Result<Option<bool>, TradingError> {
        let mut pull = self
            .store
            .pull(&store::PullAsk {
                at_utc: self.now,
                provider: self.provider.wire(),
                product: store::pulls::LISTED,
                dataset: &self.dataset,
                ask: self.asked(serde_json::json!({})),
                cost_usd: Decimal::ZERO,
            })
            .map_err(TradingError::Config)?;
        pull.call(serde_json::json!({ "op": "listed" }));
        let answer = probe.await.map_err(TradingError::from);
        pull.ended(&answer, |_| 0);
        answer
    }
}

/// The gaps of `[from, min(to, ceiling))` against `held` (sorted, disjoint):
/// what a vendor is asked. [`gaps`], every held span its own.
pub(crate) fn pieces(
    held: &[(i64, i64)],
    from: i64,
    to: i64,
    overlap: i64,
    ceiling: i64,
) -> Vec<(i64, i64)> {
    gaps(held, held, from, to, (overlap, 0), ceiling)
}

/// The gaps of `[from, min(to, ceiling))` against `held` (sorted, disjoint),
/// gaps less than two `overlap`s apart one piece, asked once; a piece's end
/// touching an `own` span reaches `overlap` into it, the settle and
/// restatement check, and one touching a narrower session's window (in
/// `held`, not `own`, [`store::Provenance::own`]) reaches `settle` into it
/// ([`settle`]): a view widened over a lone one asks little more than the
/// minutes it adds, yet a split between the two fetches is restated.
pub(crate) fn gaps(
    held: &[(i64, i64)],
    own: &[(i64, i64)],
    from: i64,
    to: i64,
    (overlap, settle): (i64, i64),
    ceiling: i64,
) -> Vec<(i64, i64)> {
    let to = to.min(ceiling);
    let mut gaps = Vec::new();
    let mut at = from;
    for &(start, end) in held {
        if start >= to {
            break;
        }
        if start > at {
            gaps.push((at, start));
        }
        at = at.max(end);
    }
    if at < to {
        gaps.push((at, to));
    }
    let mut out: Vec<((i64, i64), i64)> = Vec::new();
    for (a, b) in gaps {
        let reach_a = if own.iter().any(|&(_, end)| end == a) {
            a - overlap
        } else if held.iter().any(|&(_, end)| end == a) {
            a - settle
        } else {
            a
        };
        let reach_b = if own.iter().any(|&(start, _)| start == b) {
            (b + overlap).min(ceiling)
        } else if held.iter().any(|&(start, _)| start == b) {
            (b + settle).min(ceiling)
        } else {
            b
        };
        match out.last_mut() {
            Some((last, end)) if reach_a < last.1 || a - *end < 2 * overlap => {
                (last.1, *end) = (last.1.max(reach_b), b);
            }
            _ => out.push(((reach_a, reach_b), b)),
        }
    }
    out.into_iter().map(|(piece, _)| piece).collect()
}

/// The size `provider` is asked for `class` bars at `interval` in: the tier's
/// own where its row says so ([`ProviderCap::native`]), else 1m, which
/// [`serve`] folds to the tier; an hour tier off its native 1h, else off the
/// 30m tier's size.
///
/// [`ProviderCap::native`]: taji_brokerage::data_request::ProviderCap::native
fn fetched(
    provider: ProviderId,
    class: InstrumentClass,
    session: EquitySession,
    interval: Interval,
) -> Timeframe {
    let native =
        |interval| bars_cap(provider).is_some_and(|cap| cap.native(class, session, interval));
    match interval {
        Interval::OneSecond | Interval::OneMinute | Interval::Daily => interval.timeframe(),
        Interval::Hour | Interval::FourHour => {
            if native(interval) {
                interval.timeframe()
            } else if native(Interval::Hour) {
                Timeframe::OneHour
            } else {
                fetched(provider, class, session, Interval::HalfHour)
            }
        }
        Interval::FiveMinute | Interval::HalfHour if native(interval) => interval.timeframe(),
        Interval::FiveMinute | Interval::HalfHour => Timeframe::OneMinute,
    }
}

/// The furthest a piece of `interval` reaches under `ceiling`: a coarse bar
/// closing past it is not out yet.
fn reach(on: On<'_>, interval: Interval, ceiling: i64) -> i64 {
    match interval {
        Interval::OneMinute | Interval::Daily => ceiling,
        _ => tier_floor(on, interval, ceiling),
    }
}

/// `t` rounded up to a multiple of `secs`.
fn ceil_to(t: i64, secs: i64) -> i64 {
    t + (secs - t.rem_euclid(secs)) % secs
}

/// How long after a bar closes `provider`'s history of `class` holds it under
/// `grants`: its row's clip ([`ProviderCap::clip_s`]), or a delayed plan's
/// lateness and a minute bar more, the later. A plan streaming no bars runs
/// as its class does.
///
/// [`ProviderCap::clip_s`]: taji_brokerage::data_request::ProviderCap::clip_s
fn lateness(provider: ProviderId, class: InstrumentClass, grants: &grants::Grants) -> i64 {
    let clip = bars_cap(provider).map_or(0, |cap| cap.clip_s(class));
    let plan = match grants.access(provider, class, Some(DataProduct::Bars)) {
        Some(Access::History | Access::Refused) => grants.access(provider, class, None),
        access => access,
    };
    match plan {
        Some(Access::Delayed { late_s }) => clip.max(late_s + 60),
        _ => clip,
    }
}

/// How close to `now` `provider` answers bars of `class`: no piece reaches
/// past it. A head piece's overlap runs past the stored start, and a vendor
/// may refuse a future date or publish a bar late; its [`lateness`] stops
/// short of now.
fn ceiling(provider: ProviderId, class: InstrumentClass, grants: &grants::Grants, now: i64) -> i64 {
    now - lateness(provider, class, grants)
}

/// How far past `provider`'s ceiling of `class` a bar of `interval` it answers
/// whole may end: a clip stops a read a minute past what is out (Yahoo's CME
/// delay), so the minute starting before it is whole; unclipped, the ceiling
/// is now or a plan's [`lateness`], inside a minute not yet whole.
fn whole_past(provider: ProviderId, class: InstrumentClass, interval: Interval) -> i64 {
    let clipped = bars_cap(provider).is_some_and(|cap| cap.clip_s(class) > 0);
    match interval {
        Interval::OneMinute if clipped => interval.timeframe().seconds() - 1,
        _ => 0,
    }
}

/// The end of what `provider`'s series of the `class` item `symbol` in `session` at
/// `interval` can hold at `now` under `grants`, as [`serve`] stores it: a span
/// held to here holds all there is.
#[must_use]
pub fn held_through(
    provider: ProviderId,
    on: On<'_>,
    interval: Interval,
    grants: &grants::Grants,
    now: i64,
) -> i64 {
    let on = tape(on, interval);
    let whole = ceiling(provider, on.1, grants, now) + whole_past(provider, on.1, interval);
    complete_before(on, interval.timeframe(), whole)
}

/// The first instant [`held_through`] of `provider`'s intraday series of `class`
/// at `interval` under `grants` reaches `end`, a bar's start: its [`lateness`]
/// after it, less what [`whole_past`] holds whole.
#[must_use]
pub fn held_from(
    provider: ProviderId,
    class: InstrumentClass,
    interval: Interval,
    grants: &grants::Grants,
    end: i64,
) -> i64 {
    end + lateness(provider, class, grants) - whole_past(provider, class, interval)
}

/// Where an answer at `now` under `grants` to a piece of `provider`'s series
/// ending at `to` holds: a minute piece may end at the unrounded ceiling
/// ([`reach`]), and the minute starting before it is answered, so held where
/// whole.
fn held_to(
    provider: ProviderId,
    on: On<'_>,
    interval: Interval,
    grants: &grants::Grants,
    to: i64,
    now: i64,
) -> i64 {
    let to = match interval {
        Interval::OneMinute => tier_ceil(on, interval, to),
        _ => to,
    };
    to.min(held_through(provider, on, interval, grants, now))
}

/// `ask`'s vendor pieces off what `provider`'s series `p` ([`found`]) holds:
/// what [`serve`] fetches, and what [`Hub::many_on`] buys ahead of it. The
/// rows the pieces' merges will read are read here, so a series that does not
/// read fails before any vendor is asked; under `refresh` nothing is held.
fn asked_pieces(
    ask: &HistoryAsk,
    provider: ProviderId,
    grants: &grants::Grants,
    p: Option<&Provenance>,
    store: &Store,
    now: i64,
    refresh: bool,
) -> Result<Vec<(i64, i64)>, TradingError> {
    let interval = Interval::of_item(ask.timeframe, &ask.item);
    let class = ask.class()?;
    if let Some(p) = p {
        let (from, to) = around(ask, interval);
        store
            .read(p, interval.timeframe(), from, to)
            .map_err(|why| TradingError::Config(format!("{} does not read: {why}", p.id)))?;
    }
    let (held, own) = match p {
        Some(p) if !refresh => (p.held().to_vec(), p.own()),
        _ => (Vec::new(), Vec::new()),
    };
    let symbol = ask.item.key().to_uppercase();
    Ok(gaps(
        &held,
        &own,
        ask.from,
        ask.to,
        (overlap(interval), settle(interval)),
        reach(
            (&symbol, class, ask.session),
            interval,
            ceiling(provider, class, grants, now),
        ),
    ))
}

/// Where a vendor asked at `fetched` is asked to end a piece of `interval` of
/// `on` ending at `to`: a daily one at its UTC day's end, since a vendor may
/// stamp the day later in it (a keyed source at ET midnight); a tier folded from finer
/// bars at its last bar's end, so that bar folds whole (a piece ends at or
/// before [`reach`], so this does too). The merge keeps the piece's rows alone.
fn vendor_end(on: On<'_>, interval: Interval, fetched: Timeframe, to: i64, ceiling: i64) -> i64 {
    match interval {
        Interval::Daily => ((to + 86_399).div_euclid(86_400) * 86_400)
            .min(ceiling)
            .max(to),
        Interval::OneSecond | Interval::OneMinute => to,
        _ if fetched == interval.timeframe() => to,
        _ => tier_ceil(on, interval, to),
    }
}

/// `ask`'s window with an overlap either side: every piece it fetches.
fn around(ask: &HistoryAsk, interval: Interval) -> (i64, i64) {
    (ask.from - overlap(interval), ask.to + overlap(interval))
}

/// The hull of [`gaps`] over what `p` holds: the span `provider` is asked
/// for, as [`serve`] fetches it, `None` where nothing is.
pub fn uncovered_span(
    p: Option<&Provenance>,
    interval: Interval,
    provider: ProviderId,
    grants: &grants::Grants,
    on: On<'_>,
    (from, to): (i64, i64),
    now: i64,
) -> Option<(i64, i64)> {
    let on = tape(on, interval);
    let pieces = gaps(
        p.map_or(&[][..], Provenance::held),
        &p.map(Provenance::own).unwrap_or_default(),
        from,
        to,
        (overlap(interval), settle(interval)),
        reach(on, interval, ceiling(provider, on.1, grants, now)),
    );
    Some((pieces.first()?.0, pieces.last()?.1))
}

/// The series `p` and its stored rows inside the ask, or `None` where it
/// holds none there.
fn stored_inside(
    ask: &HistoryAsk,
    key: &Series,
    p: Option<&Provenance>,
    store: &Store,
) -> Option<(Provenance, Vec<OHLCV>)> {
    let p = p?;
    let rows = store
        .read(p, key.interval.timeframe(), ask.from, ask.to)
        .ok()?;
    (!rows.is_empty()).then(|| (p.clone(), rows))
}

/// The series `ask` reads off `provider` (any, `None`) in its session: a
/// [`serve`]'s one catalog lookup outside its merges.
fn found(ask: &HistoryAsk, provider: Option<ProviderId>, store: &Store) -> Option<Provenance> {
    store.find_over(
        &ask.item.key(),
        Interval::of_item(ask.timeframe, &ask.item),
        ask.adjustment,
        provider,
        ask.session,
        Some((ask.from, ask.to)),
    )
}

/// A series read in its ask's session, and its rows.
type Stored = (Provenance, Vec<OHLCV>);

/// A live bars stream: its provider, client and delay.
type BarsStream = (ProviderId, Arc<dyn LiveStream>, Option<i64>);

/// The series read in `ask`'s session ([`Provenance::view`]) and its rows
/// over `[from, to)`, `None` where the series is absent.
fn stored_series(
    ask: &HistoryAsk,
    key: &Series,
    store: &Store,
    (from, to): (i64, i64),
) -> Result<Option<Stored>, TradingError> {
    let Some(p) = store.find(
        &key.symbol,
        key.interval,
        ask.adjustment,
        Some(key.provider),
        ask.session,
    ) else {
        return Ok(None);
    };
    let rows = store
        .read(&p, key.interval.timeframe(), from, to)
        .map_err(|why| TradingError::Config(format!("{} does not read: {why}", p.id)))?;
    Ok(Some((p, rows)))
}

/// A merge's write, the series' ledger row it will commit read in the ask's
/// session, and the series' answer in its piece.
struct Merged {
    write: store::Piece,
    answered: Provenance,
    union: Vec<OHLCV>,
}

/// [`Merge::reread`]'s series row, its rows in the piece and its answer there.
type Reread = (Option<Provenance>, Vec<OHLCV>, Vec<OHLCV>);

/// `rows` with `bars` over them: the vendor's newer copy wins on a minute.
fn union_over(rows: Vec<OHLCV>, bars: &[OHLCV]) -> Vec<OHLCV> {
    let mut union: BTreeMap<i64, OHLCV> = rows.into_iter().map(|bar| (bar.time, bar)).collect();
    union.extend(bars.iter().map(|bar| (bar.time, *bar)));
    union.into_values().collect()
}

/// What every merge of one [`serve`] shares.
struct Merge<'a> {
    ask: &'a HistoryAsk,
    key: &'a Series,
    store: &'a Store,
    grants: &'a grants::Grants,
    now: i64,
    ceiling: i64,
    vendor: &'a (Option<String>, Option<String>),
    /// What the pieces were cut against: a row here is overlap, not new.
    held: &'a [(i64, i64)],
    /// The vendor's copy wins without the restatement check.
    refresh: bool,
}

impl Merge<'_> {
    /// `bars`, fetched for `piece`, over what the series holds there: the
    /// write and the series' answer in the piece. Where `whole` (the series,
    /// every session's spans) holds nothing in `piece`, nothing is read: the
    /// claim on the piece keeps every other fetch of it out while this one
    /// runs, and a write of it still queued lands before this one. Else, under the
    /// series' merge lock, the piece is re-read and the overlap checked
    /// against what is held now; `None` where the vendor restated it: the
    /// caller fetches the ask's window to replace the series.
    async fn merged(
        &self,
        lock: &store::Lock,
        piece: (i64, i64),
        bars: &[OHLCV],
        whole: Option<&Provenance>,
        cut: bool,
    ) -> Result<Option<Merged>, TradingError> {
        let key = self.key;
        // A vendor whose `end` is inclusive answers the bar at the piece's end.
        let bars: Vec<OHLCV> = bars
            .iter()
            .copied()
            .filter(|bar| (piece.0..piece.1).contains(&bar.time))
            .collect();
        let held_in = |p: &Provenance| {
            let spans = p.sessions().iter().map(|s| (s.1, s.2));
            spans
                .chain(p.held().iter().copied())
                .any(|(from, to)| from < piece.1 && piece.0 < to)
        };
        let (over, prior, union) = if whole.is_some_and(held_in) {
            let _merge = lock.lock().await;
            let Some((over, prior, union)) = self.reread(piece, &bars)? else {
                return Ok(None);
            };
            (over, prior, union)
        } else {
            (whole.cloned(), Vec::new(), bars.clone())
        };
        let written = union_over(prior.clone(), &bars);
        let span = self.held_span(piece, &bars, whole, cut);
        let inside = |bar: &OHLCV| (span.0..span.1).contains(&bar.time);
        // Held rows outside `span` stay as they are.
        let keep: Vec<OHLCV> = written.into_iter().filter(inside).collect();
        let new: Vec<OHLCV> = (bars.iter().copied())
            .filter(inside)
            .filter(|bar| !self.held.iter().any(|&(s, e)| (s..e).contains(&bar.time)))
            .collect();
        let dropped = prior.iter().filter(|bar| inside(bar)).count();
        let rows = over.as_ref().map_or(0, |p| p.rows).saturating_sub(dropped) + keep.len();
        let write = store::Piece::new(
            key.clone(),
            &keep,
            span,
            self.now,
            self.vendor.0.clone(),
            self.vendor.1.clone(),
        )
        .map_err(TradingError::Config)?
        .adding(&new);
        let answered = write
            .over(over.as_ref(), rows)
            .map_err(TradingError::Config)?;
        Ok(Some(Merged {
            write,
            answered,
            union,
        }))
    }

    /// What a fetch of `piece` answered by `bars` holds: the vendor was asked
    /// only through the ceiling, so a period closing past it is not held yet,
    /// nor a session it returned no row for ([`returned_through`], judged
    /// with the day `whole` holds before the piece); a walk `cut` short, nor
    /// a head it returned no row for ([`returned_from`]).
    fn held_span(
        &self,
        piece: (i64, i64),
        bars: &[OHLCV],
        whole: Option<&Provenance>,
        cut: bool,
    ) -> (i64, i64) {
        let key = self.key;
        let on = (key.symbol.as_str(), key.class, key.session);
        let tier = key.interval.timeframe();
        let (provider, grants) = (key.provider, self.grants);
        let end = held_to(provider, on, key.interval, grants, piece.1, self.now);
        let mut judged = (whole.filter(|_| tier.is_intraday()))
            .and_then(|p| self.store.read(p, tier, piece.0 - DAY, piece.0).ok())
            .unwrap_or_default();
        judged.extend_from_slice(bars);
        let held = returned_through(
            on,
            tier,
            provider,
            grants,
            (piece.0, end),
            &judged,
            self.now,
        );
        if cut {
            (
                returned_from(on, tier, provider, (piece.0, held), bars),
                held,
            )
        } else {
            (piece.0, held)
        }
    }

    /// `bars`, the vendor's answer for the ask's `window` after it restated
    /// the overlap, written as the series under its merge lock (`_merge`,
    /// held): `held` becomes the window.
    fn replaced(
        &self,
        _merge: tokio::sync::MutexGuard<'_, ()>,
        window: (i64, i64),
        bars: &[OHLCV],
    ) -> Result<(Provenance, Vec<OHLCV>), TradingError> {
        let key = self.key;
        let bars: Vec<OHLCV> = bars
            .iter()
            .copied()
            .filter(|bar| (window.0..window.1).contains(&bar.time))
            .collect();
        let span = self.held_span(window, &bars, None, false);
        let keep: Vec<OHLCV> = bars
            .iter()
            .copied()
            .filter(|bar| (span.0..span.1).contains(&bar.time))
            .collect();
        let write = store::Piece::new(
            key.clone(),
            &keep,
            span,
            self.now,
            self.vendor.0.clone(),
            self.vendor.1.clone(),
        )
        .map_err(TradingError::Config)?
        .replacing();
        let mut p = write.over(None, keep.len()).map_err(TradingError::Config)?;
        self.store.pulled(&mut p);
        self.store.extend(write).map_err(TradingError::Config)?;
        Ok((p, bars))
    }

    /// [`Self::merged`] where the series holds something in `piece`, under
    /// its merge lock: the series' ledger row as it stands, its rows in the
    /// piece (every session's), and what it answers there with the vendor's
    /// over them; `None` where the vendor restated the overlap.
    fn reread(&self, piece: (i64, i64), bars: &[OHLCV]) -> Result<Option<Reread>, TradingError> {
        let (ask, key, store) = (self.ask, self.key, self.store);
        let stored = stored_series(ask, key, store, piece)?;
        // Every session's minutes, where the ask's view holds none of them.
        let existing = store.find_id(&store::series_id(key));
        // The overlap is the restatement check: more than half of it differing
        // is a split or a correction and the ask's window is refetched; fewer
        // rows are the vendor settling recent bars, and its copy wins.
        if !self.refresh
            && let Some((p, rows)) = &stored
        {
            let inside: BTreeMap<i64, &OHLCV> = bars
                .iter()
                .filter(|bar| p.held().iter().any(|&(s, e)| (s..e).contains(&bar.time)))
                .map(|bar| (bar.time, bar))
                .collect();
            if let (Some(first), Some(last)) = (inside.keys().next(), inside.keys().last()) {
                let mine: BTreeMap<i64, &OHLCV> = rows
                    .iter()
                    .filter(|bar| (*first..=*last).contains(&bar.time))
                    .map(|bar| (bar.time, bar))
                    .collect();
                let fields = |bar: &OHLCV| (bar.open, bar.high, bar.low, bar.close, bar.volume);
                let times: BTreeSet<i64> = mine.keys().chain(inside.keys()).copied().collect();
                let differ: Vec<i64> = times
                    .into_iter()
                    .filter(|t| match (mine.get(t), inside.get(t)) {
                        (Some(held), Some(got)) => fields(held) != fields(got),
                        _ => true,
                    })
                    .collect();
                let (differing, compared) = (differ.len(), mine.len().max(inside.len()));
                if differing * 2 > compared {
                    let window = (ask.from, ask.to.min(self.ceiling));
                    // A metered vendor's window is bought through the budget
                    // gate as any uncovered one is: the held rows go, and what
                    // was paid stays in the pull log. The buy settles first,
                    // so it reads after the delete.
                    if products::metered(key.provider) {
                        log::warn!(
                            "hub: {} was restated over {first}..{last}, {differing} of {compared} rows; fetch_first the ask's window",
                            store::series_id(key),
                        );
                        let dropped = store::Piece::new(
                            key.clone(),
                            &[],
                            (window.0, window.0),
                            self.now,
                            self.vendor.0.clone(),
                            self.vendor.1.clone(),
                        )
                        .map_err(TradingError::Config)?
                        .replacing();
                        store.extend(dropped).map_err(TradingError::Config)?;
                        return Err(TradingError::FetchFirst {
                            provider: key.provider,
                            from: window.0,
                            to: window.1,
                        });
                    }
                    log::warn!(
                        "hub: {} was restated over {first}..{last}, {differing} of {compared} rows; refetching the ask's window",
                        store::series_id(key),
                    );
                    return Ok(None);
                }
                if let (Some(from), Some(to)) = (differ.first(), differ.last()) {
                    log::info!(
                        "hub: {} differs on {differing} of {compared} overlap rows, {from}..{to}; the vendor's copy wins",
                        store::series_id(key),
                    );
                }
            }
        }

        // The answer is the ask's session, what is written every session's held.
        let prior = match &existing {
            Some(p) => store
                .read_all(p, piece.0, piece.1)
                .map_err(|why| TradingError::Config(format!("{} does not read: {why}", p.id)))?,
            None => Vec::new(),
        };
        let union = union_over(stored.map(|(_, rows)| rows).unwrap_or_default(), bars);
        Ok(Some((existing, prior, union)))
    }
}

/// The wait a rate-limited refusal names.
fn retry_after_ms(e: &TradingError) -> Option<u64> {
    match e {
        TradingError::RateLimited { retry_after_ms }
        | TradingError::RateLimitedPart { retry_after_ms, .. } => Some(*retry_after_ms),
        _ => None,
    }
}

/// How far back into the stored span a refetch reaches to prove the vendor
/// still tells the same story: a week of daily bars spans a corporate action, a
/// day of intraday bars a whole session. A day of seconds is 86,400 bars, so
/// the 1 s tier re-reads the 1,440 bars a day of minutes holds, enough to
/// judge a split by.
fn overlap(interval: Interval) -> i64 {
    match interval {
        Interval::Daily => 7 * 86_400,
        Interval::OneSecond => 1_440,
        _ => 86_400,
    }
}

/// How far a gap reaches into a narrower session's window beside it, re-sent
/// so [`Merge::reread`] compares them: an hour holds 60 1m, 12 5m and two 30m
/// bars, a majority to judge a split by, and an hour tier needs one whole bar;
/// a full [`overlap`] would refetch the whole window a widened view holds.
fn settle(interval: Interval) -> i64 {
    interval.timeframe().seconds().max(3_600)
}

/// The instant a row of `symbol` at `timeframe` must fall BEFORE to be
/// stored: an intraday tier's bar once it closed, for every class (every
/// chart session opens on a half hour, so a 30m or finer tier's grid is the
/// clock's; an hour tier's counts from its `session`'s open, [`tier_floor`]).
/// Daily, one past the
/// stamp of the newest daily bar knowable at `now` ([`store::knowable::bar`])
/// on a day its calendar trades, never `now`: a daily bar is stamped at its
/// day's UTC midnight, so `now` would hold the next stamp before that bar
/// exists, and a tail held after the close would be asked again at every
/// later `now`.
fn complete_before(on: On<'_>, timeframe: Timeframe, now: i64) -> i64 {
    let (symbol, class, _) = on;
    match Interval::of(timeframe, SessionCalendar::of_class(class, symbol)) {
        Interval::Daily => {}
        tier => return tier_floor(on, tier, now),
    }
    let cal = SessionCalendar::of_class(class, symbol);
    let midnight = now - now.rem_euclid(86_400);
    let mut stamp = midnight;
    for _ in 0..14 {
        let date = jiff::Timestamp::from_second(stamp)
            .ok()
            .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::UTC).date());
        let trades = cal.is_none_or(|cal| date.and_then(|d| cal.session(d)).is_some());
        let known = store::knowable::bar(
            Timeframe::Daily,
            symbol,
            class,
            EquitySession::Regular,
            stamp,
        );
        if trades && known <= now {
            return stamp + 86_400;
        }
        stamp -= 86_400;
    }
    midnight
}

/// Where a fetch of `span` answered by `bars` at `at` stops holding. A daily
/// series at the first session after the newest row inside it (from `span`'s
/// first midnight where none came) whose next session had not opened by `at`,
/// since a vendor answers a session it has not settled yet with no row and a
/// later read must ask for it again; past that open, a session with no row
/// printed nothing and is held. An intraday one, dense ([`dense`]), at its
/// newest row's end and its quiet while the session its tail is in has not
/// closed `provider`'s [`lateness`] ago under `grants`: a dense vendor's
/// silence longer than its quiet is a bar not out yet. A thin series, a
/// metered provider's answer (never bought twice) and a market with no
/// calendar hold to `span`'s end. `bars` may hold rows before `span`, held
/// ones judged with the answer.
fn returned_through(
    on: On<'_>,
    tier: Timeframe,
    provider: ProviderId,
    grants: &grants::Grants,
    span: (i64, i64),
    bars: &[OHLCV],
    at: i64,
) -> i64 {
    let (symbol, class, session) = on;
    if products::metered(provider) {
        return span.1;
    }
    if tier.is_intraday() {
        let Some((_, newest, quiet)) = dense(on, tier, span.1, bars) else {
            return span.1;
        };
        let late = lateness(provider, class, grants);
        let open = chart_session(symbol, class, session, span.1 - 1)
            .is_some_and(|(_, close)| close + late > at);
        return if open {
            span.1.min(newest + quiet)
        } else {
            span.1
        };
    }
    let Some(cal) = SessionCalendar::of_class(class, symbol) else {
        return span.1;
    };
    let newest = bars
        .iter()
        .map(|bar| bar.time)
        .filter(|t| (span.0..span.1).contains(t))
        .max();
    let after = newest.map_or(ceil_to(span.0, DAY), |newest| ceil_to(newest + 1, DAY));
    (after..span.1)
        .step_by(DAY.unsigned_abs() as usize)
        .find(|&stamp| {
            let Some(date) = jiff::Timestamp::from_second(stamp)
                .ok()
                .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
            else {
                return false;
            };
            let next_open = (date.series(jiff::ToSpan::day(1)).skip(1).take(14))
                .find_map(|d| cal.session(d))
                .map(|next| next.open.as_second());
            cal.session(date).is_some() && next_open.is_none_or(|open| at < open)
        })
        .unwrap_or(span.1)
}

/// [`returned_through`] at the head, for a latest-first walk cut short: a
/// dense intraday answer holds from its oldest row's start less its quiet.
fn returned_from(
    on: On<'_>,
    tier: Timeframe,
    provider: ProviderId,
    span: (i64, i64),
    bars: &[OHLCV],
) -> i64 {
    match dense(on, tier, span.1, bars) {
        Some((oldest, _, quiet)) if tier.is_intraday() && !products::metered(provider) => {
            span.0.max(oldest - quiet).min(span.1)
        }
        _ => span.0,
    }
}

/// An intraday answer's rows before `below` where they are dense
/// ([`coverage::dense`]) over the bars `on`'s calendar expects from the oldest
/// to the newest ([`coverage::expected`]). Its oldest row's start, its
/// newest's end, and its quiet: the longest in-session run between them with
/// no row, a run under two bars none. `None` for a thin one, whose silence is
/// quiet trading.
fn dense(on: On<'_>, tier: Timeframe, below: i64, bars: &[OHLCV]) -> Option<(i64, i64, i64)> {
    let rows: BTreeSet<i64> = (bars.iter().map(|bar| bar.time))
        .filter(|&t| t < below)
        .collect();
    let (&lo, &hi) = (rows.first()?, rows.last()?);
    let expected = coverage::expected(on, tier, lo, hi);
    let (mut present, mut quiet) = (0, 0);
    // The run of expected bars with no row: its bars and in-session seconds.
    let (mut missed, mut run) = (0, 0);
    for &(start, end) in &expected {
        if rows.contains(&start) {
            present += 1;
            (missed, run) = (0, 0);
        } else {
            (missed, run) = (missed + 1, run + end - start);
            if missed >= 2 {
                quiet = quiet.max(run);
            }
        }
    }
    let (symbol, class, session) = on;
    let newest = store::knowable::intraday(tier, hi, chart_session(symbol, class, session, hi));
    coverage::dense(expected.len(), present).then_some((lo, newest, quiet))
}

pub use store::knowable::tail_start;

/// The end of the newest bar of `symbol` at `timeframe` an answer at `clock`
/// may hold: where it is `cut`, the start of the bar running at `clock`, else
/// `clock`. A daily bar is in stamp time, one past the newest stamp: the
/// session still to close ([`feed::closing_session`]) is the running one,
/// held only uncut and once it opened, else the session before it; a future's
/// cut one ends before its newest bar not yet knowable
/// ([`store::knowable::tail_end`]).
pub fn newest_end(
    symbol: &str,
    class: InstrumentClass,
    timeframe: Timeframe,
    session: EquitySession,
    clock: i64,
    cut: bool,
) -> i64 {
    if timeframe.is_intraday() {
        return if cut {
            bar_start(symbol, class, session, clock, timeframe)
        } else {
            clock
        };
    }
    let future = matches!(
        class,
        InstrumentClass::Future | InstrumentClass::FutureOption
    );
    if future && cut {
        return store::knowable::tail_end(timeframe, symbol, class, session, clock, clock);
    }
    let Some(running) = jiff::Timestamp::from_second(clock)
        .ok()
        .and_then(|now| feed::closing_session(symbol, class, now))
    else {
        return clock;
    };
    let newest = if !cut && running.open <= clock {
        running.date
    } else {
        tail_start(symbol, class, Timeframe::Daily, session, 1, running.date)
    };
    newest + 1
}

/// The stored series' answer to `ask`, or `None` where nothing covers it whole.
/// A partial hit served as the answer would read as a short session.
///
/// # Errors
/// A held row that does not read ([`unreadable`]), never a miss.
#[cfg(any(test, feature = "test-support"))]
fn held(
    ask: &HistoryAsk,
    provider: Option<ProviderId>,
    store: &Store,
) -> Result<Option<History>, ReadError> {
    held_of(ask, found(ask, provider, store).as_ref(), provider, store)
}

/// [`held`] off the series `p` already found.
fn held_of(
    ask: &HistoryAsk,
    p: Option<&Provenance>,
    provider: Option<ProviderId>,
    store: &Store,
) -> Result<Option<History>, ReadError> {
    // An hour tier holds whole bars only, to a bucket's start: none starting
    // after it ends by `to`.
    let interval = Interval::of_item(ask.timeframe, &ask.item);
    let whole_to = match ask.item.class() {
        Some(class) if interval.is_hours() => {
            let on = (ask.item.key().to_uppercase(), class, ask.session);
            tier_floor((&on.0, on.1, on.2), interval, ask.to).max(ask.from)
        }
        _ => ask.to,
    };
    let Some(p) = p.filter(|p| store::covered(p, ask.from, whole_to)) else {
        return Ok(None);
    };
    let rows = match ask.limit {
        Some(limit) => store.read_page(p, ask.timeframe, ask.from, ask.to, limit),
        None => store.read(p, ask.timeframe, ask.from, ask.to),
    }
    .map_err(|why| unreadable(p, provider, &why))?;
    Ok(Some(answer_of(p, rows, "cache".to_string())))
}

/// `p`'s held rows that do not read: its provider's data refused, else
/// `provider`'s ([`read::unpriced`]).
fn unreadable(p: &Provenance, provider: Option<ProviderId>, why: &str) -> ReadError {
    let provider = match &p.origin {
        store::Origin::Provider { provider, .. } => Some(*provider),
        store::Origin::Custom(_) => provider,
    };
    read::unpriced(provider, format!("{} does not read: {why}", p.id))
}

/// One store answer: the rows, who they came from, and the catalog row.
///
/// The basis is the series' own. A [`ProviderCap::basisless`] vendor states
/// none on a bar at all, and neither does an option or crypto bar (a vendor
/// asked for those sends no `adjustment`), so theirs stays null rather than
/// claiming the basis asked for.
///
/// [`ProviderCap::basisless`]: taji_brokerage::data_request::ProviderCap::basisless
fn answer_of(p: &Provenance, rows: Vec<OHLCV>, source: String) -> History {
    let adjustment = p.request().and_then(|request| {
        let stated = !matches!(&p.origin, store::Origin::Provider { provider, .. }
            if bars_cap(*provider).is_some_and(|cap| cap.basisless))
            && !matches!(
                request.item.class(),
                Some(InstrumentClass::Option | InstrumentClass::Crypto)
            );
        stated.then(|| adjustment_word(request.adjustment).to_string())
    });
    History {
        rows,
        source,
        adjustment,
        dataset_id: Some(p.id.clone()),
        provenance: Some(store::provenance_row(p)),
        rest_after: None,
        spent: None,
    }
}

/// One history ask, at any timeframe `get/bars` answers.
///
/// Deliberately not `DataRequest`: that names the two intervals the dataset
/// cache is keyed by, and a 5m or a 4h read is neither.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryAsk {
    /// Each provider spells it in its own symbology; its key is the store's text.
    pub item: Subject,
    pub timeframe: Timeframe,
    pub from: i64,
    pub to: i64,
    pub adjustment: Adjustment,
    pub session: EquitySession,
    /// A page: a held span is read no further than one bar past `limit`.
    pub limit: Option<usize>,
}

impl HistoryAsk {
    /// The item's class; a series has none, so no bars.
    ///
    /// # Errors
    /// [`TradingError::Ask`] for a series.
    pub fn class(&self) -> Result<InstrumentClass, TradingError> {
        self.item
            .class()
            .ok_or_else(|| TradingError::Ask(format!("{} has no bars", self.item)))
    }
}

/// Bars and what answered.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    pub rows: Vec<OHLCV>,
    /// The local store's own word, else the provider's.
    pub source: String,
    /// The basis the source STATES. `None` where it states none — never
    /// guessed, because a wrong basis reads exactly like a right one.
    pub adjustment: Option<String>,
    pub dataset_id: Option<String>,
    /// The local store's provenance row.
    pub provenance: Option<store::ProvenanceRow>,
    /// Epoch seconds: the vendor rate limited a piece after part of the ask was
    /// stored, so `rows` is that part and the rest may be asked from then.
    pub rest_after: Option<i64>,
    /// What this ask booked to the ledger, `None` where it booked nothing.
    pub spent: Option<Decimal>,
}

/// A joined read's candidate read behind it ([`HistoryPlane::behind`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Behind {
    Running,
    Done,
    Refused(ReadError),
}

/// The whole of what the reads above ask of the hub. [`Hub`] is the one
/// production implementation; [`Local`] is what a boot with no trading root
/// gets, and the wire's tests fake it. Its reads are async: the one `dyn`
/// seam whose methods await, hence `async_trait`.
#[async_trait::async_trait]
pub trait HistoryPlane: Send + Sync {
    /// The instant a live read is answered at: the wall clock.
    fn now(&self) -> jiff::Timestamp {
        taji_types::clock::now()
    }

    /// The providers linked here. A plane with no hub behind it links nothing.
    fn linked(&self) -> Vec<ProviderId> {
        Vec::new()
    }

    /// [`Hub::off`]. A plane with no hub behind it switches none off.
    fn off(&self) -> Vec<ProviderId> {
        Vec::new()
    }

    /// [`preferred`]. A plane with no hub behind it holds no list.
    fn preferred(&self, _product: DataProduct, _class: InstrumentClass) -> Vec<ProviderId> {
        Vec::new()
    }

    /// The hub behind this plane, `None` with none.
    fn hub(&self) -> Option<Arc<Hub>> {
        None
    }

    /// [`Hub::newest_before`]. A plane with no hub behind it stores none.
    fn newest_before(&self, _g: &Get, _item: &Subject, _before: i64) -> Option<i64> {
        None
    }

    /// [`Hub::grants`]. A plane with no hub behind it knows none.
    fn grants(&self) -> grants::Grants {
        grants::Grants::default()
    }

    /// [`Hub::source`]. A plane with no hub behind it links nothing.
    ///
    /// # Errors
    /// [`ReadError`] as [`Hub::source`] answers it.
    fn source(
        &self,
        g: &Get,
        _span: products::Span,
        class: InstrumentClass,
        _policy: &Policy,
    ) -> Result<Vec<ProviderId>, ReadError> {
        Err(source::unlinked(g.product, Some(class)))
    }

    /// [`Hub::fetch`]. A plane with no hub behind it links nothing.
    ///
    /// # Errors
    /// [`ReadError`] as [`Hub::fetch`] answers it.
    async fn fetch(&self, g: &Get, policy: &Policy, _paid: &Paid) -> Result<Answer, ReadError> {
        Err(read::unlinked(g, policy))
    }

    /// [`Hub::get`]: a plane with a store answers through [`answer`]; one
    /// with none links nothing.
    ///
    /// # Errors
    /// [`ReadError`] as [`Hub::get`] answers it.
    async fn get(
        &self,
        g: &Get,
        _policy: &Policy,
        _now: i64,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        Err(get::unlinked(g))
    }

    /// [`Hub::held_spans`]. A plane with no hub behind it holds nothing.
    fn held_spans(&self, _product: Option<DataProduct>, _symbols: &[Subject]) -> Vec<HeldSpan> {
        Vec::new()
    }

    /// [`Hub::prefetch_chain`]; a caller runs it as a task of its own, never
    /// waited on. A plane with no hub behind it reads nothing ahead.
    async fn prefetch_chain(&self, _item: &Subject) {}

    /// How long a search waits on its candidates ([`join::SEARCH_CANDIDATES`]).
    fn search_candidates(&self) -> Duration {
        join::SEARCH_CANDIDATES
    }

    /// [`Hub::behind`]. A plane with no hub behind it reads nothing behind.
    fn behind(&self, _joined: DataProduct, _ask: &Get, _policy: &Policy) -> Behind {
        Behind::Done
    }

    /// [`Hub::stream`], which takes the hub's `Arc` (a bar relay holds it): a
    /// plane holding one calls it. A plane with no hub streams nothing.
    ///
    /// # Errors
    /// [`ReadError`] as [`Hub::stream`] answers it.
    fn stream(&self, ask: &StreamAsk, _policy: &Policy) -> Result<Feed, ReadError> {
        Err(ReadError::NotServed {
            tried: Vec::new(),
            product: ask.product,
            class: ask.symbols.first().and_then(Subject::class),
            skipped: Vec::new(),
            reason: "no linked provider streams it".into(),
        })
    }
}

/// The plane a boot with no trading root has: this device's own store and no
/// provider. A snapshot boot is read, never fetched from.
pub struct Local;

#[async_trait::async_trait]
impl HistoryPlane for Local {
    /// Bars off the store at [`store::root`] alone; anything else links nothing.
    async fn fetch(&self, g: &Get, policy: &Policy, _paid: &Paid) -> Result<Answer, ReadError> {
        let now = taji_types::clock::now().as_second();
        read::fetchable(g, now)?;
        if g.product != DataProduct::Bars {
            return Err(read::unlinked(g, policy));
        }
        let grants = grants::Grants::default();
        read::held_bars_at(&Store::open(), g, policy, g.at.is_some(), &grants, now)
    }

    /// The store at [`store::root`] alone.
    async fn get(
        &self,
        g: &Get,
        policy: &Policy,
        now: i64,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        get::answer(self, &Store::open(), g, policy, now).await
    }

    fn held_spans(&self, product: Option<DataProduct>, symbols: &[Subject]) -> Vec<HeldSpan> {
        get::held_spans(&Store::open().root, product, symbols)
    }
}

/// `link.prefer`'s file under the state dir.
pub const PREFER_FILE: &str = "prefer.json";

/// One `link.prefer.data` or `link.prefer.products` value as its ordered words.
#[must_use]
pub fn data_words(value: &Value) -> Vec<String> {
    match value {
        Value::Array(words) => (words.iter().filter_map(Value::as_str))
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// The user's order for `product` of `class`: `link.prefer.products[product]`,
/// then `link.prefer.data[class]`, each provider once at its first place. Each
/// word is a provider word, or an account handle whose venue serves data. A
/// word naming none this process knows is passed over, and stays on disk.
#[must_use]
pub fn preferred(
    state_dir: &Path,
    product: DataProduct,
    class: InstrumentClass,
) -> Vec<ProviderId> {
    let held: Value = std::fs::read_to_string(state_dir.join(PREFER_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let mut order = Vec::new();
    for list in [
        &held["products"][product.wire()],
        &held["data"][class.wire()],
    ] {
        for word in data_words(list) {
            if let Some(p) = provider_of_word(state_dir, &word).filter(|p| !order.contains(p)) {
                order.push(p);
            }
        }
    }
    order
}

/// A provider word, or an account handle off `link.accounts` whose venue
/// serves data.
#[must_use]
pub fn provider_of_word(state_dir: &Path, word: &str) -> Option<ProviderId> {
    ProviderId::from_wire(word).or_else(|| {
        crate::accounts::read_all(state_dir)
            .into_iter()
            .find(|row| row.id == word)?
            .brokerage
            .venue()
            .and_then(crate::venues::provider)
    })
}

fn no_quoter(class: InstrumentClass) -> TradingError {
    TradingError::Config(format!("no linked provider quotes {}", class.wire()))
}

/// `plane`'s point quoters of `instrument`, [`Hub::source`]'s order: a now
/// read takes `Now` quote rows alone, never a history provider's point serving.
///
/// # Errors
/// [`TradingError::Config`] where no linked provider quotes the class.
pub(crate) fn quoters(
    plane: &dyn HistoryPlane,
    instrument: &taji_brokerage::Instrument,
) -> Result<Vec<ProviderId>, TradingError> {
    let class = instrument.class();
    let g = Get::new(
        DataProduct::Quotes,
        vec![Subject::Instrument(instrument.clone())],
        taji_types::clock::now().as_second(),
    );
    let order = plane
        .source(&g, source::span(&g), class, &Policy::default())
        .map_err(|_| no_quoter(class))?;
    if order.is_empty() {
        return Err(no_quoter(class));
    }
    Ok(order)
}

/// Venue, order or mark text, which names no kind, as a read's item: the one
/// edge where the kind is read off the spelling ([`InstrumentClass::of_symbol`]).
#[must_use]
pub fn untyped_item(symbol: &str) -> Option<Subject> {
    Subject::of_row(InstrumentClass::of_symbol(symbol), symbol).ok()
}

/// A stream of `item`'s 1m bars in `session`.
pub fn minutes(item: &Subject, session: EquitySession) -> StreamAsk {
    StreamAsk {
        product: DataProduct::Bars,
        symbols: vec![item.clone()],
        timeframe: Some(Timeframe::OneMinute),
        since_utc: None,
        session: Some(session),
        words: BTreeMap::new(),
    }
}

/// A live read of `item`'s `timeframe` bars in `session`, routed at [`products::Span::Live`]:
/// its timeframe the base wire [`Hub::open`] subscribes ([`feed::base`]).
fn live_bars(item: &Subject, timeframe: Timeframe, session: EquitySession) -> Get {
    Get {
        session: Some(session),
        timeframe: Some(feed::base(timeframe)),
        ..Get::new(
            DataProduct::Bars,
            vec![item.clone()],
            taji_types::clock::now().as_second(),
        )
    }
}

/// A feed a full bar or more late is `delayed`; a 1 s poll is not.
pub const DELAYED_S: i64 = 60;

/// A bar stepped more than this many seconds past its open arrived late: one
/// bar past its close (a realtime crypto feed measured 65 s). A live seat halts.
pub const STALE_S: i64 = 120;

/// Whether `feed`, the feed word a chain or legs read names, serves late, whichever source
/// declares it ([`plugin::Facts::delayed_feeds`]).
#[must_use]
pub fn delayed_feed(feed: &str) -> bool {
    plugin::delayed_feed(feed)
}

/// How many seconds late `provider`'s delayed chain of an `underlying` of that class runs: its
/// options' declared delay ([`delay_s`]), a future's of its future options.
#[must_use]
pub fn chain_delay_s(
    provider: ProviderId,
    underlying: Option<InstrumentClass>,
    grants: &grants::Grants,
) -> Option<i64> {
    let options = match underlying {
        Some(InstrumentClass::Future | InstrumentClass::FutureOption) => {
            InstrumentClass::FutureOption
        }
        _ => InstrumentClass::Option,
    };
    delay_s(provider, options, Some(DataProduct::Chains), grants)
}

/// How late `provider`'s live `product` (else its class as a whole) of `class` arrives, in
/// seconds, `None` as it happens: the `lag_s` `data/freshness` reports. A polled source's own
/// ([`plugin::Facts::live_lag_s`]), else a delayed grant's or declared access's; a product
/// that streams nothing of its own (`History`, `Refused`) runs as its class does.
#[must_use]
pub fn delay_s(
    provider: ProviderId,
    class: InstrumentClass,
    product: Option<DataProduct>,
    grants: &grants::Grants,
) -> Option<i64> {
    if let Some(lag) = plugin::facts(provider).and_then(|facts| facts.live_lag_s) {
        return Some(lag);
    }
    match grants.access(provider, class, product) {
        Some(Access::Delayed { late_s }) => Some(late_s),
        Some(Access::History | Access::Refused) if product.is_some() => {
            delay_s(provider, class, None, grants)
        }
        _ => None,
    }
}

/// What a provider client is built from, kept for the ones built lazily.
pub(crate) struct Records {
    pub(crate) state_dir: PathBuf,
    pub(crate) vault: Option<Arc<UnlockedVault>>,
}

/// One open vendor upstream, one per (provider, symbol, timeframe) however many seats want it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct Upstream {
    /// The provider's wire word.
    pub provider: &'static str,
    /// The item as a read spells it, `equity:AAPL`.
    pub symbol: String,
    /// The bar timeframe it streams.
    #[schemars(schema_with = "taji_brokerage::read::timeframe_word::schema")]
    pub timeframe: String,
    /// How many consumers hold it; the last to let go closes it.
    pub consumers: usize,
    /// When it opened, an ISO 8601 UTC time.
    pub since: String,
    /// The closed bars this upstream has fanned out: a socket that subscribed and delivered nothing reads 0.
    pub bars: u64,
    /// The newest fanned-out bar's minute, `null` for none.
    pub last_bar_utc: Option<i64>,
    /// The wall second anything last arrived, a forming minute included, `null` for none.
    pub last_tick_utc: Option<i64>,
    pub status: UpstreamStatus,
}

/// Where an upstream's socket is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum UpstreamStatus {
    /// Delivering.
    Live,
    /// Being re-dialed: no bar can arrive until it lands.
    Dialing,
    /// Lost.
    Lapsed,
}

impl UpstreamStatus {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Dialing => "dialing",
            Self::Lapsed => "lapsed",
        }
    }
}

/// One upstream's identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Wire {
    provider: ProviderId,
    item: Subject,
    timeframe: Timeframe,
    /// A folded wire's bucket grid ([`feed::Fold`]), or `24h` on an equity's
    /// base wire ([`feed::base`]); `None` on another vendor's.
    session: Option<EquitySession>,
}

/// The vendor subscription a [`Wire`] holds, which every session of it shares.
type Leaves = (ProviderId, Subject, Timeframe);

/// A vendor unsubscribe, complete when it resolves.
type Leaving = futures_util::future::Shared<futures_util::future::BoxFuture<'static, ()>>;

impl Wire {
    /// Whether this wire subscribes the vendor itself: a daily one is fed by the
    /// closer and a fold shares its base wire's subscription ([`feed::base`]).
    fn subscribes(&self) -> bool {
        self.timeframe != Timeframe::Daily
            && (self.timeframe == feed::base(self.timeframe) || self.session.is_none())
    }
}

/// One open upstream: its fan-out, its relay, and who is attached.
struct Open {
    tx: broadcast::Sender<FeedEvent>,
    /// `None` on a daily wire: its provider's closer ([`Hub::closers`]) feeds it.
    relay: Option<tokio::task::AbortHandle>,
    /// Derived from nothing else: `broadcast::Sender::receiver_count` moves on
    /// its own schedule (a receiver lives until its `Bars` drops), and the row
    /// must say how many consumers ASKED.
    consumers: usize,
    since: jiff::Timestamp,
    lapsed: Arc<AtomicBool>,
    /// What the relay has actually forwarded, and whether the socket is up.
    /// Written by the relay task, read by [`Hub::rows`].
    delivered: Arc<feed::Delivered>,
}

/// Clears its read's `wanted` flag when its waiter drops.
struct Wanted(Arc<AtomicBool>);

impl Drop for Wanted {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// Every vendor upstream this process holds.
pub struct Hub {
    /// This hub's own `Arc`, which a read's task holds ([`Hub::detached`]).
    me: std::sync::Weak<Hub>,
    /// This hub as its sources' host, which each [`Hub::cx`] holds weakly.
    door: Arc<plugin::Door>,
    /// The providers that can stream bars, in boot order. Empty on a device
    /// with no linked venue — the sim arm — where nothing subscribes to
    /// anything. A plan-gated source streams only on a plan, so the pick is
    /// [`Hub::stream`]'s, never `first()`. A source linked while running joins
    /// it ([`Hub::link`], [`Hub::link_probed`]).
    clients: Mutex<Vec<(ProviderId, Arc<dyn LiveStream>)>>,
    /// Where a relay runs, and where a history fetch is driven. The app's
    /// runtime, never the caller's: a runner thread drives a current-thread
    /// runtime only while it is blocked in one, so a relay spawned there would
    /// advance a minute at a time.
    runtime: tokio::runtime::Handle,
    open: Mutex<HashMap<Wire, Open>>,
    /// The vendor unsubscribe in flight per (provider, item, timeframe), which a
    /// subscribe of the same key waits on ([`Hub::leave`]). Taken inside `open`'s
    /// lock, never the other way round.
    leaving: Mutex<HashMap<Leaves, Leaving>>,
    /// One daily closer per provider with an open `D` wire ([`spawn_closer`]):
    /// started by its first wire, aborted when its last detaches. Taken
    /// inside `open`'s lock, never the other way round.
    closers: Mutex<HashMap<ProviderId, (tokio::task::AbortHandle, Arc<tokio::sync::Notify>)>>,
    /// Each source's warm timers ([`Hub::warming`]), aborted when its seat
    /// goes ([`Hub::end_warms`]).
    warms: Mutex<Vec<(ProviderId, tokio::task::AbortHandle)>>,
    /// The closers' clock in a test: an instant and the tokio instant it was
    /// read at, so a paused runtime moves it. `None` is the wall clock.
    #[cfg(any(test, feature = "test-support"))]
    clock: Mutex<Option<(i64, tokio::time::Instant)>>,
    /// The REST client per provider, built on its first ask. A build that
    /// FAILED is not kept, so a credential linked mid-session answers the next
    /// ask — the latched-empty-read bug is what that guards.
    rest: Mutex<HashMap<ProviderId, Arc<dyn HistoricalData>>>,
    /// The inverted sources ([`plugin::Source`]), each holding its own seat.
    sources: RwLock<Vec<Arc<dyn plugin::Source>>>,
    /// Held by boot's probes, by each [`Hub::seat_source`] and
    /// [`Hub::unseat_source`], and when [`Hub::probe_source`] files a probe's
    /// result: a source seated while boot is in flight waits for boot's probes,
    /// and a probe in flight cannot file an unseated source back into `wanted`.
    seating: Mutex<()>,
    /// The inverted venue arms ([`plugin::VenueArm`]).
    venues: Vec<Arc<dyn plugin::VenueArm>>,
    /// The maker of its sources' Python workers, where the kernel has one.
    workers: Option<plugin::Workers>,
    /// Its [`Vendors`]' order where facts leave providers equal.
    ties: &'static Ties,
    /// What each linked key's plan grants ([`grants`]), off its probes or a
    /// link's own check. Shared with the probe tasks.
    grants: Arc<Mutex<grants::Grants>>,
    /// Each underlying's last chain prefetch by its New York date
    /// ([`Hub::prefetch_chain`]).
    prefetched: Mutex<HashMap<String, String>>,
    /// The joined reads' candidates read behind them ([`Hub::behind`]).
    behind: join::Ledger,
    /// Each joined product a candidate read behind it landed for ([`Hub::landed`]).
    landed: broadcast::Sender<DataProduct>,
    /// [`HistoryPlane::search_candidates`], which a test raises past what a loaded machine takes.
    search_candidates: Mutex<Duration>,
    /// Told under `open`'s lock as [`Hub::rows`] moves ([`Hub::on_moved`]).
    moved: Mutex<Option<Moved>>,
    state_dir: PathBuf,
    /// The session's vault, taken again at each unlock: a client built lazily
    /// reads through the one the session holds now.
    vault: Mutex<Option<Arc<UnlockedVault>>>,
    /// The process's one table of logins, which a source's key is admitted
    /// into as it is seated ([`Hub::admit`]).
    egress: Egress,
    /// The providers this hub was booted for, before any client was built —
    /// what [`Hub::carries`] compares a new row set against — a source once
    /// seated, a venue a row linked since at an
    /// unlock, and less a venue [`Hub::relink_venue`] found no row linking.
    wanted: Mutex<Vec<ProviderId>>,
    /// The providers whose source holds a seat [`Hub::file`] filed.
    seats: Mutex<Vec<ProviderId>>,
    /// [`Hub::locked`], taken at boot and at each unlock.
    locked: Mutex<Vec<ProviderId>>,
    /// Each provider whose last worker ask made none, or whose plugin was
    /// refused ([`Vendors::refuse`]), with why ([`Hub::unseated`]).
    unseated: Mutex<Vec<(ProviderId, String)>>,
    /// The providers whose data the user switched off ([`Hub::data_off`]):
    /// seated, linked and tradable, never read.
    off: Mutex<Vec<ProviderId>>,
    /// The options the user switched on ([`Hub::options_on`]).
    options: Mutex<Vec<(ProviderId, &'static str)>>,
    /// This device's store: every read answers from it first.
    store: Store,
    /// Each provider's door to its vendor ([`gate`]).
    gates: RwLock<HashMap<ProviderId, Arc<gate::Gate>>>,
    /// Every open tick upstream ([`stream`]).
    ticks: stream::Streams,
    /// Each quotes-now read's symbols, in order ([`Hub::quote_asks`]).
    #[cfg(any(test, feature = "test-support"))]
    quote_asks: Mutex<Vec<Vec<String>>>,
    /// The rows a test's vendor answers quotes now with ([`Hub::answer_quotes`]).
    #[cfg(any(test, feature = "test-support"))]
    vendor_quotes: Mutex<HashMap<String, read::Pair>>,
}

/// The providers, and nothing behind them: a hub holds sockets and a vault
/// handle, and neither is printable.
impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("wanted", &self.linked())
            .finish()
    }
}

impl Hub {
    /// `provider`'s vendor gate.
    ///
    /// # Errors
    /// `NoSource` where no source of `provider` is registered.
    pub(crate) fn gate(&self, provider: ProviderId) -> Result<Arc<gate::Gate>, TradingError> {
        (self.gates.read())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&provider)
            .cloned()
            .ok_or_else(|| TradingError::NoSource(format!("{} is not registered", provider.wire())))
    }

    /// The most chunks one reach of `item` sends `provider` at once
    /// ([`HistoricalData::reach_share`]); with no provider (a composed
    /// series) or no client for it, [`taji_brokerage::REACH_SHARE`].
    pub(crate) fn reach_share(&self, provider: Option<ProviderId>, item: &Subject) -> usize {
        provider
            .and_then(|p| self.bars_client(p).ok())
            .map_or(taji_brokerage::REACH_SHARE, |client| {
                client.reach_share(item)
            })
    }

    /// `f` run as a task of its own on the hub's runtime, a read on `lane`
    /// ([`gate::READ`]): a waiter that drops leaves it running, so a vendor
    /// call under way lands and is stored, paid once; only a call not yet
    /// made is skipped ([`gate::Gate::call`]). Inside a read already, `f`
    /// runs inline: a read's own reads are part of it.
    ///
    /// # Panics
    /// Where `f` panics.
    pub(crate) async fn detached<T, F>(&self, lane: Lane, f: impl FnOnce(Arc<Hub>) -> F) -> T
    where
        T: Send + 'static,
        F: std::future::Future<Output = T> + Send + 'static,
    {
        let hub = self.me.upgrade().expect("a hub is read through its Arc");
        if gate::READ.try_with(|_| ()).is_ok() {
            return f(hub).await;
        }
        let read = gate::Read {
            lane,
            wanted: Arc::new(AtomicBool::new(true)),
        };
        let _wanted = Wanted(read.wanted.clone());
        match self.runtime.spawn(gate::READ.scope(read, f(hub))).await {
            Ok(out) => out,
            Err(e) => match e.try_into_panic() {
                Ok(payload) => std::panic::resume_unwind(payload),
                // Only the runtime going down cancels it: a quit, this waiter's
                // thread about to end with the process.
                Err(_) => std::future::pending().await,
            },
        }
    }

    /// A stock's full chain read ahead of any option search, so `contracts`
    /// lists it ([`contracts::prefetch`]): at most once per underlying per
    /// New York date, one in flight or an empty or refused answer included.
    /// Any other class reads nothing.
    pub async fn prefetch_chain(&self, item: &Subject) {
        if item.class() != Some(InstrumentClass::Equity) {
            return;
        }
        let now = taji_types::clock::now().as_second();
        let today = contracts::today(now);
        if lock(&self.prefetched).insert(item.key(), today.clone()) == Some(today) {
            return;
        }
        contracts::prefetch(self, item, now).await;
    }

    /// `ask`, a pinned one-symbol (or market) candidate of a `joined` read,
    /// read as a task of its own at most once per key and
    /// [`products::behind_epoch`] of its own product, one at a time per
    /// provider: its state now. A landing off a vendor, or a refusal, sends
    /// `joined` and `ask`'s own product on [`Hub::landed`].
    pub fn behind(&self, joined: DataProduct, ask: &Get, policy: &Policy) -> Behind {
        let (Some(provider), Some(hub)) = (policy.provider, self.me.upgrade()) else {
            return Behind::Done;
        };
        let epoch = products::behind_epoch(ask.product, taji_types::clock::now().as_second());
        let key = join::key(provider, ask);
        if let Some(state) = self.behind.ask(&key, &epoch) {
            return state;
        }
        let one = self.behind.gate(provider);
        let (ask, policy) = (ask.clone(), *policy);
        // Its own read, never the asking one's: inside a read `detached` runs
        // inline, and a dropped waiter would skip the calls not yet made. Its
        // Python calls yield to every interactive one, and wait on no other
        // provider's.
        let read = gate::Read {
            lane: policy.lane,
            wanted: Arc::new(AtomicBool::new(true)),
        };
        self.runtime.spawn(gate::READ.scope(
            read,
            taji_python::background(provider.wire(), async move {
                let _one = one.acquire_owned().await;
                let now = taji_types::clock::now().as_second();
                // At its own now: a spine slower than `NOW_SLACK` would make
                // the asking read's instant a past one a now-only vendor
                // refuses. A span past now keeps its end: its tail is the
                // declared dividend, the next report.
                let ask = Get {
                    to: ask.to.max(now),
                    at: None,
                    ..ask
                };
                let (state, landed) = match reference::stated(&*hub, &ask, &policy, now).await {
                    Ok(answer) => (
                        Behind::Done,
                        answer
                            .parts
                            .iter()
                            .any(|part| part.source == taji_brokerage::Source::Vendor),
                    ),
                    Err(e) => (Behind::Refused(e), true),
                };
                hub.behind.land(key, &epoch, state);
                // One key serves every join reading it (earnings' and
                // fundamentals' income).
                if landed {
                    // Sent once its write landed: the woken join reads the store.
                    let settled = hub.store.blocking(|store| store.settled()).await;
                    if let Err(why) = settled.map_err(|e| e.to_string()).flatten() {
                        log::warn!("behind: {why}");
                    }
                    let _ = hub.landed.send(joined);
                    if ask.product != joined {
                        let _ = hub.landed.send(ask.product);
                    }
                }
            }),
        ));
        Behind::Running
    }

    /// Each joined product whose candidate read behind it landed.
    #[must_use]
    pub fn landed(&self) -> broadcast::Receiver<DataProduct> {
        self.landed.subscribe()
    }

    /// `moved` told each time an upstream opens, closes, lapses, or starts
    /// or ends a re-dial, under the lock [`Hub::rows`] reads under: a reader
    /// that sees the move finds it already told.
    pub fn on_moved(&self, moved: Moved) {
        *lock(&self.moved) = Some(moved);
    }

    /// [`Hub::on_moved`]'s hook told; the caller holds `open`.
    fn moved(&self) {
        let moved = lock(&self.moved).clone();
        if let Some(moved) = moved {
            moved();
        }
    }

    /// `delivered`'s re-dial flag set under `open`'s lock, told when it moved;
    /// what it was.
    fn dial(&self, delivered: &feed::Delivered, dialing: bool) -> bool {
        let _open = lock(&self.open);
        let was = delivered.dial(dialing);
        if was != dialing {
            self.moved();
        }
        was
    }
}

/// What [`Hub::on_moved`] tells.
pub type Moved = Arc<dyn Fn() + Send + Sync>;

/// A live stream that never prints.
#[cfg(any(test, feature = "test-support"))]
struct Quiet(broadcast::Sender<taji_brokerage::BarEvent>);

#[cfg(any(test, feature = "test-support"))]
impl LiveStream for Quiet {
    fn subscribe_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        broadcast::Receiver<taji_brokerage::BarEvent>,
                        taji_brokerage::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        let bars = self.0.subscribe();
        Box::pin(async move { Ok(bars) })
    }

    fn unsubscribe(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), taji_brokerage::BrokerageError>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move { Ok(()) })
    }
}

impl Hub {
    /// A hub whose one TradeStation client streams equity and option bars but
    /// never prints: the live source a test's sim needs before an equity order
    /// rests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn quiet(runtime: tokio::runtime::Handle) -> Arc<Self> {
        Self::new(
            vec![(
                ProviderId::register("tradestation").expect("a provider id"),
                Arc::new(Quiet(broadcast::channel(1).0)) as Arc<dyn LiveStream>,
            )],
            runtime,
        )
    }

    /// [`quiet`](Self::quiet) on Alpaca granted Basic: an equity feed only a
    /// lagged pick opens, 900 s late.
    #[cfg(any(test, feature = "test-support"))]
    pub fn quiet_delayed(runtime: tokio::runtime::Handle) -> Arc<Self> {
        Self::quiet_delayed_beside(runtime, &[])
    }

    /// [`quiet_delayed`](Self::quiet_delayed) with a quiet client of each of
    /// `others` linked after Alpaca.
    #[cfg(any(test, feature = "test-support"))]
    pub fn quiet_delayed_beside(
        runtime: tokio::runtime::Handle,
        others: &[ProviderId],
    ) -> Arc<Self> {
        let clients = std::iter::once(ProviderId::register("alpaca").expect("a provider id"))
            .chain(others.iter().copied())
            .map(|p| {
                (
                    p,
                    Arc::new(Quiet(broadcast::channel(1).0)) as Arc<dyn LiveStream>,
                )
            })
            .collect();
        let hub = Self::new(clients, runtime);
        if let Some(plan) = grants::tier_plan(
            ProviderId::register("alpaca").expect("a provider id"),
            "basic",
        ) {
            hub.seat_grants(ProviderId::register("alpaca").expect("a provider id"), plan);
        }
        hub
    }

    /// A hub over the clients handed in, with no vault behind it. Tests only:
    /// production goes through [`boot`](Self::boot).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn new(
        clients: Vec<(ProviderId, Arc<dyn LiveStream>)>,
        runtime: tokio::runtime::Handle,
    ) -> Arc<Self> {
        // A read writes what it fetches; each test hub's under the temp dir,
        // never the test's working directory or another hub's.
        Self::stored(clients, runtime, Store::temp())
    }

    /// [`new`](Self::new) over the cache at `store`, linked to the clients'
    /// providers. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stored(
        clients: Vec<(ProviderId, Arc<dyn LiveStream>)>,
        runtime: tokio::runtime::Handle,
        store: Store,
    ) -> Arc<Self> {
        Self::sourced(clients, Vendors::builtin().seat().0, runtime, store)
    }

    /// [`stored`](Self::stored) over `sources` in place of the built-in ones.
    /// Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sourced(
        clients: Vec<(ProviderId, Arc<dyn LiveStream>)>,
        sources: Vec<Arc<dyn plugin::Source>>,
        runtime: tokio::runtime::Handle,
        store: Store,
    ) -> Arc<Self> {
        // As `Vendors::add` registers each source's id before boot seats it.
        for source in &sources {
            ProviderId::register(source.facts().id).unwrap_or_else(|why| panic!("{why}"));
        }
        facts_of(&sources);
        let gates = gate::gates(&sources);
        let hub = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            door: Arc::new(plugin::Door(me.clone())),
            workers: None,
            runtime,
            open: Mutex::new(HashMap::new()),
            leaving: Mutex::default(),
            closers: Mutex::default(),
            warms: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            clock: Mutex::default(),
            rest: Mutex::new(HashMap::new()),
            sources: RwLock::new(sources),
            seating: Mutex::default(),
            venues: Vendors::builtin().seat().1,
            ties: ties::build(),
            grants: Arc::default(),
            prefetched: Mutex::default(),
            behind: join::Ledger::default(),
            landed: broadcast::channel(64).0,
            search_candidates: Mutex::new(join::SEARCH_CANDIDATES),
            moved: Mutex::default(),
            state_dir: PathBuf::new(),
            vault: Mutex::default(),
            egress: Egress::new(),
            wanted: Mutex::new(clients.iter().map(|(provider, _)| *provider).collect()),
            seats: Mutex::new(clients.iter().map(|(provider, _)| *provider).collect()),
            locked: Mutex::default(),
            unseated: Mutex::default(),
            off: Mutex::default(),
            options: Mutex::default(),
            clients: Mutex::new(clients),
            store,
            gates: RwLock::new(gates),
            ticks: stream::Streams::default(),
            #[cfg(any(test, feature = "test-support"))]
            quote_asks: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            vendor_quotes: Mutex::default(),
        });
        if let Some(plan) = grants::tier_plan(
            ProviderId::register("alpaca").expect("a provider id"),
            "atp",
        ) {
            hub.seat_grants(ProviderId::register("alpaca").expect("a provider id"), plan);
        }
        hub.seat_grants(
            ProviderId::register("tradestation").expect("a provider id"),
            grants::tradestation_entitled(),
        );
        hub
    }

    /// Holds the hub's clock at `now`, moving with tokio's. Tests only: a read
    /// after a slow one asks at [`Hub::wall`], not `now`, or what that one
    /// stored a second on is not yet knowable to it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clock_at(&self, now: i64) {
        *lock(&self.clock) = Some((now, tokio::time::Instant::now()));
    }

    /// Seat `provider`'s REST client instead of building one. Tests only:
    /// production reads the vault on the first ask.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seat(&self, provider: ProviderId, client: Arc<dyn HistoricalData>) {
        self.rest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(provider, client);
    }

    /// `provider`'s seated stream client. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn seated_stream(&self, provider: ProviderId) -> Option<Arc<dyn LiveStream>> {
        lock(&self.clients)
            .iter()
            .find(|(p, _)| *p == provider)
            .map(|(_, client)| client.clone())
    }

    /// The hub over whatever the account rows' venues have stored, plus each
    /// registered source whose key is linked: a plan-gated source (on a plan)
    /// before a keyed one before a gateway one.
    ///
    /// A provider whose credential does not build a market-data client is
    /// skipped with one log line, exactly as an arm that would not bind is: the
    /// others still stream.
    pub fn boot(
        config: &TradingConfig,
        runtime: tokio::runtime::Handle,
        vendors: &Vendors,
    ) -> Arc<Self> {
        Self::boot_off(config, runtime, vendors, Vec::new())
    }

    /// [`Hub::boot`] with `off` as [`Hub::data_off`]'s providers before any
    /// source is seated, so none whose data is off is told it is read.
    pub fn boot_off(
        config: &TradingConfig,
        runtime: tokio::runtime::Handle,
        vendors: &Vendors,
        off: Vec<ProviderId>,
    ) -> Arc<Self> {
        // The seat and the enrolment under one lock: a swap lands before this
        // hub's seat is made or after it is enrolled.
        let mut held = vendors.held_mut();
        let (seats, arms) = held.seat();
        let records = Records {
            state_dir: config.state_dir.clone(),
            vault: config.vault.clone(),
        };
        let venues = wanted(config.accounts.iter().map(|account| account.arm));
        let grants = Arc::new(Mutex::new(grants::Grants::load(&records.state_dir)));
        facts_of(&seats);
        let gates = gate::gates(&seats);
        let hub = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            door: Arc::new(plugin::Door(me.clone())),
            clients: Mutex::new(Vec::new()),
            runtime,
            open: Mutex::new(HashMap::new()),
            leaving: Mutex::default(),
            closers: Mutex::default(),
            warms: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            clock: Mutex::default(),
            rest: Mutex::new(HashMap::new()),
            sources: RwLock::new(seats),
            seating: Mutex::default(),
            venues: arms,
            workers: held.workers.clone(),
            ties: held.ties,
            grants,
            prefetched: Mutex::default(),
            behind: join::Ledger::default(),
            landed: broadcast::channel(64).0,
            search_candidates: Mutex::new(join::SEARCH_CANDIDATES),
            moved: Mutex::default(),
            state_dir: records.state_dir,
            vault: Mutex::new(records.vault),
            egress: config.egress.clone(),
            wanted: Mutex::new(venues),
            seats: Mutex::default(),
            locked: Mutex::default(),
            unseated: Mutex::new(held.refused.clone()),
            off: Mutex::new(off),
            options: Mutex::default(),
            store: Store::open(),
            gates: RwLock::new(gates),
            ticks: stream::Streams::default(),
            #[cfg(any(test, feature = "test-support"))]
            quote_asks: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            vendor_quotes: Mutex::default(),
        });
        // Taken before the enrolment, so a swap's seat on this hub waits out
        // the probes below.
        let seating = lock(&hub.seating);
        // A dropped hub's `Weak` still holds its allocation.
        held.hubs.retain(|hub| hub.strong_count() > 0);
        held.hubs.push(Arc::downgrade(&hub));
        drop(held);
        for source in hub.sources() {
            hub.reread(source.facts());
        }
        hub.probe_seated(|_| true, &seating);
        drop(seating);
        hub
    }

    /// What the store holds of `facts`' source that a `history` read can ask
    /// it for again, dumped where it is seated at another version of its plugin
    /// ([`Store::reread`]): not its chain snapshots, nor what its plugin records.
    fn reread(&self, facts: &plugin::Facts) {
        let Some(version) = facts.version else { return };
        let products: Vec<&str> = (facts.reads.iter())
            .filter(|(_, product, span)| {
                *span == products::Span::History
                    && *product != DataProduct::Chains
                    && product.own().is_none()
            })
            .map(|(_, product, _)| product.wire())
            .collect();
        if let Err(why) = self.store.reread(facts.id, version, &products) {
            log::warn!(
                "hub: {} keeps rows read at another version of its plugin until it is next seated: {why}",
                facts.id
            );
        }
    }

    /// `source` registered on this running hub, behind a gate of its own, its
    /// rows of another version dropped ([`Hub::reread`]), then checked locked
    /// and probed as boot does ([`Hub::probe_seated`]), its facts admitted and
    /// any old source of its id unseated already ([`Vendors::swap`]).
    fn seat_source(&self, source: Arc<dyn plugin::Source>) {
        let facts = source.facts();
        let p = ProviderId::from_wire(facts.id).expect("a swap registers its sources' ids");
        let seating = lock(&self.seating);
        self.reread(facts);
        (self.sources.write())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(source);
        (self.gates.write())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(p, Arc::new(gate::Gate::new(facts.permits)));
        self.probe_seated(|q| q == p, &seating);
    }

    /// `p`'s source taken off this running hub: its seat filed empty
    /// ([`Hub::file`]) first, so neither a new read nor [`Hub::carries`] finds
    /// `p` wanted while its source goes; then its wires and tick upstreams
    /// lapsed in `why` ([`Hub::lapse`]), its daily closer aborted, its source
    /// and gate dropped, its grants (`grants.json` and its options' included)
    /// and behind-read ledger forgotten, and its place in `locked` and `off`
    /// removed. A read in flight keeps the source it took.
    fn unseat_source(&self, p: ProviderId, why: &str) {
        let _seating = lock(&self.seating);
        self.file(p, None);
        self.lapse(p, why);
        if let Some((closer, _)) = lock(&self.closers).remove(&p) {
            closer.abort();
        }
        (self.sources.write())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|held| ProviderId::from_wire(held.facts().id) != Some(p));
        (self.gates.write())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&p);
        grants::forget(&self.grants, &self.state_dir, p, &[]);
        self.behind.forget(p);
        lock(&self.locked).retain(|q| *q != p);
        lock(&self.off).retain(|q| *q != p);
    }

    /// [`Hub::locked`] taken again, then each [`Hub::registered`] provider
    /// `which` picks probed while `seating` stays held.
    fn probe_seated(
        &self,
        which: impl Fn(ProviderId) -> bool,
        _seating: &std::sync::MutexGuard<'_, ()>,
    ) {
        *lock(&self.locked) = self.locked_now();
        for p in self.registered().into_iter().filter(|p| which(*p)) {
            let Ok(source) = self.plugin(p) else { continue };
            let cx = self.cx(p);
            let Some(seated) = self.vault_seat(p) else {
                continue;
            };
            self.finish_probe(p, &source, &cx, seated);
        }
    }

    /// `p`'s source, linked while this hub runs: seated off the key the
    /// session's `vault` holds ([`plugin::Source::seat`]), last among the
    /// linked providers, and granted `plan` as the link's own check found, a
    /// new key's grants forgotten first.
    pub fn link(&self, p: ProviderId, vault: Option<&Arc<UnlockedVault>>, plan: plugin::Plan) {
        *lock(&self.vault) = vault.cloned();
        match self.reseat(p) {
            None => {
                log::warn!("hub: the linked {} key does not read", p.wire());
                self.forget_grants(p);
            }
            Some(false) => self.forget_grants(p),
            Some(true) => {}
        }
        self.seat_grants(p, plan);
    }

    /// The providers whose sources this hub registers and boot and an unlock
    /// seat, in [`Ties::seat`]'s order, `wanted`'s last rank tie: all but a
    /// source seated only when the kernel asks ([`Hub::seat_asked`]) and one
    /// that reads on the session its venue's arm holds.
    fn registered(&self) -> Vec<ProviderId> {
        let mut registered: Vec<ProviderId> = (self.sources().iter())
            .filter(|source| {
                !matches!(
                    source.facts().seat,
                    plugin::Seat::Asked | plugin::Seat::Session
                )
            })
            .filter_map(|source| ProviderId::from_wire(source.facts().id))
            .collect();
        registered.sort_by_key(|p| (self.ties.seat(p.wire()), p.wire()));
        registered
    }

    /// Each source seated only when asked ([`plugin::Seat::Asked`]) and not
    /// yet wanted, seated through [`Hub::probe_source`]; a seated one stays.
    pub fn seat_asked(&self) {
        let wanted = lock(&self.wanted).clone();
        for source in self.sources() {
            if source.facts().seat == plugin::Seat::Asked
                && let Some(p) = ProviderId::from_wire(source.facts().id)
                && !wanted.contains(&p)
            {
                self.probe_source(p);
            }
        }
    }

    /// What this hub's source for `p` is seated on; `None` with no source.
    fn seat_of(&self, p: ProviderId) -> Option<plugin::Seat> {
        self.plugin(p).ok().map(|source| source.facts().seat)
    }

    /// `p`'s source seated off the key the vault holds now, serving the
    /// grants the last probe wrote, or the plan it knows without the network
    /// ([`plugin::Source::replan`]) before this returns, then probed again off
    /// the caller's thread; nothing where it is unlinked, and an unanswered
    /// probe seats nothing. Files `p` under `seating` only while `p`'s source
    /// stays seated, so an in-flight probe cannot put an unseated id back.
    fn probe_source(&self, p: ProviderId) {
        let Ok(source) = self.plugin(p) else { return };
        let cx = self.cx(p);
        let Some(seated) = self.vault_seat(p) else {
            return;
        };
        let _seating = lock(&self.seating);
        if self.plugin(p).is_ok_and(|held| Arc::ptr_eq(&held, &source)) {
            self.finish_probe(p, &source, &cx, seated);
        } else if self.plugin(p).is_err() {
            self.end_warms(p);
        }
    }

    /// Files `seated`, applies `replan`, and spawns `source.probe` while
    /// `seating` is held; the async probe seats grants only while `source` is
    /// still seated.
    fn finish_probe(
        &self,
        p: ProviderId,
        source: &Arc<dyn plugin::Source>,
        cx: &plugin::Cx,
        seated: plugin::Seated,
    ) {
        self.file(p, Some(seated));
        if let Some(plan) = source.replan(cx) {
            self.seat_grants(p, plan);
        }
        let (source, me) = (source.clone(), self.me.clone());
        let cx = cx.clone();
        // A source no plan gates owes no answer.
        let owed = !source.facts().gated.is_empty();
        self.runtime.spawn(async move {
            match source.probe(&cx).await {
                Some(plan) => {
                    let Some(hub) = me.upgrade() else { return };
                    let _seating = lock(&hub.seating);
                    if hub.plugin(p).is_ok_and(|held| Arc::ptr_eq(&held, &source)) {
                        log::info!("hub: {} key grants {plan:?}", p.wire());
                        grants::seat(&hub.grants, &hub.state_dir, p, plan);
                    }
                }
                None if owed => log::info!("hub: {} did not answer its probe", p.wire()),
                None => {}
            }
        });
    }

    /// `p`'s source seated off the vault as it stands now, and filed
    /// ([`Hub::file`]).
    fn reseat(&self, p: ProviderId) -> Option<bool> {
        self.file(p, self.vault_seat(p))
    }

    /// `p`'s source's seat, its credential admitted first; a venue's provider
    /// (`crate::venues::provider`) no row links is `None` without asking it, its pair
    /// admitted all the same, so its history finds it.
    fn vault_seat(&self, p: ProviderId) -> Option<plugin::Seated> {
        let source = self.plugin(p).ok()?;
        self.admit(p);
        if venue_provider(p) && !self.row_linked().contains(&p) {
            return None;
        }
        let _inside = self.runtime.enter();
        source.seat(&self.cx(p))
    }

    /// `p`'s credential as the vault holds it now, admitted into this hub's
    /// table toward the hosts its source declares, else forgotten there: a
    /// venue's provider each env's pair, or its sign-in, under that env's
    /// record, a registered provider its OAuth sign-in or else its data key,
    /// any other its data key. A source that declares none is admitted only
    /// the login of the venue it is seated on (`Seat::Venue`), toward no
    /// host. The table is flushed first, so no admit reads a record a seal
    /// while locked superseded.
    fn admit(&self, p: ProviderId) {
        let Ok(source) = self.plugin(p) else { return };
        let hosts = source.hosts();
        // A source seated on its venue's login reads it as revealed values where it reaches no host.
        if hosts.is_empty() && source.facts().seat != plugin::Seat::Venue {
            return;
        }
        self.egress.flush();
        if let Some(venue) = Venue::from_wire(p.wire()).filter(|_| venue_provider(p)) {
            let records = self.records();
            let (state_dir, vault) = (&records.state_dir, records.vault.as_ref());
            let admission =
                (self.venue(venue)).map_or(plugin::Admission::Pair, |arm| arm.admission());
            for env in [Env::Paper, Env::Live] {
                if let Some(record) = crate::config::key_record(env, venue) {
                    // A credential that does not read is forgotten there, and only that.
                    let _ = match admission {
                        plugin::Admission::Pair => {
                            self.admit_pair(venue, env, record, state_dir, vault)
                        }
                        // No row binds here, so no env's order host.
                        plugin::Admission::OAuth => {
                            self.admit_oauth(venue, None, record, state_dir, vault)
                        }
                        plugin::Admission::Login => self.admit_login(venue, env, state_dir, vault),
                    };
                }
            }
            return;
        }
        let records = self.records();
        let (state_dir, vault) = (&records.state_dir, records.vault.as_ref());
        // A key record does not parse as a sign-in, so a keyed provider falls through.
        if let Ok(sign_in) = crate::creds::stored_oauth(p.wire(), false, state_dir, vault) {
            crate::creds::admit_oauth(&self.egress, p.wire(), p.wire(), &sign_in, &hosts);
            return;
        }
        match self.data_key(p, &self.records()) {
            Ok(key) => {
                let key = Zeroizing::new(key);
                let reveal = source.reveals();
                crate::creds::admit_key(&self.egress, p.wire(), p.wire(), key, &hosts, reveal);
            }
            Err(_) => self.egress.forget(p.wire(), p.wire()),
        }
    }

    /// `venue`'s pair of `env` as the vault holds it now, admitted under
    /// `record` toward its provider's hosts and its arm's for `env`, its
    /// declared reveal readable, else `record` forgotten.
    ///
    /// # Errors
    /// `NoStoredCredentials` when the pair does not read.
    pub(crate) fn admit_pair(
        &self,
        venue: Venue,
        env: Env,
        record: &str,
        state_dir: &std::path::Path,
        vault: Option<&Arc<UnlockedVault>>,
    ) -> Result<Login, TradingError> {
        self.egress.flush();
        let pair = match crate::creds::venue_keys(venue, env, state_dir, vault) {
            Ok(pair) => pair,
            Err(why) => {
                self.egress.forget(venue.wire(), record);
                return Err(why);
            }
        };
        Ok(crate::creds::admit_pair(
            &self.egress,
            venue.wire(),
            record,
            env,
            pair.key(),
            pair.secret(),
            &self.login_hosts(venue, Some(env)),
            crate::venues::reveal(venue),
        ))
    }

    /// `venue`'s login of `env` as the vault holds it now, admitted under that
    /// env's record toward its provider's hosts and its arm's for `env`, else
    /// the record forgotten.
    ///
    /// # Errors
    /// `NoStoredCredentials` when the login does not read.
    pub(crate) fn admit_login(
        &self,
        venue: Venue,
        env: Env,
        state_dir: &std::path::Path,
        vault: Option<&Arc<UnlockedVault>>,
    ) -> Result<Login, TradingError> {
        let hosts = self.login_hosts(venue, Some(env));
        crate::creds::admit_login(&self.egress, venue, env, state_dir, vault, &hosts)
    }

    /// `venue`'s OAuth sign-in as the vault holds it now, admitted under
    /// `record` toward its provider's hosts and, for a row of `env`, its arm's
    /// for that env, else `record` forgotten. One sign-in serves every env,
    /// so its login holds an env's order host once a row of that env binds.
    /// The table is flushed first, as [`Hub::admit_pair`]'s.
    ///
    /// # Errors
    /// `NoStoredCredentials` when the sign-in does not read.
    pub(crate) fn admit_oauth(
        &self,
        venue: Venue,
        env: Option<Env>,
        record: &str,
        state_dir: &std::path::Path,
        vault: Option<&Arc<UnlockedVault>>,
    ) -> Result<Login, TradingError> {
        self.egress.flush();
        let sign_in = match crate::creds::oauth_record(venue, state_dir, vault) {
            Ok(sign_in) => sign_in,
            Err(why) => {
                self.egress.forget(venue.wire(), record);
                return Err(why);
            }
        };
        let hosts = self.login_hosts(venue, env);
        Ok(crate::creds::admit_oauth(
            &self.egress,
            venue.wire(),
            record,
            &sign_in,
            &hosts,
        ))
    }

    /// The hosts `venue`'s provider declares, and its arm's for a row of
    /// `env`.
    fn login_hosts(&self, venue: Venue, env: Option<Env>) -> Vec<String> {
        let mut hosts = (crate::venues::provider(venue).and_then(|p| self.plugin(p).ok()))
            .map(|source| source.hosts())
            .unwrap_or_default();
        let arm = env.and_then(|env| Some(self.venue(venue).ok()?.hosts(env)));
        for host in arm.unwrap_or_default() {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        hosts
    }

    /// The process's one table of logins.
    pub(crate) fn egress(&self) -> &Egress {
        &self.egress
    }

    /// `seated` as `p`'s REST client and stream, `p` last among the linked
    /// providers, one [`Ties::live_first`] names first; `None` drops all three. Whether the
    /// credential is the one seated before, `None` where `p` is unlinked.
    fn file(&self, p: ProviderId, seated: Option<plugin::Seated>) -> Option<bool> {
        let kept = self.filed_seat(p, seated);
        let on = kept.is_some() && !lock(&self.off).contains(&p);
        self.switch(p, on);
        kept
    }

    /// [`Hub::file`]'s seat, before its source is told whether it is read.
    fn filed_seat(&self, p: ProviderId, seated: Option<plugin::Seated>) -> Option<bool> {
        let Some(seated) = seated else {
            lock(&self.seats).retain(|q| *q != p);
            lock(&self.rest).remove(&p);
            lock(&self.clients).retain(|(provider, _)| *provider != p);
            lock(&self.wanted).retain(|provider| *provider != p);
            self.end_warms(p);
            return None;
        };
        match seated.history {
            Some(client) => {
                lock(&self.rest).insert(p, client);
            }
            None if !seated.kept => {
                lock(&self.rest).remove(&p);
            }
            None => {}
        }
        let mut clients = lock(&self.clients);
        clients.retain(|(provider, _)| *provider != p);
        clients.extend(seated.live.map(|live| (p, live)));
        drop(clients);
        let mut seats = lock(&self.seats);
        if !seats.contains(&p) {
            seats.push(p);
        }
        drop(seats);
        let mut wanted = lock(&self.wanted);
        if !wanted.contains(&p) {
            // The linked order breaks rank ties (`source::judge`'s live tie).
            if self.ties.live_first(p.wire()) {
                wanted.insert(0, p);
            } else {
                wanted.push(p);
            }
        }
        Some(seated.kept)
    }

    /// `p`'s source told whether this hub reads it ([`plugin::Source::switch`]),
    /// then whether each option it declares is on, never while it is not read
    /// ([`plugin::Source::option`]).
    fn switch(&self, p: ProviderId, on: bool) {
        if let Ok(source) = self.plugin(p) {
            let cx = self.cx(p);
            source.switch(&cx, on);
            let set = lock(&self.options).clone();
            for option in source.facts().options {
                source.option(&cx, option.key, on && set.contains(&(p, option.key)));
            }
        }
    }

    /// `handle` as one of `p`'s warm timers, finished ones dropped.
    pub(crate) fn warming(&self, p: ProviderId, handle: tokio::task::AbortHandle) {
        let mut warms = lock(&self.warms);
        warms.retain(|(_, held)| !held.is_finished());
        warms.push((p, handle));
    }

    /// `p`'s warm timers aborted, its seat gone. A re-seat aborts none: each
    /// timer holds its client weakly, so it ends with a client the re-seat
    /// replaces and warms on one it keeps.
    fn end_warms(&self, p: ProviderId) {
        lock(&self.warms).retain(|(provider, handle)| {
            let ours = *provider == p;
            if ours {
                handle.abort();
            }
            !ours
        });
    }

    /// `p`'s seated stream's login and what it spends now.
    pub(crate) fn stream_spend(
        &self,
        p: ProviderId,
    ) -> Option<(String, taji_brokerage::queue::Spend)> {
        self.plugin(p).ok()?.stream_spend()
    }

    /// Each login `p`'s source holds and what each spends now.
    pub(crate) fn rate_limits(
        &self,
        p: ProviderId,
    ) -> Vec<(String, Vec<taji_brokerage::queue::Spend>)> {
        self.plugin(p)
            .map(|source| source.rate_limits())
            .unwrap_or_default()
    }

    /// Whether `p`'s seated sign-in was refused as spent: only a new link
    /// repairs it.
    #[must_use]
    pub fn expired(&self, p: ProviderId) -> bool {
        self.plugin(p).is_ok_and(|source| source.expired())
    }

    /// Whether a refresh of `p`'s seated sign-in answered a new refresh token.
    #[must_use]
    pub fn rotated(&self, p: ProviderId) -> bool {
        self.plugin(p).is_ok_and(|source| source.rotated())
    }

    /// The vault opened after this hub booted: every registered source's
    /// credential is admitted as it holds them now, a seated source's too, so
    /// its next lookup finds a pair sealed while locked; the rows' venues and
    /// a data key it holds are seated as boot would have, where the root
    /// carried this hub across the unlock, a venue a row linked since
    /// included. A lock tears nothing down: the vault it holds locks in
    /// place, so only a client not yet built is refused.
    pub fn unlocked(&self, vault: Option<&Arc<UnlockedVault>>) {
        *lock(&self.vault) = vault.cloned();
        // A keyless source holds back no row's venue.
        let none_wanted = (lock(&self.wanted).iter())
            .all(|p| self.seat_of(*p).is_some_and(plugin::Seat::keyless));
        if vault.is_some() || none_wanted {
            self.want_rows();
        }
        {
            let _seating = lock(&self.seating);
            *lock(&self.locked) = self.locked_now();
        }
        let linked = self.seated();
        for p in self.registered() {
            self.admit(p);
            if !self.filed(p, &linked) {
                self.probe_source(p);
            } else if let Ok(source) = self.plugin(p)
                && let Some(plan) = source.replan(&self.cx(p))
            {
                let _seating = lock(&self.seating);
                if self.plugin(p).is_ok_and(|held| Arc::ptr_eq(&held, &source)) {
                    self.seat_grants(p, plan);
                }
            }
        }
    }

    /// Whether `p`'s source holds the seat [`Hub::file`] gave it: a venue's,
    /// its stream, since a row puts the venue among `linked` seated or not; a
    /// data key's, its place among `linked`, which only a filed seat gives.
    fn filed(&self, p: ProviderId, linked: &[ProviderId]) -> bool {
        if venue_provider(p) {
            lock(&self.clients).iter().any(|(q, _)| *q == p)
        } else {
            linked.contains(&p)
        }
    }

    /// Every venue a row on disk links joins `wanted`; none leaves it, which is
    /// [`Hub::relink_venue`]'s, with its client.
    fn want_rows(&self) {
        let linked = self.row_linked();
        let mut held = lock(&self.wanted);
        for provider in linked {
            if !held.contains(&provider) {
                held.push(provider);
            }
        }
    }

    /// `venue`'s credential changed under this hub (a rotation, a re-link or
    /// an unlink): its stream client, its REST client and its seat go, every
    /// wire and tick upstream on it lapses so the old client and its socket
    /// drop with their last holder, and a client is built again off the
    /// record `vault` holds now while a row on disk still links the venue.
    /// Every other provider keeps its upstreams.
    pub fn relink_venue(&self, venue: Venue, vault: Option<&Arc<UnlockedVault>>) {
        let Some(provider) = crate::venues::provider(venue) else {
            return;
        };
        *lock(&self.vault) = vault.cloned();
        self.lapse(
            provider,
            &format!("the {} credential changed", provider.wire()),
        );
        lock(&self.clients).retain(|(p, _)| *p != provider);
        lock(&self.rest).remove(&provider);
        let linked = self.row_linked().contains(&provider);
        {
            let mut held = lock(&self.wanted);
            held.retain(|p| *p != provider);
            if linked {
                held.push(provider);
            }
        }
        {
            let _seating = lock(&self.seating);
            *lock(&self.locked) = self.locked_now();
        }
        self.forget_learned(provider);
        if self.plugin(provider).is_ok() {
            if linked {
                self.probe_source(provider);
            } else {
                self.reseat(provider);
            }
        }
    }

    /// The providers the rows on disk link.
    fn row_linked(&self) -> Vec<ProviderId> {
        let rows = crate::accounts::read_all(&self.state_dir);
        wanted(rows.iter().map(Account::arm))
    }

    /// Every open wire and tick upstream on `provider` lapsed with `why`, its
    /// relay aborted: a later open of the same wire is a new upstream.
    fn lapse(&self, provider: ProviderId, why: &str) {
        self.lapse_wires(provider, why, |_| true);
        self.ticks.end(provider, why);
    }

    /// `provider`'s open wires `which` picks, lapsed saying `why`, their relays ended.
    fn lapse_wires(&self, provider: ProviderId, why: &str, which: impl Fn(&Wire) -> bool) {
        let open = lock(&self.open);
        let mut moved = false;
        for upstream in open
            .iter()
            .filter(|(wire, upstream)| {
                wire.provider == provider && !upstream.lapsed.load(Ordering::Relaxed) && which(wire)
            })
            .map(|(_, upstream)| upstream)
        {
            if let Some(relay) = &upstream.relay {
                relay.abort();
            }
            upstream.lapsed.store(true, Ordering::Relaxed);
            let _ = upstream.tx.send(FeedEvent::Lapsed(why.to_string()));
            moved = true;
        }
        drop(open);
        if moved {
            self.moved();
        }
    }

    /// The providers whose credential is sealed in a vault this hub holds no
    /// open session of: each row's venue whose record the vault header names,
    /// and each data key it names. Promptless: the header alone.
    #[must_use]
    pub fn locked(&self) -> Vec<ProviderId> {
        lock(&self.locked).clone()
    }

    /// Who a refusal for a credential that did not read names as held back: as
    /// [`Hub::locked`], which routes, and where the vault this hub holds was locked
    /// in place since, whatever it seals. Such a lock tears nothing down, so
    /// routing keeps the clients built, and only one not yet built gets here.
    #[must_use]
    pub(crate) fn withheld(&self) -> Vec<ProviderId> {
        if lock(&self.vault)
            .as_ref()
            .is_some_and(|vault| vault.is_locked())
        {
            return self.sealed();
        }
        self.locked()
    }

    /// [`Hub::locked`] as the vault and the disk stand now.
    fn locked_now(&self) -> Vec<ProviderId> {
        if lock(&self.vault).is_some() {
            return Vec::new();
        }
        self.sealed()
    }

    /// The providers a vault on disk seals a credential of. A locked row never
    /// reaches `wanted` (its arm did not bind), so the rows are read off disk.
    fn sealed(&self) -> Vec<ProviderId> {
        let Ok(handle) = taji_secrets::VaultHandle::open(&self.state_dir) else {
            return Vec::new();
        };
        let present = |record: &str| {
            taji_secrets::ProviderId::new(record).is_ok_and(|id| handle.present(&id))
        };
        let mut locked: Vec<ProviderId> = Vec::new();
        for row in crate::accounts::read_all(&self.state_dir) {
            if let Arm::Venue { venue, env } = row.arm()
                && crate::config::key_record(env, venue).is_some_and(present)
                && let Some(provider) = crate::venues::provider(venue)
                && !locked.contains(&provider)
            {
                locked.push(provider);
            }
        }
        let mut records: Vec<ProviderId> = (self.sources().iter())
            .filter(|source| source.facts().seat.record() && present(source.facts().id))
            .filter_map(|source| ProviderId::from_wire(source.facts().id))
            .collect();
        records.sort_by_key(|p| self.ties.listed(p.wire()));
        locked.extend(records);
        locked
    }

    /// This hub's records through the session's vault as it stands now.
    pub(crate) fn records(&self) -> Records {
        Records {
            state_dir: self.state_dir.clone(),
            vault: lock(&self.vault).clone(),
        }
    }

    /// What each linked key's plan grants, as far as its probes have said.
    #[must_use]
    pub fn grants(&self) -> grants::Grants {
        lock(&self.grants).clone()
    }

    /// `p`'s probed grants replaced by `classes` (a `None` class keeps its
    /// prior) and its learned refusals cleared, written under the state dir.
    pub fn seat_grants(
        &self,
        p: ProviderId,
        classes: BTreeMap<InstrumentClass, Option<grants::ClassGrant>>,
    ) {
        grants::seat(&self.grants, &self.state_dir, p, classes);
    }

    /// `p`'s plan refused `class` `product` at `span`: routing passes over `p`
    /// for it until `p`'s grants are seated again, a stream's refusal for
    /// streams alone. Memory only.
    pub fn learn_refusal(
        &self,
        p: ProviderId,
        class: InstrumentClass,
        product: DataProduct,
        span: products::Span,
    ) {
        let access = match span {
            products::Span::Live => Access::History,
            _ => Access::Refused,
        };
        grants::learn(&self.grants, p, class, product, access);
    }

    /// `p`'s learned refusals dropped, its probed grants kept: a relink may
    /// carry a plan that grants what the last refused.
    pub fn forget_learned(&self, p: ProviderId) {
        grants::forget_learned(&self.grants, p);
    }

    /// Everything known of `p`'s key's plan dropped, written under the state
    /// dir: the grants of the products only its options serve are its
    /// source's, which seats them as each option fares, so they stay.
    pub fn forget_grants(&self, p: ProviderId) {
        grants::forget(
            &self.grants,
            &self.state_dir,
            p,
            &grants::option_products(p),
        );
    }

    /// Every provider's key's grants dropped from memory, nothing written: a
    /// Forget took the file they were in, and the next probe seats them.
    /// Those its source seats for its options stay ([`Hub::forget_grants`]).
    pub fn forget_every_grant(&self) {
        grants::forget_every(&self.grants);
    }

    /// `p`'s key is unlinked: its seat emptied, its wires and tick upstreams
    /// lapsed, its plan forgotten, and the next read neither asks nor names it.
    pub fn unlink_data(&self, p: ProviderId) {
        match p {
            _ if self.plugin(p).is_ok() => {
                self.reseat(p);
            }
            _ => return,
        }
        self.lapse(p, &format!("{} unlinked", p.wire()));
        lock(&self.wanted).retain(|provider| *provider != p);
        self.forget_grants(p);
    }

    /// The window's first chart drew: each source warms what its first read
    /// would otherwise wait on ([`plugin::Source::painted`]).
    pub fn painted(&self) {
        for source in self.sources() {
            if let Some(p) = ProviderId::from_wire(source.facts().id) {
                source.painted(&self.cx(p));
            }
        }
    }

    /// The state dir this hub reads its records and settings off.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// The root of the store this hub reads and writes, whose catalog lists
    /// its datasets ([`store::list_product`]).
    #[must_use]
    pub fn store_root(&self) -> &Path {
        &self.store.root
    }

    /// The providers whose data is off now: none is routed to, and each
    /// newly off one's open upstreams lapse, so their consumers re-attach
    /// through the providers still on. Each seated one that entered or left
    /// the list is told whether it is read ([`plugin::Source::switch`]).
    pub fn data_off(&self, off: Vec<ProviderId>) {
        let seating = lock(&self.seating);
        let (newly, again): (Vec<ProviderId>, Vec<ProviderId>) = {
            let mut held = lock(&self.off);
            let newly = off.iter().filter(|p| !held.contains(p)).copied().collect();
            let again = held.iter().filter(|p| !off.contains(p)).copied().collect();
            *held = off;
            (newly, again)
        };
        let (wanted, seats) = (lock(&self.wanted).clone(), lock(&self.seats).clone());
        for (p, on) in
            (newly.iter().map(|p| (*p, false))).chain(again.into_iter().map(|p| (p, true)))
        {
            if wanted.contains(&p) {
                // A provider its row wants and its seat does not read stays off.
                self.switch(p, on && seats.contains(&p));
            }
        }
        drop(seating);
        for provider in newly {
            self.lapse(provider, &source::off_words(provider));
        }
    }

    /// The options switched on now, each `(provider, key)`
    /// ([`plugin::Facts::options`]): each source one entered or left the list
    /// of is told its option is on where it is read ([`Hub::file`]'s seat
    /// filed, its data on), else off.
    pub fn options_on(&self, on: Vec<(ProviderId, &'static str)>) {
        let seating = lock(&self.seating);
        let moved: Vec<_> = {
            let mut held = lock(&self.options);
            let moved = (held.iter().chain(&on))
                .filter(|option| held.contains(option) != on.contains(option))
                .copied()
                .collect();
            held.clone_from(&on);
            moved
        };
        let off_now: Vec<_> = moved.iter().filter(|o| !on.contains(o)).copied().collect();
        let (seats, off) = (lock(&self.seats).clone(), self.off());
        for (p, key) in moved {
            if let Ok(source) = self.plugin(p) {
                let read = seats.contains(&p) && !off.contains(&p);
                source.option(&self.cx(p), key, read && on.contains(&(p, key)));
            }
        }
        drop(seating);
        for (p, key) in off_now {
            self.lapse_option(p, key);
        }
    }

    /// `provider`'s open bar wires of what `key` alone serves lapsed, saying it is switched off; the
    /// rest, and the tick holds the plan refusal moves, go on.
    fn lapse_option(&self, provider: ProviderId, key: &str) {
        let Ok(source) = self.plugin(provider) else {
            return;
        };
        let Some(option) = source.facts().options.iter().find(|o| o.key == key) else {
            return;
        };
        let why = source::option_off_words(provider, key);
        self.lapse_wires(provider, &why, |wire| {
            wire.item
                .class()
                .is_some_and(|class| option.products.contains(&(class, DataProduct::Bars)))
        });
    }

    /// [`Hub::data_off`]'s providers.
    pub(crate) fn off(&self) -> Vec<ProviderId> {
        lock(&self.off).clone()
    }

    /// `p`'s worker ask filed: `why` it made none, or `None` where it made one.
    pub(crate) fn unseat(&self, p: ProviderId, why: Option<String>) {
        let mut held = lock(&self.unseated);
        held.retain(|(q, _)| *q != p);
        held.extend(why.map(|why| (p, why)));
    }

    /// Back once every write its store queued before this call has landed
    /// ([`Store::settled`]).
    ///
    /// # Errors
    /// The store's words.
    pub fn settled(&self) -> Result<(), String> {
        self.store.settled()
    }

    /// Each provider whose data is on that did not seat for want of its
    /// worker or for its plugin's refusal, with what a read of it is refused:
    /// `<p> is not running: <why>`.
    #[must_use]
    pub fn unseated(&self) -> Vec<(ProviderId, String)> {
        let off = self.off();
        (lock(&self.unseated).iter())
            .filter(|(p, _)| !off.contains(p))
            .map(|(p, why)| (*p, format!("{} is not running: {why}", p.wire())))
            .collect()
    }

    /// `p`'s source, linked while this hub runs on a check that learned no
    /// plan: seated off the key the session's `vault` holds and probed, as
    /// boot seats and probes it.
    pub fn link_probed(&self, p: ProviderId, vault: Option<&Arc<UnlockedVault>>) {
        *lock(&self.vault) = vault.cloned();
        self.probe_source(p);
    }

    /// The providers this hub reads, best first: those [`Hub::seated`] whose
    /// data is not off.
    pub(crate) fn linked(&self) -> Vec<ProviderId> {
        let off = self.off();
        let mut linked = self.seated();
        linked.retain(|p| !off.contains(p));
        linked
    }

    /// [`Hub::carries`]' wanted providers, each session source while its
    /// venue's arm holds a session, then the keyless ones seated, in
    /// [`Ties::listed`]'s order; a provider the build does not name
    /// ([`Ties::names`]) after them all, by id.
    fn seated(&self) -> Vec<ProviderId> {
        let mut linked = lock(&self.wanted).clone();
        let keyless = |p: &ProviderId| self.seat_of(*p).is_some_and(plugin::Seat::keyless);
        let mut tail: Vec<ProviderId> = linked.iter().copied().filter(keyless).collect();
        tail.sort_by_key(|p| self.ties.listed(p.wire()));
        linked.retain(|p| !keyless(p));
        for source in self.sources() {
            if source.facts().seat == plugin::Seat::Session
                && let Some(p) = ProviderId::from_wire(source.facts().id)
                && source.in_session(&self.cx(p))
            {
                linked.push(p);
            }
        }
        linked.extend(tail);
        linked.sort_by_key(|p| Some(p.wire()).filter(|id| !self.ties.names(id)));
        linked
    }

    /// Does this hub open nothing a hub booted over these rows would not, and
    /// hold a stream client for every venue it links? The one question a
    /// re-seat asks: a hub that carries survives it, clients, subscriptions
    /// and watermarks intact. A provider the rows no longer want does not
    /// carry; one they want that this hub never linked does, once
    /// [`Hub::unlocked`] has seated it (a first link beside the sim row). A
    /// linked venue this hub holds no stream client for while the vault holds
    /// a row's record of it (booted locked, or its client did not build) does
    /// not carry, so the boot after an unlock builds it; with no record (an
    /// unlink, the row still on disk) no hub could, so it carries.
    #[must_use]
    pub fn carries(
        &self,
        accounts: &[Account],
        state_dir: &Path,
        vault: Option<&Arc<UnlockedVault>>,
    ) -> bool {
        let records = Records {
            state_dir: state_dir.to_path_buf(),
            vault: vault.cloned(),
        };
        let want = wanted(accounts.iter().map(Account::arm));
        let handle = taji_secrets::VaultHandle::open(state_dir).ok();
        let sealed = |provider: &ProviderId| {
            accounts.iter().any(|row| match row.arm() {
                Arm::Venue { venue, env } => {
                    crate::venues::provider(venue) == Some(*provider)
                        && crate::config::key_record(env, venue).is_some_and(|record| {
                            handle.as_ref().is_some_and(|handle| {
                                taji_secrets::ProviderId::new(record)
                                    .is_ok_and(|id| handle.present(&id))
                            })
                        })
                }
                Arm::Sim => false,
            })
        };
        let linked = lock(&self.wanted).clone();
        let clients = lock(&self.clients);
        // Any other source answers its own link, the same in any hub; one
        // whose reads ask its record anew only while that record reads.
        linked.iter().all(|p| match self.seat_of(*p) {
            _ if venue_provider(*p) => {
                want.contains(p) && (clients.iter().any(|(q, _)| q == p) || !sealed(p))
            }
            Some(seat) if seat.anew() => self.data_key(*p, &records).is_ok(),
            _ => self.plugin(*p).is_ok(),
        })
    }

    /// [`Hub::source`]'s first for `item`'s live `timeframe` bars that holds a
    /// stream client, the client and its [`delay_s`].
    ///
    /// # Errors
    /// [`ReadError::NotLinked`] for a pin not linked here, else
    /// [`ReadError::NotServed`] saying why no linked provider streams the class.
    fn bars_stream(
        &self,
        item: &Subject,
        class: InstrumentClass,
        timeframe: Timeframe,
        session: EquitySession,
        policy: &Policy,
    ) -> Result<BarsStream, ReadError> {
        let live = live_bars(item, timeframe, session.vendor(class));
        let skipped = match self.judged(&live, products::Span::Live, class, policy) {
            Ok((order, skipped)) => {
                if let Some((provider, client)) = self.client_of(&order) {
                    return Ok((
                        provider,
                        client,
                        delay_s(provider, class, Some(DataProduct::Bars), &self.grants()),
                    ));
                }
                skipped
                    .into_iter()
                    .map(|(provider, reason)| Skipped {
                        provider,
                        reason,
                        continuous: false,
                    })
                    .collect()
            }
            Err(ReadError::NotServed { skipped, .. }) => skipped,
            Err(e) => return Err(e),
        };
        // A delayed plan does stream: the refusal says what admits it.
        let lagged = skipped
            .iter()
            .find(|s| s.reason.ends_with(grants::PASS_LAGGED));
        let reason = format!(
            "no linked provider streams {} bars{}",
            class.wire(),
            lagged.map_or_else(String::new, |s| format!(
                "; {}: {}",
                s.provider.wire(),
                s.reason
            ))
        );
        Err(ReadError::NotServed {
            tried: Vec::new(),
            product: DataProduct::Bars,
            class: Some(class),
            skipped,
            reason,
        })
    }

    /// The first of `order` this hub holds a stream client for.
    fn client_of(&self, order: &[ProviderId]) -> Option<(ProviderId, Arc<dyn LiveStream>)> {
        let clients = lock(&self.clients);
        order.iter().find_map(|p| {
            clients
                .iter()
                .find(|(c, _)| c == p)
                .map(|(_, client)| (*p, client.clone()))
        })
    }

    /// Attach to `provider`'s upstream for `(symbol, timeframe)`, opening it
    /// when nothing holds it yet: an intraday one above its base folded off
    /// the base wire ([`feed::base`]: 1 s for seconds, 1m for the rest) on
    /// `session`'s grid, one rule for every vendor (a gateway source may stream
    /// some natively; folded, it shares the base socket and closes as every
    /// other wire does). An equity's `24h` minutes are a wire of their
    /// own: they route apart from its other sessions' ([`source`] ranks the
    /// live provider first, overnight one with the night).
    ///
    /// # Errors
    /// [`source::off`] where `provider`'s data was switched off since it was
    /// chosen.
    fn open(
        self: &Arc<Self>,
        provider: ProviderId,
        client: Arc<dyn LiveStream>,
        item: &Subject,
        timeframe: Timeframe,
        session: EquitySession,
    ) -> Result<Bars, ReadError> {
        let class = item.class();
        // D, W and M bars are the regular session's whole, and a future's tape
        // is its Globex session, its view only keying the fold: no cut.
        let cut = class
            .map(|c| (c, session.for_bars(c, timeframe).tape(c, timeframe)))
            .filter(|&(c, s)| timeframe.is_intraday() && store::cuts(c, s));
        // The class's view ([`EquitySession::for_bars`]): a class that trades
        // its own hours alone views its default.
        let session = class.map_or(EquitySession::Regular, |class| {
            session.for_bars(class, timeframe)
        });
        let base = timeframe.is_intraday() && timeframe == feed::base(timeframe);
        let folds = timeframe.is_intraday() && !base;
        let night = base && session == EquitySession::H24;
        let wire = Wire {
            provider,
            item: item.clone(),
            timeframe,
            session: (folds || night).then_some(session),
        };
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Judged off this lock: switched off since, [`Hub::data_off`] has
        // lapsed its wires or waits on it.
        if self.off().contains(&provider) {
            return Err(source::off(provider));
        }
        // A lapsed upstream is replaced, not joined: its relay is over. Its own
        // consumers keep their `Lapsed` and detach from it alone.
        if open
            .get(&wire)
            .is_some_and(|dead| dead.lapsed.load(Ordering::Relaxed))
            && let Some(dead) = open.remove(&wire)
            && let Some(relay) = dead.relay
        {
            relay.abort();
        }
        if timeframe == Timeframe::Daily {
            let mut closers = lock(&self.closers);
            match closers.get(&provider) {
                // A sleeping closer recomputes its wake with this wire in it.
                Some((_, woken)) => woken.notify_one(),
                None => {
                    let woken = Arc::new(tokio::sync::Notify::new());
                    let closer =
                        spawn_closer(&self.runtime, Arc::downgrade(self), provider, woken.clone());
                    closers.insert(provider, (closer, woken));
                }
            }
        }
        let mut opened = false;
        let entry = open.entry(wire.clone()).or_insert_with(|| {
            opened = true;
            // A subscribe after a leave of the same key goes after it.
            let left = lock(&self.leaving)
                .get(&(provider, item.clone(), timeframe))
                .filter(|left| left.peek().is_none())
                .cloned();
            let tx = broadcast::channel(DEPTH).0;
            let lapsed = Arc::new(AtomicBool::new(false));
            let delivered = Arc::new(feed::Delivered::default());
            Open {
                relay: (timeframe != Timeframe::Daily).then(|| {
                    spawn_relay(
                        &self.runtime,
                        Arc::downgrade(self),
                        client,
                        &wire,
                        tx.clone(),
                        lapsed.clone(),
                        delivered.clone(),
                        left,
                    )
                }),
                tx,
                consumers: 0,
                since: taji_types::clock::now(),
                lapsed,
                delivered,
            }
        });
        entry.consumers += 1;
        let rx = entry.tx.subscribe();
        let upstream = entry.lapsed.clone();
        let delivered = entry.delivered.clone();
        if opened {
            self.moved();
        }
        Ok(Bars {
            rx,
            hub: self.clone(),
            wire,
            upstream,
            delivered,
            cut,
            routed: None,
        })
    }

    /// Every open upstream, as `data/hub` reads it.
    #[must_use]
    pub fn rows(&self) -> Vec<Upstream> {
        let open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut rows: Vec<Upstream> = open
            .iter()
            .map(|(wire, upstream)| Upstream {
                provider: wire.provider.wire(),
                symbol: wire.item.to_string(),
                timeframe: wire.timeframe.to_string(),
                consumers: upstream.consumers,
                since: upstream.since.to_string(),
                bars: upstream.delivered.bars(),
                last_bar_utc: upstream.delivered.last_utc(),
                last_tick_utc: upstream.delivered.tick(),
                status: if upstream.lapsed.load(Ordering::Relaxed) {
                    UpstreamStatus::Lapsed
                } else if upstream.delivered.dialing() {
                    UpstreamStatus::Dialing
                } else {
                    UpstreamStatus::Live
                },
            })
            .collect();
        rows.sort_by(|a, b| {
            (a.provider, &a.symbol, &a.timeframe).cmp(&(b.provider, &b.symbol, &b.timeframe))
        });
        rows
    }

    /// One consumer let go. The LAST one closes the vendor upstream — a socket
    /// nobody reads is a subscription spent on nothing.
    fn detach(&self, wire: &Wire, which: &Arc<AtomicBool>) {
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(upstream) = open
            .get_mut(wire)
            .filter(|upstream| Arc::ptr_eq(&upstream.lapsed, which))
        else {
            return;
        };
        upstream.consumers = upstream.consumers.saturating_sub(1);
        if upstream.consumers > 0 {
            return;
        }
        if let Some(relay) = &upstream.relay {
            relay.abort();
        }
        open.remove(wire);
        self.moved();
        // Another session's wire of the same key still holds the subscription.
        if wire.subscribes()
            && !open.iter().any(|(w, o)| {
                (w.provider, &w.item, w.timeframe) == (wire.provider, &wire.item, wire.timeframe)
                    && !o.lapsed.load(Ordering::Relaxed)
            })
        {
            self.leave(wire);
        }
        if wire.timeframe == Timeframe::Daily
            && !open
                .keys()
                .any(|w| w.provider == wire.provider && w.timeframe == Timeframe::Daily)
            && let Some((closer, _)) = lock(&self.closers).remove(&wire.provider)
        {
            closer.abort();
        }
    }

    /// Let go of `wire`'s vendor subscription, after any leave of it still in
    /// flight; a subscribe of the key from here on waits for this one.
    fn leave(&self, wire: &Wire) {
        use futures_util::FutureExt;
        let Some((_, client)) = self.client_of(&[wire.provider]) else {
            return;
        };
        let key = (wire.provider, wire.item.clone(), wire.timeframe);
        let mut leaving = lock(&self.leaving);
        leaving.retain(|_, left| left.peek().is_none());
        let prior = leaving.remove(&key);
        let (item, timeframe) = (key.1.clone(), key.2);
        let left = async move {
            if let Some(prior) = prior {
                prior.await;
            }
            if let Err(e) = client.unsubscribe(&item, timeframe).await {
                log::warn!("hub: unsubscribe {item} {timeframe}: {e}");
            }
        }
        .boxed()
        .shared();
        leaving.insert(key, left.clone());
        self.runtime.spawn(left);
    }

    /// The hub's now: the wall clock, or a test's held one ([`Hub::clock_at`]).
    pub(crate) fn wall(&self) -> i64 {
        #[cfg(any(test, feature = "test-support"))]
        if let Some((at, read)) = *lock(&self.clock) {
            return at + i64::try_from(read.elapsed().as_secs()).unwrap_or(i64::MAX);
        }
        taji_types::clock::now().as_second()
    }

    /// How long until [`Self::wall`] reads `at`; nothing once it has.
    pub(crate) fn until(&self, at: i64) -> Duration {
        #[cfg(any(test, feature = "test-support"))]
        if let Some((held, read)) = *lock(&self.clock) {
            let wait = Duration::from_secs(u64::try_from(at - held).unwrap_or(0));
            return wait.saturating_sub(read.elapsed());
        }
        let left = jiff::Timestamp::from_second(at)
            .map(|at| at.duration_since(taji_types::clock::now()))
            .unwrap_or_default();
        Duration::try_from(left).unwrap_or_default()
    }

    /// A buy of `cost_usd` from `provider` held to the device ceiling
    /// ([`budget::gate`]), and its reservation, which the buy's [`Paid`]
    /// carries; nothing to pay is never held.
    ///
    /// # Errors
    /// The gate's [`ReadError::Budget`].
    pub(crate) fn hold_buy(
        &self,
        cost_usd: Decimal,
        provider: ProviderId,
    ) -> Result<Option<Arc<store::Reservation>>, ReadError> {
        if cost_usd.is_zero() {
            return Ok(None);
        }
        let ceiling = budget::ceiling(&self.state_dir);
        budget::gate(&self.store, ceiling, cost_usd, false, Some(provider), None)
            .map(|(_, held)| held)
    }

    /// The symbols of `provider`'s open, unlapsed `D` wires, sorted so a
    /// batch is reproducible.
    fn daily_wires(&self, provider: ProviderId) -> Vec<Subject> {
        let mut items: Vec<Subject> = lock(&self.open)
            .iter()
            .filter(|(w, open)| {
                w.provider == provider
                    && w.timeframe == Timeframe::Daily
                    && !open.lapsed.load(Ordering::Relaxed)
            })
            .map(|(w, _)| w.item.clone())
            .collect();
        items.sort_by_cached_key(ToString::to_string);
        items
    }

    /// `row` relayed `Closed` on `provider`'s `D` wire of `item`, if still open.
    fn close_wire(&self, provider: ProviderId, item: &Subject, row: OHLCV) {
        let open = lock(&self.open);
        let wire =
            |w: &&Wire| (w.provider, &w.item, w.timeframe) == (provider, item, Timeframe::Daily);
        if let Some((_, upstream)) = open.iter().find(|(w, _)| wire(w)) {
            let event = FeedEvent::closed(row);
            upstream.delivered.forwarded(&event);
            let _ = upstream.tx.send(event);
        }
    }

    /// `provider`'s `D` wire of `item`, if still open, told why it has no bar.
    fn refuse_wire(&self, provider: ProviderId, item: &Subject, error: ReadError) {
        let open = lock(&self.open);
        let wire =
            |w: &&Wire| (w.provider, &w.item, w.timeframe) == (provider, item, Timeframe::Daily);
        if let Some((_, upstream)) = open.iter().find(|(w, _)| wire(w)) {
            let _ = upstream.tx.send(FeedEvent::Refused(error));
        }
    }
}

/// One prefetched series' identity: what the batch bought, under the piece it
/// was bought for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Prefetch {
    /// The ask's index in [`Hub::many_on`]'s asks.
    ask: usize,
    timeframe: Timeframe,
    adjustment: Adjustment,
    from: i64,
    to: i64,
}

/// A cache under `dir` holding one 1m bar of `symbol`. Tests only.
#[cfg(test)]
pub(crate) fn one_bar(dir: &Path, symbol: &str, bar: OHLCV) -> Store {
    let store = Store::new(dir.join("datasets"));
    let series = store::Series {
        symbol: symbol.into(),
        class: InstrumentClass::Equity,
        interval: Interval::OneMinute,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    };
    let write = store::Piece::new(
        series,
        &[bar],
        (bar.time, bar.time + 60),
        bar.time,
        None,
        None,
    )
    .expect("a piece");
    store.extend(write).expect("the bar is queued");
    store.settled().expect("the bar is stored");
    store
}

/// The `taji_sim` row's prices: the newest stored 1m bar of a symbol, a
/// watched symbol's live closed bars and its minute forming, its last print
/// off those or its quote stream, and the hub's live quote of an equity, a coin
/// or a spread's leg where a provider streams one.
#[derive(Debug)]
pub struct HubMarks {
    hub: Arc<Hub>,
    held: Arc<Mutex<HashMap<String, Held>>>,
    live: Arc<Mutex<HashMap<String, Live>>>,
    /// One send per live bar, quote or print a held symbol folds: the sim row's
    /// reconcile wake.
    wake: broadcast::Sender<()>,
    /// The leg sets whose net is read off the vendor, each logged once.
    fell_back: Mutex<BTreeSet<String>>,
}

/// One symbol's 1m upstream, held from the sim's `watch` while its orders are
/// read: the store holds no minute past its last vendor read.
struct Live {
    /// The task folding the upstream in; `None` once it lapsed, until the next
    /// ask reopens it. Dropping the hold aborts it, which detaches.
    pump: Option<tokio::task::AbortHandle>,
    closed: Vec<OHLCV>,
    /// The newest update of the minute after the last closed one.
    forming: Option<OHLCV>,
    /// When a frame last moved the close or the volume, and the close then.
    printed: Option<stadium::sim::Print>,
    asked: std::time::Instant,
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(pump) = &self.pump {
            pump.abort();
        }
    }
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("held", &self.pump.is_some())
            .field("closed", &self.closed.len())
            .field("forming", &self.forming.is_some())
            .finish()
    }
}

/// One symbol's quote upstream, held while the sim asks for it.
#[derive(Debug)]
struct Held {
    /// The task folding the upstream in; `None` once it lapsed or a reopen
    /// was refused, until `retry_at`. Dropping the hold aborts it.
    pump: Option<tokio::task::AbortHandle>,
    retry_at: Option<std::time::Instant>,
    /// Reopens refused in a row: each doubles the wait, 250 ms to 5 s.
    refusals: u32,
    /// `None` from a lapse until the reopened upstream's first quote: nothing
    /// prices off a quote older than the lapse.
    newest: Option<stadium::sim::Quote>,
    /// The newest print the upstream carried, `None` from a lapse as `newest`:
    /// a source that streams prints and no book is heard through it.
    printed: Option<stadium::sim::Print>,
    asked: std::time::Instant,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(pump) = &self.pump {
            pump.abort();
        }
    }
}

/// A hold no order has asked for in this long detaches.
const QUOTE_IDLE: Duration = Duration::from_secs(120);

impl HubMarks {
    #[must_use]
    pub fn new(hub: Arc<Hub>) -> Self {
        Self {
            hub,
            held: Arc::new(Mutex::new(HashMap::new())),
            live: Arc::new(Mutex::new(HashMap::new())),
            wake: broadcast::channel(16).0,
            fell_back: Mutex::default(),
        }
    }

    /// Wakes on every live bar, quote and print a held symbol folds, so the
    /// sim's reconcile judges its resting orders as each arrives.
    pub fn wakes(&self) -> broadcast::Receiver<()> {
        self.wake.subscribe()
    }

    /// [`stadium::sim::Marks::net`]: off each leg's held quote stream where
    /// every leg holds a quote, else one [`read::read_net`].
    async fn net_of(
        &self,
        legs: &[taji_brokerage::intent::Leg],
    ) -> Option<stadium::sim::SpreadMark> {
        use futures_util::FutureExt;
        if let Some(mark) = self.held_net(legs) {
            return Some(mark);
        }
        let read = std::panic::AssertUnwindSafe(read::read_net(&*self.hub, legs))
            .catch_unwind()
            .await
            .ok();
        read.and_then(Result::ok)
            .and_then(|net| spread_mark(net.net, net.legs.iter().map(|leg| &leg.row)))
    }

    /// `legs`' net off each leg's held quote, netted by the legs read's
    /// [`taji_brokerage::spread::net`]; `None`, logged once until a held net
    /// answers again, while a leg holds none.
    fn held_net(&self, legs: &[taji_brokerage::intent::Leg]) -> Option<stadium::sim::SpreadMark> {
        let rows = legs
            .iter()
            .map(|leg| {
                let taji_brokerage::Instrument::Option { root, .. } = &leg.instrument else {
                    return None;
                };
                let contract = leg.instrument.id();
                let quote = self.hold_quote(InstrumentClass::Option, &contract)?;
                let mut row = taji_brokerage::chain::ChainRow::listing(
                    taji_brokerage::chain::underlying_of(root),
                    &contract,
                )?;
                (row.bid, row.ask, row.ts) = (Some(quote.bid), Some(quote.ask), Some(quote.at));
                Some(row.with_mid())
            })
            .collect::<Vec<_>>();
        let set = legs
            .iter()
            .map(|leg| leg.instrument.id())
            .collect::<Vec<_>>()
            .join(",");
        let Some(rows) = rows.into_iter().collect::<Option<Vec<_>>>() else {
            if lock(&self.fell_back).insert(set.clone()) {
                log::info!("sim: a leg of {set} streams no quote; its net is read off the vendor");
            }
            return None;
        };
        lock(&self.fell_back).remove(&set);
        spread_mark(taji_brokerage::spread::net(legs, &rows)?, rows.iter())
    }

    /// `read` of `symbol`'s watched upstream, reopening it after a lapse;
    /// `None` unwatched.
    fn live<T>(&self, symbol: &str, read: impl FnOnce(&Live) -> T) -> Option<T> {
        let now = std::time::Instant::now();
        let mut live = lock(&self.live);
        live.retain(|_, l| now.duration_since(l.asked) < QUOTE_IDLE);
        let entry = live.get_mut(symbol)?;
        entry.asked = now;
        if entry.pump.is_none() {
            entry.pump = self.pump(symbol);
        }
        Some(read(entry))
    }

    /// Opens `symbol`'s 1m upstream and folds each event into its [`Live`] as
    /// it arrives, then wakes. Ends on a lapse, a closed upstream, or the first
    /// event after the hold idled out.
    fn pump(&self, symbol: &str) -> Option<tokio::task::AbortHandle> {
        let item = untyped_item(symbol)?;
        let mut bars = (self.hub)
            .stream(&minutes(&item, EquitySession::Extended), &Policy::default())
            .ok()?;
        let (live, wake, symbol) = (self.live.clone(), self.wake.clone(), symbol.to_string());
        let source = bars.provider();
        let task = self.hub.runtime.spawn(async move {
            loop {
                let event = bars.recv().await;
                let mut live = lock(&live);
                let Some(entry) = live.get_mut(&symbol) else {
                    return;
                };
                if entry.asked.elapsed() >= QUOTE_IDLE {
                    live.remove(&symbol);
                    return;
                }
                // A frame whose close or volume moved carries a new print.
                let print = |bar: &OHLCV, entry: &mut Live| {
                    let last = entry.forming.or(entry.closed.last().copied());
                    if last.is_none_or(|l| {
                        (l.time, l.close, l.volume) != (bar.time, bar.close, bar.volume)
                    }) {
                        // A live-only upstream: its prints are not delayed.
                        entry.printed = Some(stadium::sim::Print {
                            at: taji_types::clock::now(),
                            price: bar.close,
                            source,
                            delayed: false,
                        });
                    }
                };
                match event {
                    Some(Update::Closed { bar, .. }) => {
                        let bar = OHLCV::from(bar);
                        print(&bar, entry);
                        if entry.forming.is_some_and(|f| f.time <= bar.time) {
                            entry.forming = None;
                        }
                        entry.closed.push(bar);
                        let keep = entry.closed.len().saturating_sub(24 * 60);
                        entry.closed.drain(..keep);
                    }
                    Some(Update::Forming { bar, .. }) => {
                        let bar = OHLCV::from(bar);
                        print(&bar, entry);
                        entry.forming = Some(bar);
                    }
                    Some(Update::Lapsed { .. }) | None => {
                        entry.pump = None;
                        entry.forming = None;
                        return;
                    }
                    Some(_) => continue,
                }
                drop(live);
                let _ = wake.send(());
            }
        });
        Some(task.abort_handle())
    }

    /// `symbol`'s newest `limit` stored 1m bars: a tail read off the store
    /// alone.
    fn stored_minutes(&self, symbol: &str, limit: usize) -> Vec<OHLCV> {
        let now = taji_types::clock::now().as_second();
        let g = Get {
            timeframe: Some(Timeframe::OneMinute),
            limit: Some(limit),
            ..Get::new(
                DataProduct::Bars,
                untyped_item(symbol).into_iter().collect(),
                now,
            )
        };
        let store_only = Policy {
            store_only: true,
            ..Policy::default()
        };
        sole_part(read::held_bars_at(
            &self.hub.store,
            &g,
            &store_only,
            false,
            &self.hub.grants(),
            now,
        ))
        .ok()
        .and_then(|part| part.rows.batch().map(taji_brokerage::read::ohlcv))
        .unwrap_or_default()
    }

    /// Holds `symbol`'s quote upstream as `class`, opening or reopening its
    /// pump, and answers its newest quote; `None` where none opens and none is
    /// held.
    fn hold_quote(&self, class: InstrumentClass, symbol: &str) -> Option<stadium::sim::Quote> {
        let now = std::time::Instant::now();
        let mut held = lock(&self.held);
        held.retain(|_, h| now.duration_since(h.asked) < QUOTE_IDLE);
        let entry = match held.entry(symbol.to_string()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => slot.insert(Held {
                pump: Some(self.quote_pump(symbol, self.open(class, symbol)?)),
                retry_at: None,
                refusals: 0,
                newest: None,
                printed: None,
                asked: now,
            }),
        };
        entry.asked = now;
        if entry.pump.is_none() && entry.retry_at.is_none_or(|at| now >= at) {
            match self.open(class, symbol) {
                Some(ticks) => {
                    entry.pump = Some(self.quote_pump(symbol, ticks));
                    entry.refusals = 0;
                }
                None => {
                    entry.retry_at = Some(
                        now + Duration::from_millis(250 << entry.refusals.min(5))
                            .min(Duration::from_secs(5)),
                    );
                    entry.refusals += 1;
                }
            }
        }
        entry.newest
    }

    /// Folds `ticks` into `symbol`'s [`Held`] as each quote arrives, then
    /// wakes. Ends on a lapse, a refusal, a closed upstream, or the first
    /// event after the hold idled out.
    fn quote_pump(&self, symbol: &str, mut ticks: Feed) -> tokio::task::AbortHandle {
        let (held, wake, symbol) = (self.held.clone(), self.wake.clone(), symbol.to_string());
        self.hub
            .runtime
            .spawn(async move {
                loop {
                    let event = ticks.recv().await;
                    let mut held = lock(&held);
                    let Some(entry) = held.get_mut(&symbol) else {
                        return;
                    };
                    if entry.asked.elapsed() >= QUOTE_IDLE {
                        held.remove(&symbol);
                        return;
                    }
                    match event {
                        // A one-sided book unprices the symbol rather than
                        // carry the old side forward.
                        Some(Update::Quote(row)) => entry.newest = quote_of(&row),
                        Some(Update::Trade(tick)) => {
                            entry.printed = print_of(&tick).or(entry.printed);
                        }
                        Some(Update::Shut { .. }) => entry.newest = None,
                        Some(Update::Lapsed { .. } | Update::Refused(_)) | None => {
                            entry.pump = None;
                            entry.newest = None;
                            entry.printed = None;
                            entry.retry_at = Some(std::time::Instant::now());
                            return;
                        }
                        Some(_) => continue,
                    }
                    drop(held);
                    let _ = wake.send(());
                }
            })
            .abort_handle()
    }

    fn open(&self, class: InstrumentClass, symbol: &str) -> Option<Feed> {
        self.hub
            .stream(&quote_ask(class, symbol), &quote_hold())
            .ok()
    }
}

/// Every quote hold admits a delayed feed, last.
fn quote_hold() -> Policy {
    Policy {
        lagged: true,
        ..Policy::default()
    }
}

/// `symbol`'s quotes as `class`, every session.
fn quote_ask(class: InstrumentClass, symbol: &str) -> StreamAsk {
    StreamAsk {
        product: DataProduct::Quotes,
        symbols: Subject::of_row(class, symbol).into_iter().collect(),
        timeframe: None,
        since_utc: None,
        session: Some(EquitySession::H24),
        words: BTreeMap::new(),
    }
}

/// The pumps hold the maps, not the marks: clearing them is what stops them.
impl Drop for HubMarks {
    fn drop(&mut self) {
        lock(&self.live).clear();
        lock(&self.held).clear();
    }
}

impl stadium::sim::Marks for HubMarks {
    /// The hub's net of the legs, each leg's mid beside it.
    fn net<'a>(
        &'a self,
        legs: &'a [taji_brokerage::intent::Leg],
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<stadium::sim::SpreadMark>> + Send + 'a>> {
        Box::pin(self.net_of(legs))
    }

    fn last(&self, symbol: &str) -> Option<stadium::sim::Mark> {
        mark(&self.stored_minutes(symbol, 1).pop()?)
    }

    fn quote(&self, symbol: &str) -> Option<stadium::sim::Quote> {
        self.hold_quote(InstrumentClass::of_symbol(symbol), symbol)
    }

    /// The newer of the 1m upstream's print and the quote stream's.
    fn print(&self, symbol: &str) -> Option<stadium::sim::Print> {
        let streamed = lock(&self.held).get(symbol).and_then(|held| held.printed);
        let pumped = self.live(symbol, |live| live.printed).flatten();
        streamed.into_iter().chain(pumped).max_by_key(|p| p.at)
    }

    /// Off the newest day of stored 1m bars, and a watched symbol's live closed
    /// ones: an order unread for longer than that is judged from the day's
    /// first bar.
    fn since(&self, symbol: &str, after: jiff::Timestamp) -> Vec<stadium::sim::Mark> {
        let after = after.as_second();
        let mut bars = self.stored_minutes(symbol, 24 * 60);
        bars.extend(
            self.live(symbol, |live| live.closed.clone())
                .unwrap_or_default(),
        );
        bars.sort_by_key(|bar| bar.time);
        bars.dedup_by_key(|bar| bar.time);
        bars.iter()
            .filter(|bar| bar.time + 60 > after)
            .filter_map(mark)
            .collect()
    }

    /// Opens `symbol`'s 1m upstream, and an equity's or a coin's quotes, or keeps
    /// the ones held; a hold detaches once neither this nor a read has asked for
    /// `QUOTE_IDLE`.
    fn watch(&self, symbol: &str) {
        let class = InstrumentClass::of_symbol(symbol);
        if matches!(class, InstrumentClass::Equity | InstrumentClass::Crypto) {
            self.hold_quote(class, symbol);
        }
        let now = std::time::Instant::now();
        let mut live = lock(&self.live);
        if let Some(held) = live.get_mut(symbol) {
            held.asked = now;
            if held.pump.is_none() {
                held.pump = self.pump(symbol);
            }
            return;
        }
        let Some(pump) = self.pump(symbol) else {
            return;
        };
        live.insert(
            symbol.to_string(),
            Live {
                pump: Some(pump),
                closed: Vec::new(),
                forming: None,
                printed: None,
                asked: now,
            },
        );
    }

    fn forming(&self, symbol: &str) -> Option<stadium::sim::Mark> {
        mark(&self.live(symbol, |live| live.forming)??)
    }

    /// The quote hold's own pick, opening nothing: its refusal.
    fn quote_source(&self, symbol: &str) -> Result<(), String> {
        let probe = Policy {
            dry_run: true,
            ..quote_hold()
        };
        self.hub
            .stream(&quote_ask(InstrumentClass::Equity, symbol), &probe)
            .map(drop)
            .map_err(|e| TradingError::Config(reason(&e).into()).to_string())
    }

    fn live_source(&self, symbol: &str) -> Result<(), String> {
        match untyped_item(symbol) {
            Some(item)
                if matches!(
                    item.class(),
                    Some(
                        InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Crypto
                    )
                ) =>
            {
                self.hub
                    .stream(
                        &minutes(&item, EquitySession::Extended),
                        &Policy {
                            dry_run: true,
                            ..Policy::default()
                        },
                    )
                    .map(drop)
                    .map_err(|e| TradingError::Config(reason(&e).into()).to_string())
            }
            _ => Ok(()),
        }
    }
}

/// `net` and each leg's mid off its row: the row's, else its bid and ask's.
fn spread_mark<'a>(
    net: taji_brokerage::spread::NetQuote,
    rows: impl Iterator<Item = &'a taji_brokerage::chain::ChainRow>,
) -> Option<stadium::sim::SpreadMark> {
    let mids = rows
        .map(|row| row.mid.or(Some((row.bid? + row.ask?) / Decimal::TWO)))
        .collect::<Option<Vec<_>>>()?;
    Some((net, mids))
}

/// A quote's two-sided book at the vendor's quote time, else when Taji took
/// it, to the nanosecond. A delayed book without its own time is none: its
/// arrival is not its age.
fn quote_of(tick: &QuoteTick) -> Option<stadium::sim::Quote> {
    if tick.delayed == Some(true) && tick.ts_event.is_none() {
        return None;
    }
    let ns = tick.ts_event.unwrap_or(tick.ts_init);
    Some(stadium::sim::Quote {
        at: jiff::Timestamp::from_nanosecond(i128::from(ns)).ok()?,
        bid: tick.bid_price?,
        ask: tick.ask_price?,
        source: tick.provider,
        delayed: tick.delayed == Some(true),
    })
}

/// A print at the vendor's time, else when Taji took it; a delayed print
/// without its own time is none, as in [`quote_of`].
pub(crate) fn print_of(tick: &TradeTick) -> Option<stadium::sim::Print> {
    if tick.delayed == Some(true) && tick.ts_event.is_none() {
        return None;
    }
    let ns = tick.ts_event.unwrap_or(tick.ts_init);
    Some(stadium::sim::Print {
        at: jiff::Timestamp::from_nanosecond(i128::from(ns)).ok()?,
        price: tick.price,
        source: tick.provider,
        delayed: tick.delayed == Some(true),
    })
}

/// A `spread:` quotes row as its net, by [`priced`]'s rule.
#[must_use]
pub fn net_quote(tick: &QuoteTick) -> Option<taji_brokerage::spread::NetQuote> {
    priced(tick).map(|(bid, ask, at)| taji_brokerage::spread::NetQuote::new(bid, ask, Some(at)))
}

/// A tick's two-sided quote by [`quote_of`]'s rule on its sides and time: both
/// sides, no delayed tick without its own time, and `None` where it is crossed.
/// A one-sided tick unprices its contract rather than carry the old side forward
/// under a new time (a gateway venue states a zero bid as none).
#[must_use]
pub fn priced(tick: &QuoteTick) -> Option<(Decimal, Decimal, jiff::Timestamp)> {
    if tick.delayed == Some(true) && tick.ts_event.is_none() {
        return None;
    }
    let (bid, ask) = (tick.bid_price?, tick.ask_price?);
    let ns = tick.ts_event.unwrap_or(tick.ts_init);
    let at = jiff::Timestamp::from_nanosecond(i128::from(ns)).ok()?;
    (bid <= ask).then_some((bid, ask, at))
}

/// The policy every quote stream a watch, a spread ticket or a held option
/// opens on: a delayed feed admitted, last.
#[must_use]
pub fn quote_policy() -> Policy {
    Policy {
        lagged: true,
        lane: Lane::Live,
        ..Policy::default()
    }
}

fn mark(bar: &OHLCV) -> Option<stadium::sim::Mark> {
    Some(stadium::sim::Mark {
        open_at: jiff::Timestamp::from_second(bar.time).ok()?,
        open: bar.open,
        high: bar.high,
        low: bar.low,
        close: bar.close,
    })
}

#[async_trait::async_trait]
impl HistoryPlane for Hub {
    fn linked(&self) -> Vec<ProviderId> {
        Hub::linked(self)
    }

    fn search_candidates(&self) -> Duration {
        *lock(&self.search_candidates)
    }

    fn hub(&self) -> Option<Arc<Hub>> {
        self.me.upgrade()
    }

    fn newest_before(&self, g: &Get, item: &Subject, before: i64) -> Option<i64> {
        Hub::newest_before(self, g, item, before)
    }

    fn off(&self) -> Vec<ProviderId> {
        Hub::off(self)
    }

    fn preferred(&self, product: DataProduct, class: InstrumentClass) -> Vec<ProviderId> {
        preferred(&self.state_dir, product, class)
    }

    fn grants(&self) -> grants::Grants {
        Hub::grants(self)
    }

    fn source(
        &self,
        g: &Get,
        span: products::Span,
        class: InstrumentClass,
        policy: &Policy,
    ) -> Result<Vec<ProviderId>, ReadError> {
        Hub::source(self, g, span, class, policy)
    }

    async fn fetch(&self, g: &Get, policy: &Policy, paid: &Paid) -> Result<Answer, ReadError> {
        Hub::fetch(self, g, policy, paid).await
    }

    async fn get(
        &self,
        g: &Get,
        policy: &Policy,
        now: i64,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        Hub::get(self, g, policy, now).await
    }

    fn held_spans(&self, product: Option<DataProduct>, symbols: &[Subject]) -> Vec<HeldSpan> {
        Hub::held_spans(self, product, symbols)
    }

    async fn prefetch_chain(&self, item: &Subject) {
        Hub::prefetch_chain(self, item).await;
    }

    fn behind(&self, joined: DataProduct, ask: &Get, policy: &Policy) -> Behind {
        Hub::behind(self, joined, ask, policy)
    }

    fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
        self.me
            .upgrade()
            .ok_or_else(|| ReadError::BadAsk {
                reason: "the hub is shutting down".into(),
            })?
            .stream(ask, policy)
    }
}

impl Hub {
    /// `provider`'s `quote_legs` onto `rows`: the feed that answered.
    async fn legs_on(
        &self,
        provider: ProviderId,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, TradingError> {
        match provider {
            ProviderId::SYNTHETIC => Err(TradingError::NoSource(format!(
                "{} prices no option legs",
                provider.wire()
            ))),
            _ => Ok((self.plugin(provider)?)
                .quote_legs(&self.cx(provider), rows)
                .await?),
        }
    }

    /// Each leg's own quote at `now` off the first of [`Hub::source`]'s option
    /// quoters that prices them, one `sources/<provider>.rs` `quote_legs` each,
    /// its [`options::counterparts`] asked beside it; no chain is read. `spot`
    /// is the price the legs' figures are at.
    async fn priced_legs(&self, legs: &[Leg], now: jiff::Timestamp) -> Result<Net, ReadError> {
        let listed = options::listings(legs)?;
        let others = options::counterparts(&listed, now);
        let order = legs
            .first()
            .ok_or_else(|| options::no_source("no leg".into()))
            .and_then(|leg| {
                quoters(self, &leg.instrument).map_err(|e| options::no_source(e.to_string()))
            })?;
        let mut passed = None;
        let mut priced = None;
        for provider in order {
            let mut rows = [listed.as_slice(), &others].concat();
            let mut quoted = self.legs_on(provider, &mut rows).await;
            // A vendor may refuse the whole call for a counterpart it does not list.
            if quoted.is_err() && !others.is_empty() {
                rows.clone_from(&listed);
                quoted = self.legs_on(provider, &mut rows).await;
            }
            match quoted {
                Ok(feed) => {
                    priced = Some((provider, rows, feed));
                    break;
                }
                Err(TradingError::NoSource(detail)) => passed = Some(detail),
                Err(TradingError::PlanRefused(detail)) => {
                    if let Some(leg) = legs.first() {
                        self.learn_refusal(
                            provider,
                            leg.instrument.class(),
                            DataProduct::Quotes,
                            products::Span::Now,
                        );
                    }
                    passed = Some(detail);
                }
                Err(TradingError::NoStoredCredentials) => {
                    return Err(options::no_source(format!(
                        "{} is not linked on this device",
                        provider.wire()
                    )));
                }
                Err(e) => {
                    return Err(ReadError::Vendor {
                        tried: Vec::new(),
                        provider,
                        reason: e.to_string(),
                    });
                }
            }
        }
        let Some((provider, rows, feed)) = priced else {
            return Err(options::no_source(
                passed.unwrap_or_else(|| no_quoter(InstrumentClass::Option).to_string()),
            ));
        };
        // A live print, never a close: a stale spot moves every modelled figure.
        let spot = match rows.first() {
            Some(row) => crate::model::quote_now(self, &row.underlying, None)
                .await
                .ok()
                .and_then(|quote| quote.price),
            None => None,
        };
        let mut rows: Vec<_> = (rows.into_iter())
            .map(|row| products::stated_row(row.with_mid()))
            .collect();
        let priced = option_model::complete_all(&mut rows, spot, now);
        rows.truncate(legs.len());
        // Legs all quoted before their index shut are at its own price, whatever their counterparts say.
        let by_parity = rows.iter().any(|row| option_model::by_parity(row, now));
        let spot = if by_parity { priced } else { spot };
        let net = taji_brokerage::spread::net(legs, &rows)
            .ok_or_else(|| options::unpriced(legs, &rows))?;
        Ok(Net {
            net,
            legs: legs
                .iter()
                .zip(rows)
                .map(|(leg, row)| NetLeg {
                    instrument: leg.instrument.clone(),
                    side: leg.side,
                    ratio: leg.ratio,
                    row,
                })
                .collect(),
            provider,
            spot,
            feed: feed.map(String::from),
        })
    }

    /// `provider`'s snapshot of `item` (`sources/<provider>.rs`) as its pair;
    /// An OAuth source alone reads the ask's `fields` and `indicative` words.
    async fn quote_on(
        &self,
        provider: ProviderId,
        item: &Subject,
        words: &BTreeMap<String, String>,
    ) -> Result<read::Pair, TradingError> {
        let now = now_ns();
        match provider {
            ProviderId::SYNTHETIC => Err(TradingError::NoSource(format!(
                "{} has no hub quote",
                provider.wire()
            ))),
            _ => Ok((self.plugin(provider)?)
                .quote(&self.cx(provider), item, words, now)
                .await?),
        }
    }

    /// `trading/<acct>/<read>`: the account read off `row`'s own venue, an
    /// `provider`'s REST client, built from the vault on its first ask and kept
    /// for the process. One per provider: a keyed source's limiter then meters every
    /// caller's reads against its one budget, which a client built per
    /// request never could.
    fn bars_client(&self, provider: ProviderId) -> Result<Arc<dyn HistoricalData>, TradingError> {
        let rest = self
            .rest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(client) = rest.get(&provider) {
            return Ok(client.clone());
        }
        if let Ok(source) = self.plugin(provider) {
            // Built without the lock held: a source's first build may dial,
            // and every provider's first ask takes the lock.
            drop(rest);
            let built = {
                let _inside = self.runtime.enter();
                source.history(&self.cx(provider))?
            };
            return Ok(lock(&self.rest).entry(provider).or_insert(built).clone());
        }
        Err(match provider {
            ProviderId::SYNTHETIC => TradingError::NoSource("synthetic serves no bars".into()),
            _ => TradingError::NoStoredCredentials,
        })
    }

    /// The population path behind [`Hub::fetch`]'s bars, on one provider: each
    /// ask's gaps ([`asked_pieces`]) bought in the vendor's own batches, one
    /// group per (timeframe, adjustment, piece), then each ask through
    /// [`serve`] with a closure that answers a piece from that prefetch, each
    /// series merged under its own lock. A covered name has no piece, so a
    /// warm seat makes no vendor call at all; `refresh` asks every window
    /// whatever is held.
    async fn many_on(
        &self,
        asks: &[HistoryAsk],
        provider: ProviderId,
        client: &Arc<dyn HistoricalData>,
        paid: &Paid,
        refresh: bool,
    ) -> Vec<Result<History, TradingError>> {
        // Each ask on its tape: whatever view reached here, a future's
        // intraday series is fetched, stored and ledgered whole.
        let asks: Vec<HistoryAsk> = (asks.iter())
            .map(|ask| HistoryAsk {
                session: ask
                    .class()
                    .map_or(ask.session, |class| ask.session.tape(class, ask.timeframe)),
                ..ask.clone()
            })
            .collect();
        let asks = asks.as_slice();
        let store = &self.store.landing_of(paid);
        let now = self.wall();
        let grants = &self.grants();
        let batch = client.batch();
        // A refusal keeps its words and, for a rate limit, its wait.
        type Bought = Result<Vec<OHLCV>, (String, Option<u64>)>;
        let mut bought: HashMap<Prefetch, Bought> = HashMap::new();
        let pulls: Vec<Option<SeriesPulls>> = asks
            .iter()
            .map(|ask| {
                let words = ask.class().map_or((None, None), |class| {
                    let interval = Interval::of_item(ask.timeframe, &ask.item);
                    self.vendor_words(provider, class, ask.session, interval)
                });
                SeriesPulls::new(ask, provider, store, paid, now, words).ok()
            })
            .collect();
        if batch > 1 {
            // In the asks' own order, so a batch is reproducible.
            // One vendor window: the timeframe, adjustment and piece the names share.
            type Window = (Timeframe, Adjustment, i64, i64);
            let mut groups: Vec<(Window, Vec<usize>)> = Vec::new();
            for (at, ask) in asks.iter().enumerate() {
                // A vendor batch is one tape, the regular one, of instruments.
                let Ok(class) = ask.class() else { continue };
                if ask.session.vendor(class) != EquitySession::Regular
                    || !matches!(ask.item, Subject::Instrument(_))
                {
                    continue;
                }
                let interval = Interval::of_item(ask.timeframe, &ask.item);
                let symbol = ask.item.key().to_uppercase();
                let on = (symbol.as_str(), class, ask.session);
                let ceiling = reach(on, interval, ceiling(provider, class, grants, now));
                let timeframe = fetched(provider, class, ask.session, interval);
                // A series that does not read stays out; its own `serve` errs.
                let series = found(ask, Some(provider), store);
                for (from, to) in
                    asked_pieces(ask, provider, grants, series.as_ref(), store, now, refresh)
                        .unwrap_or_default()
                {
                    let to = vendor_end(on, interval, timeframe, to, ceiling);
                    let key = (timeframe, ask.adjustment, from, to);
                    match groups.iter_mut().find(|(held, _)| *held == key) {
                        Some((_, ats)) => ats.push(at),
                        None => groups.push((key, vec![at])),
                    }
                }
            }
            for ((timeframe, adjustment, from, to), ats) in groups {
                for ats in ats.chunks(batch) {
                    let items: Vec<Subject> = ats.iter().map(|&at| asks[at].item.clone()).collect();
                    let key = |ask: usize| Prefetch {
                        ask,
                        timeframe,
                        adjustment,
                        from,
                        to,
                    };
                    // One pull per name: each is its own series' fetch, at its own price.
                    let began: Result<Vec<store::Pull>, TradingError> = ats
                        .iter()
                        .filter_map(|&at| pulls[at].as_ref())
                        .map(|pulls| pulls.begin("get_bars_many", timeframe, from, to))
                        .collect();
                    let began = match began {
                        Ok(began) => began,
                        Err(e) => {
                            for &at in ats {
                                bought.insert(key(at), Err((e.to_string(), None)));
                            }
                            continue;
                        }
                    };
                    let raw = client.get_bars_many_raw(&items, timeframe, from, to, adjustment);
                    let offered = raw.is_some();
                    let answer = match self.gate(provider) {
                        Err(e) => Err(e),
                        Ok(gate) => gate
                            .call(async {
                                let Some(raw) = raw else {
                                    let series = client
                                        .get_bars_many(&items, timeframe, from, to, adjustment)
                                        .await
                                        .map_err(vendor_error)?;
                                    return Ok(series
                                        .into_iter()
                                        .map(|(i, bars)| (i, Ok(bars), None))
                                        .collect::<Vec<_>>());
                                };
                                Ok(raw
                                    .await
                                    .map_err(vendor_error)?
                                    .into_iter()
                                    .map(|(i, raw)| {
                                        let pulled = store::bars::Pulled {
                                            timeframe,
                                            session: EquitySession::Regular,
                                            span: (from, to),
                                            now,
                                        };
                                        let bars = store::bars::parse_raw(&raw, &items[i], pulled);
                                        (i, bars, Some(raw))
                                    })
                                    .collect())
                            })
                            .await
                            .map_err(TradingError::from),
                    };
                    match answer {
                        Ok(mut series) => {
                            for (i, mut pull) in began.into_iter().enumerate() {
                                let name = series.iter().position(|(at, ..)| *at == i);
                                match name.map(|name| series.swap_remove(name)) {
                                    Some((_, Ok(bars), raw)) => {
                                        match raw {
                                            Some(raw) => drop(pull.stored(bars.len(), &raw)),
                                            None => pull.answered(bars.len()),
                                        }
                                        if let Some(&at) = ats.get(i) {
                                            bought.insert(key(at), Ok(bars));
                                        }
                                    }
                                    // Its own bytes kept; the batch's other names stand.
                                    Some((_, Err(why), raw)) => {
                                        let e = TradingError::Vendor(why);
                                        match raw {
                                            Some(raw) => pull.unparsed(&raw, &e),
                                            None => pull.refused(&e),
                                        }
                                        if let Some(&at) = ats.get(i) {
                                            bought.insert(key(at), Err((e.to_string(), None)));
                                        }
                                    }
                                    // Read alone next: this call answered nothing of it,
                                    // and an `empty` pull would hold its span.
                                    None if offered => {
                                        pull.failed("refused", 0, "not on the vendor's batch wire");
                                    }
                                    None => pull.answered(0),
                                }
                            }
                        }
                        // The batch is the unit the vendor refused, so each of
                        // its names carries that refusal.
                        Err(e) => {
                            log::warn!("hub: {} refused {items:?}: {e}", provider.wire());
                            for pull in began {
                                pull.refused(&e);
                            }
                            for &at in ats {
                                bought.insert(key(at), Err((e.to_string(), retry_after_ms(&e))));
                            }
                        }
                    }
                }
            }
        }
        let mut served = Vec::new();
        for (at, ask) in asks.iter().enumerate() {
            let class = match ask.class() {
                Ok(class) => class,
                Err(e) => {
                    served.push(Err(e));
                    continue;
                }
            };
            let client = client.clone();
            let bought = &bought;
            let (item, symbol, adjustment, session) =
                (&ask.item, ask.item.key(), ask.adjustment, ask.session);
            let unheld = store
                .find_id(&store::series_id(&Series {
                    symbol: symbol.to_uppercase(),
                    class,
                    interval: Interval::of_item(ask.timeframe, item),
                    adjustment,
                    provider,
                    session,
                }))
                .is_none();
            let (client, symbol) = (&client, &symbol);
            let Some(pulls) = pulls[at].as_ref() else {
                served.push(Err(TradingError::Config("no series".into())));
                continue;
            };
            let history = serve(
                ask,
                provider,
                grants,
                store,
                paid,
                now,
                self.vendor_words(
                    provider,
                    class,
                    ask.session,
                    Interval::of_item(ask.timeframe, item),
                ),
                refresh,
                move |timeframe, from, to| async move {
                    // A piece the prefetch bought is answered from it;
                    // any other window (a restatement's) is the vendor's.
                    let pre = bought.get(&Prefetch {
                        ask: at,
                        timeframe,
                        adjustment,
                        from,
                        to,
                    });
                    let bars = match pre {
                        Some(Err((_, Some(retry_after_ms)))) => {
                            return Err(TradingError::RateLimited {
                                retry_after_ms: *retry_after_ms,
                            });
                        }
                        Some(Err((e, None))) => return Err(TradingError::Vendor(e.clone())),
                        Some(Ok(bars)) => bars.clone(),
                        None => {
                            let refused = |e| match self.plugin(provider) {
                                Ok(source) => source.error(item, e),
                                Err(_) => vendor_error(e),
                            };
                            let gate = self.gate(provider)?;
                            let raw = client.get_bars_session_raw(
                                item,
                                timeframe,
                                from,
                                to,
                                adjustment,
                                session.vendor(class),
                            );
                            match raw {
                                Some(raw) => {
                                    pulls
                                        .called_raw(
                                            (timeframe, from, to),
                                            refresh,
                                            gate.call(async { raw.await.map_err(refused) }),
                                        )
                                        .await?
                                }
                                None => {
                                    let bars = client.get_bars_session(
                                        item,
                                        timeframe,
                                        from,
                                        to,
                                        adjustment,
                                        session.vendor(class),
                                    );
                                    pulls
                                        .called(
                                            timeframe,
                                            from,
                                            to,
                                            gate.call(async { bars.await.map_err(refused) }),
                                        )
                                        .await?
                                }
                            }
                        }
                    };
                    // A first answer that is empty may be no such symbol,
                    // a refusal that stores nothing; a gate's refusal is
                    // no answer either way.
                    if bars.is_empty()
                        && unheld
                        && pulls
                            .listed(
                                self.gate(provider)?
                                    .call(async { Ok(client.listed(item).await) }),
                            )
                            .await
                            .ok()
                            .flatten()
                            == Some(false)
                    {
                        store.taken_in(&pulls.dataset, Some("not listed"));
                        return Err(TradingError::NotListed {
                            provider,
                            symbol: symbol.clone(),
                        });
                    }
                    Ok(bars)
                },
            )
            .await
            .map(|mut history| {
                // Only kept bytes answered: nothing was bought.
                if !pulls.priced.load(std::sync::atomic::Ordering::Relaxed) {
                    history.spent = None;
                }
                history
            });
            served.push(history);
        }
        served
    }
}

impl Hub {
    /// What the catalog records about the vendor behind `provider`
    /// ([`plugin::Source::catalogued`]), nothing for an unregistered one.
    fn vendor_words(
        &self,
        provider: ProviderId,
        class: InstrumentClass,
        session: EquitySession,
        interval: Interval,
    ) -> (Option<String>, Option<String>) {
        let timeframe = fetched(provider, class, session, interval);
        match self.plugin(provider) {
            Ok(source) => {
                let catalogued = source.catalogued(&self.cx(provider), class, timeframe);
                (catalogued.dataset, catalogued.tier)
            }
            Err(_) => (None, None),
        }
    }
}

/// `p`'s check of an unsealed `key` ([`plugin::Source::check`]), blocking on
/// `runtime`, through `hub`'s own source and table where one runs (its stream
/// may hold the cluster), else a fresh source over a table of its own; `None`
/// where `p` checks no key so, and no plan where the probe after the seat
/// learns it. The key is admitted under
/// [`creds::CHECKING`](crate::creds::CHECKING) for as long as the [`Checked`]
/// returned lives.
#[must_use]
pub fn check(
    runtime: &tokio::runtime::Handle,
    vendors: &Vendors,
    p: ProviderId,
    key: &str,
    hub: Option<&Hub>,
) -> Option<(KeyVerdict, Option<plugin::Plan>, Checked)> {
    let source = hub
        .and_then(|hub| hub.plugin(p).ok())
        .or_else(|| vendors.make(p))?;
    let hosts = source.hosts();
    if hosts.is_empty() {
        return None;
    }
    let egress = hub.map_or_else(Egress::new, |hub| hub.egress().clone());
    let login = crate::creds::admit_key(
        &egress,
        p.wire(),
        crate::creds::CHECKING,
        Zeroizing::new(key.to_owned()),
        &hosts,
        source.reveals(),
    );
    let checked = Checked {
        egress,
        plugin: p.wire(),
    };
    let (verdict, plan) = runtime.block_on(source.check(&login))?;
    Some((verdict, plan, checked))
}

/// `p`'s `link.data` tier word ([`plugin::Source::link_tier`]) off `grants`,
/// through `hub`'s own source where one runs, else a fresh one.
#[must_use]
pub fn link_tier(
    vendors: &Vendors,
    hub: Option<&Hub>,
    p: ProviderId,
    grants: &grants::Grants,
) -> Option<&'static str> {
    let source = hub
        .and_then(|hub| hub.plugin(p).ok())
        .or_else(|| vendors.make(p))?;
    source.link_tier(&|class| grants.access(p, class, None))
}

/// A checked key's [`creds::CHECKING`](crate::creds::CHECKING) record, held
/// until this drops: the link that seals the key reseats on it first, so the
/// check and the seat are one login, and every other path, a refusal or a
/// failed seal, lets it go.
#[must_use]
#[derive(Debug)]
pub struct Checked {
    egress: Egress,
    plugin: &'static str,
}

impl Checked {
    /// `plugin`'s check record in `egress`, forgotten when this drops.
    pub(crate) fn new(egress: Egress, plugin: &'static str) -> Self {
        Self { egress, plugin }
    }
}

impl Drop for Checked {
    fn drop(&mut self) {
        self.egress.forget(self.plugin, crate::creds::CHECKING);
    }
}

pub use taji_plugin::vendor::KeyVerdict;

/// The providers a hub over these arms would open: the venues'. Pure: no
/// client built, no probe spawned, so a re-seat can ask it of a row set it has
/// not booted.
fn wanted(arms: impl Iterator<Item = Arm>) -> Vec<ProviderId> {
    let mut venues: Vec<Venue> = arms
        .filter_map(|arm| match arm {
            Arm::Venue { venue, .. } => Some(venue),
            Arm::Sim => None,
        })
        .collect();
    let ties = ties::build();
    venues.sort_unstable_by_key(|v| (ties.listed(v.wire()), v.wire()));
    venues.dedup();
    venues
        .into_iter()
        .filter_map(crate::venues::provider)
        .collect()
}

/// Whether `p` is a venue's provider, its source seated only while a row
/// links the venue.
fn venue_provider(p: ProviderId) -> bool {
    Venue::from_wire(p.wire()).and_then(crate::venues::provider) == Some(p)
}

impl Hub {
    /// `provider`'s data key, sealed under its own record in `records`: none
    /// where no seated source declares hosts and its seat (the seated
    /// source's, else its declared facts') is keyless or absent, since a
    /// keyless id may spell another's record name, which discovery refuses a
    /// keyed one.
    fn data_key(&self, provider: ProviderId, records: &Records) -> Result<String, TradingError> {
        let seated = self.plugin(provider).ok();
        let hosts = seated.as_ref().is_some_and(|s| !s.hosts().is_empty());
        let seat = seated.map_or_else(|| plugin::seat(provider), |s| Some(s.facts().seat));
        if !hosts && seat.is_none_or(plugin::Seat::keyless) {
            return Err(TradingError::NoStoredCredentials);
        }
        let Some(vault) = records.vault.as_ref() else {
            return Err(TradingError::NoStoredCredentials);
        };
        let read = taji_secrets::ProviderId::new(provider.wire())
            .ok()
            .and_then(|id| {
                let handle = taji_secrets::VaultHandle::open(&records.state_dir).ok()?;
                if !handle.present(&id) {
                    return None;
                }
                let secret = vault.read(&id).ok()??;
                std::str::from_utf8(secret.expose())
                    .ok()
                    .map(str::to_string)
            });
        read.ok_or(TradingError::NoStoredCredentials)
    }
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The relay, a vendor's ([`feed::bar_relay`]) or a fold of its base wire
/// ([`feed::fold_relay`]), plus the one thing it cannot do for itself: tell
/// every consumer the upstream is gone. An `Err` return is terminal by that
/// function's contract, so this is the affirmative announcement — never a
/// timeout, never an inference from silence.
#[allow(clippy::too_many_arguments)]
fn spawn_relay(
    runtime: &tokio::runtime::Handle,
    hub: std::sync::Weak<Hub>,
    client: Arc<dyn LiveStream>,
    wire: &Wire,
    tx: broadcast::Sender<FeedEvent>,
    lapsed: Arc<AtomicBool>,
    delivered: Arc<feed::Delivered>,
    left: Option<Leaving>,
) -> tokio::task::AbortHandle {
    let wire = wire.clone();
    let (item, timeframe) = (wire.item.clone(), wire.timeframe);
    runtime
        .spawn(async move {
            if let Some(left) = left {
                left.await;
            }
            let now = || {
                hub.upgrade()
                    .map_or_else(|| taji_types::clock::now().as_second(), |hub| hub.wall())
            };
            let relay = async {
                let delay = (hub.upgrade().zip(item.class()))
                    .and_then(|(held, class)| {
                        delay_s(
                            wire.provider,
                            class,
                            Some(DataProduct::Bars),
                            &held.grants(),
                        )
                    })
                    .unwrap_or(0);
                let base = feed::base(timeframe);
                let fold = wire.session.filter(|_| timeframe != base);
                let Some(session) = fold else {
                    let dial = |dialing| match hub.upgrade() {
                        Some(held) => held.dial(&delivered, dialing),
                        None => delivered.dial(dialing),
                    };
                    let relay = |item: Subject| {
                        // Read as the source reads its history's refusals: its plan's is
                        // learned and passed over; any other lapses, a source not ready
                        // (`NoSource`) included.
                        let refused = {
                            let (hub, item) = (hub.clone(), item.clone());
                            move |e: taji_brokerage::BrokerageError| {
                                let words = format!("subscribe_bars({timeframe}) for {item}: {e}");
                                let said = match hub.upgrade().map(|h| h.plugin(wire.provider)) {
                                    Some(Ok(source)) => source.error(&item, e),
                                    _ => vendor_error(e),
                                };
                                match TradingError::from(said) {
                                    e @ (TradingError::PlanRefused(_)
                                    | TradingError::NoContinuous(_)) => e,
                                    _ => TradingError::Vendor(words),
                                }
                            }
                        };
                        feed::bar_relay(
                            client.clone(),
                            item,
                            timeframe,
                            delay,
                            tx.clone(),
                            &delivered,
                            now,
                            dial,
                            refused,
                        )
                    };
                    // A continuous the provider streams none of streams the
                    // contract it says the continuous trades as, on this wire.
                    return match relay(item.clone()).await {
                        Err(TradingError::NoContinuous(why)) => {
                            contracts::traded(&hub, &item, wire.provider, &why, relay)
                                .await
                                .map_err(|e| match e {
                                    contracts::Untraded::Unstated(why) => {
                                        TradingError::NoContinuous(why)
                                    }
                                    contracts::Untraded::Unread(why) => TradingError::Vendor(why),
                                })?
                        }
                        relayed => relayed,
                    };
                };
                let (Some(held), Some(class)) = (hub.upgrade(), item.class()) else {
                    return Err(TradingError::Vendor(format!("{item}: nothing to fold")));
                };
                // Held while the fold runs: dropped, it detaches from the base wire.
                let mut minutes = held
                    .open(wire.provider, client, &item, base, session)
                    .map_err(|e| TradingError::Vendor(format!("{item} {base}: {e:?}")))?;
                let fold =
                    feed::Fold::new(item.key(), class, session, timeframe, delay, held.wall());
                drop(held);
                feed::fold_relay(minutes.events(), fold, tx.clone(), &delivered, now).await
            };
            let Err(e) = relay.await else {
                return; // every consumer detached: the ordered stop
            };
            let why = e.to_string();
            let refused = matches!(e, TradingError::PlanRefused(_));
            match refused {
                true => log::warn!("hub: {item} {timeframe} REFUSED; each consumer moves to the next provider: {why}"),
                false => log::warn!("hub: {item} {timeframe} LAPSED; its series re-opens through routing unless refused: {why}"),
            }
            // Under the lock `Hub::open` subscribes under: a consumer it is
            // attaching hears the lapse, or finds the wire lapsed and opens anew.
            let held = hub.upgrade();
            let _open = held.as_ref().map(|hub| lock(&hub.open));
            lapsed.store(true, Ordering::Relaxed);
            if let Some(held) = &held {
                held.moved();
            }
            // Refused for good: a series stops at it rather than re-opening.
            if let TradingError::NoContinuous(_) = e {
                let class = item.class();
                let refused = read::refusal(DataProduct::Bars, wire.provider, class, e, &[], &[], now());
                let _ = tx.send(FeedEvent::Refused(refused));
            }
            let _ = tx.send(match refused {
                true => FeedEvent::PlanRefused(why),
                false => FeedEvent::Lapsed(why),
            });
        })
        .abort_handle()
}

const DAY: i64 = 86_400;

/// `provider`'s daily closer. No vendor streams daily bars, so 60 s after the
/// earliest instant one of its `D` wires' next bars is knowable
/// ([`products::known_at`]: an equity's session close), and later by as much
/// as `provider`'s [`ceiling`] lags now, every wire sharing that wake is read
/// in one [`Hub::fetch`], which the batched gap path
/// ([`Hub::many_on`]) cuts to the vendor's batch ([`close_day`]). A wire
/// attached mid-sleep wakes it (`woken`), owed the bars knowable from a day
/// before it attached, as a closer of its own would be.
fn spawn_closer(
    runtime: &tokio::runtime::Handle,
    hub: std::sync::Weak<Hub>,
    provider: ProviderId,
    woken: Arc<tokio::sync::Notify>,
) -> tokio::task::AbortHandle {
    runtime
        .spawn(async move {
            // Each wire's last closed instant.
            let mut after: HashMap<Subject, i64> = HashMap::new();
            loop {
                let Some(held) = hub.upgrade() else { return };
                let (now, symbols, grants) =
                    (held.wall(), held.daily_wires(provider), held.grants());
                drop(held);
                after = symbols
                    .iter()
                    .map(|s| (s.clone(), after.get(s).copied().unwrap_or(now - DAY)))
                    .collect();
                let due: Vec<(i64, i64, i64, Subject)> = symbols
                    .into_iter()
                    .filter_map(|item| {
                        let class = item.class()?;
                        let (bar, at) = next_close(&item.key(), class, after[&item])?;
                        // A read before the vendor answers through `at` stores
                        // a bar cut short of its close.
                        let lag = at - ceiling(provider, class, &grants, at);
                        Some((at + 60 + lag, at, bar, item))
                    })
                    .collect();
                // Empty only once the last wire detached, which aborts this.
                let Some((wake, at, bar)) = due
                    .iter()
                    .map(|(wake, at, bar, _)| (*wake, *at, *bar))
                    .min()
                else {
                    return;
                };
                let wait = wake - now;
                if wait > 0 {
                    tokio::select! {
                        () = tokio::time::sleep(Duration::from_secs(wait.unsigned_abs())) => {}
                        () = woken.notified() => {}
                    }
                    continue;
                }
                let group: Vec<Subject> = due
                    .into_iter()
                    .filter(|due| (due.0, due.1, due.2) == (wake, at, bar))
                    .map(|(_, _, _, symbol)| symbol)
                    .collect();
                for symbol in &group {
                    after.insert(symbol.clone(), at);
                }
                close_day(&hub, provider, bar, group).await;
            }
        })
        .abort_handle()
}

/// The `class` item `symbol`'s first daily bar on a session day knowable
/// after `after`: its stamp, and that instant.
fn next_close(symbol: &str, class: InstrumentClass, after: i64) -> Option<(i64, i64)> {
    let midnight = after - after.rem_euclid(DAY);
    (0..10).map(|d| midnight + d * DAY).find_map(|ts| {
        let session = SessionCalendar::of_class(class, symbol).is_none_or(|cal| {
            jiff::Timestamp::from_second(ts).is_ok_and(|t| {
                cal.is_session_day(t.to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
            })
        });
        let at = products::known_at(
            Some((Timeframe::Daily, symbol, class, EquitySession::Regular)),
            None,
            &[],
            &(ts, Vec::new()),
        )?;
        (session && at > after).then_some((ts, at))
    })
}

/// The `D` bar at `bar` of `symbols` off `provider` in one read, each row found
/// relayed `Closed`; the still-missing re-asked alone, after the answer's
/// `rest_after` (else 60 s), for up to an hour. Off a metered provider each
/// pass is priced and held to the device ceiling ([`metered_close`]).
async fn close_day(
    hub: &std::sync::Weak<Hub>,
    provider: ProviderId,
    bar: i64,
    mut symbols: Vec<Subject>,
) {
    let until = tokio::time::Instant::now() + Duration::from_secs(3_600);
    let retry = |e: &ReadError| match e {
        ReadError::RateLimited { rest_after, .. } => *rest_after,
        _ => None,
    };
    let (mut again, mut told) = (false, false);
    loop {
        let Some(reader) = hub.upgrade() else { return };
        let now = taji_types::clock::now().as_second();
        let ask = Get {
            timeframe: Some(Timeframe::Daily),
            from: Some(bar),
            at: Some(now),
            ..Get::new(DataProduct::Bars, symbols.clone(), bar + DAY - 1)
        };
        // A re-ask passes the store, which holds the day the vendor answered empty.
        let policy = Policy {
            provider: Some(provider),
            buy: true,
            refresh: again,
            ..Policy::default()
        };
        let answer = if products::metered(provider) {
            metered_close(&reader, provider, &ask, &policy, &mut told).await
        } else {
            reader.fetch(&ask, &policy, &Paid::default()).await
        };
        drop(reader);
        let Some(hub) = hub.upgrade() else { return };
        let rest = match answer {
            Ok(answer) => {
                symbols.retain(|item| {
                    let row = answer
                        .parts
                        .iter()
                        .filter(|part| part.symbol.as_ref() == Some(item))
                        .find_map(|part| {
                            let bars = taji_brokerage::read::ohlcv(part.rows.batch()?);
                            bars.into_iter().find(|row| row.time == bar)
                        });
                    if let Some(row) = row {
                        hub.close_wire(provider, item, row);
                    }
                    row.is_none()
                });
                answer.missing.iter().filter_map(|m| retry(&m.error)).max()
            }
            Err(e) => {
                log::warn!("hub: {} D {bar}: {e:?}", provider.wire());
                retry(&e)
            }
        };
        drop(hub);
        if symbols.is_empty() {
            return;
        }
        let wait = Duration::from_secs(rest.map_or(60, |at| {
            u64::try_from(at - taji_types::clock::now().as_second()).unwrap_or(0)
        }));
        if tokio::time::Instant::now() + wait > until {
            return log::warn!(
                "hub: {} D {bar}: {} symbols still missing after an hour",
                provider.wire(),
                symbols.len()
            );
        }
        tokio::time::sleep(wait).await;
        again = true;
    }
}

/// [`close_day`]'s pass off metered `provider`: each name priced, a failed quote
/// refusing it, and the whole held to the device ceiling ([`Hub::hold_buy`]);
/// the names priced alike bought in one read at that price each, as the pull
/// log records it. A refused name stays missing for the next pass, and its
/// wire is told why on the close's first refusal (`told`).
async fn metered_close(
    hub: &Hub,
    provider: ProviderId,
    ask: &Get,
    policy: &Policy,
    told: &mut bool,
) -> Result<Answer, ReadError> {
    let quote = Policy {
        dry_run: true,
        ..*policy
    };
    let priced = hub.fetch(ask, &quote, &Paid::default()).await?;
    let mut groups: Vec<(Decimal, Vec<Subject>)> = Vec::new();
    for part in priced.parts {
        let (Some(symbol), cost) = (part.symbol, part.cost_usd.unwrap_or_default()) else {
            continue;
        };
        match groups.iter_mut().find(|(held, _)| *held == cost) {
            Some((_, symbols)) => symbols.push(symbol),
            None => groups.push((cost, vec![symbol])),
        }
    }
    let total: Decimal = groups
        .iter()
        .map(|(cost, symbols)| *cost * Decimal::from(symbols.len()))
        .sum();
    let mut refused = priced.missing;
    let held = hub.hold_buy(total, provider);
    if let Err(error) = &held {
        refused.extend(
            groups
                .drain(..)
                .flat_map(|(_, symbols)| symbols)
                .map(|symbol| taji_brokerage::Missing {
                    product: DataProduct::Bars,
                    symbol,
                    timeframe: Some(Timeframe::Daily),
                    error: error.clone(),
                }),
        );
    }
    if !*told && !refused.is_empty() {
        *told = true;
        for missing in &refused {
            hub.refuse_wire(provider, &missing.symbol, missing.error.clone());
        }
    }
    let mut answer = Answer {
        product: DataProduct::Bars,
        parts: Vec::new(),
        missing: refused,
    };
    for (cost_usd, symbols) in groups {
        let one = Get {
            symbols,
            ..ask.clone()
        };
        let paid = Paid {
            cost_usd,
            reserved: held.as_ref().ok().cloned().flatten(),
            ..Paid::default()
        };
        let bought = hub.fetch(&one, policy, &paid).await?;
        answer.parts.extend(bought.parts);
        answer.missing.extend(bought.missing);
    }
    Ok(answer)
}

/// One consumer's hold on a bar upstream, one part of a [`Feed`]. Dropping it
/// detaches.
struct Bars {
    rx: broadcast::Receiver<FeedEvent>,
    hub: Arc<Hub>,
    wire: Wire,
    /// Which upstream this is on: a lapsed one's successor has its own.
    upstream: Arc<AtomicBool>,
    delivered: Arc<feed::Delivered>,
    /// The class and session this hold keeps ([`store::cuts`]); `None` every
    /// bar sent.
    cut: Option<(InstrumentClass, EquitySession)>,
    /// How [`Hub::stream`] opened it; `None` on a fold's base hold, read raw.
    routed: Option<stream::Routed>,
}

impl Bars {
    /// Whether the upstream is re-dialing ([`feed::Delivered::dialing`]).
    fn dialing(&self) -> bool {
        self.delivered.dialing()
    }

    /// [`feed::Delivered::landed`].
    fn landed(&self) -> Option<i64> {
        self.delivered.landed()
    }

    /// This hold's events from the instant it opened. Call once: a second call
    /// sees only what arrives after it.
    fn events(&mut self) -> broadcast::Receiver<FeedEvent> {
        let fresh = self.rx.resubscribe();
        std::mem::replace(&mut self.rx, fresh)
    }

    /// The next update; `None` once the upstream closed.
    async fn recv(&mut self) -> Option<Update> {
        loop {
            match self.rx.recv().await {
                Ok(event) if !self.kept(&event) => {}
                Ok(event) => {
                    if let Some(update) = self.update(event) {
                        return Some(update);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(lost)) => self.lagged(lost),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// Everything that arrived since the last call onto `out`, in wire order.
    fn drain(&mut self, out: &mut Vec<Update>) {
        loop {
            match self.rx.try_recv() {
                Ok(event) if !self.kept(&event) => {}
                Ok(event) => out.extend(self.update(event)),
                Err(broadcast::error::TryRecvError::Lagged(lost)) => self.lagged(lost),
                Err(broadcast::error::TryRecvError::Empty)
                | Err(broadcast::error::TryRecvError::Closed) => return,
            }
        }
    }

    /// Whether `event` is in this hold's session, a bar by its open time, and
    /// no unconfirmed close.
    fn kept(&self, event: &FeedEvent) -> bool {
        // Seats, `Exits` and `Marks` act on vendor-final bars; its own may follow.
        if matches!(
            event,
            FeedEvent::Closed {
                confirmed: false,
                ..
            }
        ) {
            return false;
        }
        match (self.cut, event) {
            (Some((class, session)), FeedEvent::Closed { bar, .. } | FeedEvent::Forming(bar)) => {
                chart_session(&self.wire.item.key(), class, session, bar.time).is_some()
            }
            _ => true,
        }
    }

    fn lagged(&self, lost: u64) {
        log::warn!("hub: {} lagged by {lost} events", self.wire.item);
    }

    /// `event` as its update; `None` where a refusal moved this hold.
    fn update(&mut self, event: FeedEvent) -> Option<Update> {
        let (symbol, provider, timeframe) = (
            self.wire.item.clone(),
            self.wire.provider,
            self.wire.timeframe,
        );
        Some(match event {
            FeedEvent::Closed { bar, .. } => Update::Closed {
                symbol,
                provider,
                timeframe,
                bar: bar.into(),
            },
            FeedEvent::Forming(bar) => Update::Forming {
                symbol,
                provider,
                timeframe,
                bar: bar.into(),
            },
            FeedEvent::Lapsed(reason) => Update::Lapsed {
                product: DataProduct::Bars,
                symbol,
                timeframe: Some(timeframe),
                reason,
            },
            FeedEvent::Refused(error) => Update::Refused(taji_brokerage::Missing {
                product: DataProduct::Bars,
                symbol,
                timeframe: Some(timeframe),
                error,
            }),
            FeedEvent::PlanRefused(why) => return self.reroute(why),
        })
    }
}

impl Drop for Bars {
    fn drop(&mut self) {
        self.hub.detach(&self.wire, &self.upstream);
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod agentic_tests;
