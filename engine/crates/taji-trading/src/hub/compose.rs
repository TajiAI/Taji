//! A bars read's plan ([`plan`]): which held series answers each instant. An
//! unpinned read of one instrument with two or more members (every provider
//! whose bars row's `classes` hold its class and that serves its interval
//! and basis, an equity's by [`source::equity_basis`], each member's series
//! found, fetched and stored at the basis it serves) is composed:
//! each instant of the members' whole held spans goes to the best-ranked
//! member holding it, a join never splitting a bar of the read's timeframe,
//! so a join is where it is for every read. The gaps are fetched at once, each
//! off its best member, the next one starting at [`gate::first_page`]
//! ([`fill`]), and each join in the span of instants
//! the read checks is judged off the store before it answers ([`check`],
//! [`answer`]). A member's fetch holds what it added no row to for itself alone
//! ([`rowless`]): the span passes down the members. Every other read is one
//! series': the pin's, else the one lacking least.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use futures_util::future::Either;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Interval, Part, Policy, ProviderId,
    ReadError, Rows, Segment, Source, Subject,
};
use taji_types::{Adjustment, OHLCV, Timeframe};

use super::get::from;
use super::store::ledger::covers;
use super::store::{Provenance, Series, Store, series_id, union};
use super::{HistoryPlane, bars_cap, capped, gate, lock, pieces, products, reference, source};

/// The most a seam's median bar may differ in price, relative.
const SEAM_PRICE: f64 = 0.002;

const DAY: i64 = 86_400;
/// How far past a join its window's bars are looked for: a holiday week.
const WINDOW_REACH: i64 = 14 * DAY;
/// A daily seam's window, in bars.
const DAILY_WINDOW: usize = 5;

/// One provider a composed read answers from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Member {
    pub provider: ProviderId,
    /// Linked and served: a gap is fetched off it. Else only its stored
    /// rows answer.
    pub fetches: bool,
    /// Its depth's first instant; it is asked nothing before.
    pub floor: i64,
    /// The basis its series is on: an equity's [`Bases::of`], any other
    /// class's [`series_basis`].
    pub basis: Adjustment,
    /// The session it is asked in: the read's, else the widest nested in it
    /// that it serves.
    pub session: EquitySession,
}

/// Which series answers each instant of a bars read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// Each run of instants one series answers, in time order; a spread's
    /// one run of no provider, read as asked.
    pub runs: Vec<(Option<ProviderId>, i64, i64)>,
    /// What no series holds.
    pub lacking: Vec<(i64, i64)>,
    /// Every join of the members' whole held spans, in time order.
    pub joins: Vec<Join>,
    /// Who a lacking span is bought from: a composed read's first member that
    /// fetches, else the series lacking least, else the pin.
    pub provider: Option<ProviderId>,
}

/// Two runs of different providers one after the other, any lacking span
/// between them aside: `at` the later's start, each side its whole run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Join {
    pub at: i64,
    pub early: (ProviderId, (i64, i64)),
    pub late: (ProviderId, (i64, i64)),
}

/// What a composed read's [`fill`] fetched.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Filled {
    pub fetched: bool,
    pub cost_usd: Option<Decimal>,
    /// Each member that refused, in rank order, with its refusal.
    pub refused: Vec<(ProviderId, ReadError)>,
    /// The bars of the read's end still forming, as the best-ranked member
    /// that fetched them answered: never stored, so answered from here.
    pub forming: Option<(ProviderId, Part)>,
}

impl Filled {
    /// A fetch's answer `got` counted: whether a vendor answered, its cost.
    fn count(&mut self, got: &Result<Option<Part>, ReadError>) {
        if let Ok(Some(part)) = got {
            self.fetched |= part.source == Source::Vendor;
            self.cost_usd = match (self.cost_usd, part.cost_usd) {
                (Some(a), Some(b)) => Some(a + b),
                (a, b) => a.or(b),
            };
        }
    }
}

/// The id of `member`'s series of `symbol` read by `g`, held or not.
fn member_series(g: &Get, symbol: &Subject, member: Member) -> String {
    let timeframe = g.timeframe.expect("a bars read names its timeframe");
    series_id(&Series {
        symbol: symbol.key(),
        class: symbol.class().unwrap_or(InstrumentClass::Equity),
        interval: Interval::of_item(timeframe, symbol),
        adjustment: member.basis,
        provider: member.provider,
        session: super::read::session_of(g, symbol),
    })
}

/// The class a read of `symbol` composes in: none for a spread, whose legs
/// are read whole.
fn class_of(symbol: &Subject) -> Option<InstrumentClass> {
    symbol
        .class()
        .filter(|_| !matches!(symbol, Subject::Spread(_)))
}

/// What `g`'s bars read of `symbol` is asked of one member on `basis`: an
/// equity's on it, any other class's on the member's own.
fn member_adjustment(symbol: &Subject, basis: Adjustment) -> Option<Adjustment> {
    (symbol.class() == Some(InstrumentClass::Equity)).then_some(basis)
}

/// The basis each provider serves an equity's read on `basis` over `window`
/// on ([`source::equity_basis`]), the store's held corporate actions read
/// once, only for a provider not stating `basis`.
struct Bases<'a> {
    store: &'a Store,
    symbol: &'a Subject,
    basis: Adjustment,
    window: (i64, i64),
    actions: OnceCell<Option<Vec<source::Action>>>,
}

impl<'a> Bases<'a> {
    fn new(store: &'a Store, symbol: &'a Subject, basis: Adjustment, window: (i64, i64)) -> Self {
        Self {
            store,
            symbol,
            basis,
            window,
            actions: OnceCell::new(),
        }
    }

    fn of(&self, p: ProviderId) -> Option<Adjustment> {
        if source::equity_basis_why_not(p, self.basis).is_none() {
            return Some(self.basis);
        }
        let actions = self.actions.get_or_init(|| {
            reference::held_actions(self.store, self.symbol, self.window.0, self.window.1)
        });
        source::equity_basis(p, self.basis, self.window, actions.as_deref()).ok()
    }

    /// Whether a provider asked for the actions and the store holds none.
    fn unknown(&self) -> bool {
        matches!(self.actions.get(), Some(None))
    }
}

/// Whether `provider` holds a series of `symbol` at `interval` in `session`
/// ([`Store::find`]) on any basis its row states: only then is its equity
/// basis judged.
fn holds_any(
    store: &Store,
    symbol: &Subject,
    interval: Interval,
    provider: ProviderId,
    session: EquitySession,
) -> bool {
    let key = symbol.key();
    (bars_cap(provider).into_iter())
        .flat_map(|cap| cap.adjustments)
        .any(|&a| (store.find(&key, interval, a, Some(provider), session)).is_some())
}

/// The session `p` is asked a `class` read in `read` at `interval` in: the
/// first of the read's, extended and regular nested in it ([`covers`]) that
/// it serves; `None` where it serves none.
fn asked_in(
    p: ProviderId,
    class: InstrumentClass,
    interval: Interval,
    read: EquitySession,
) -> Option<EquitySession> {
    if class != InstrumentClass::Equity {
        return Some(read);
    }
    [read, EquitySession::Extended, EquitySession::Regular]
        .into_iter()
        .find(|&s| {
            covers(read, s, interval)
                && products::serves(p, class, DataProduct::Bars, Some(interval), s)
        })
}

/// Whether `m` is asked `[from, to)` of a read in `read`: it fetches, reaches
/// it, and its session has minutes there.
pub(super) fn asks(m: &Member, read: EquitySession, (from, to): (i64, i64)) -> bool {
    m.fetches
        && m.floor < to
        && (m.session == read || !super::windows(m.session, (from, to)).is_empty())
}

/// What every provider's series of the `class` item `symbol` at `interval`
/// holds together in `session`, an equity's on the basis it serves a read on
/// `basis` from `from` ([`Bases::of`]), any other class's on each provider's
/// own: a composed series' coverage.
#[must_use]
pub(super) fn held(
    store: &Store,
    symbol: &Subject,
    class: InstrumentClass,
    interval: Interval,
    (basis, from): (Adjustment, i64),
    session: EquitySession,
    now: i64,
) -> Vec<(i64, i64)> {
    let bases = Bases::new(store, symbol, basis, (from, now));
    (capped().into_iter())
        .filter(|(_, cap)| cap.classes.contains(&class))
        .filter_map(|(p, _)| {
            let basis = if class == InstrumentClass::Equity {
                if !holds_any(store, symbol, interval, p, session) {
                    return None;
                }
                bases.of(p)?
            } else {
                products::basis(Some(p))
            };
            store.find(&symbol.key(), interval, basis, Some(p), session)
        })
        .fold(Vec::new(), |held, p| {
            p.held()
                .iter()
                .fold(held, |held, &piece| union(&held, piece))
        })
}

/// The `tier` bar starts of `[from, to)` the store holds under `segments`, a
/// stretch's its own provider's alone, on [`held`]'s basis from `basis`: what
/// bars folded from `tier` were folded from.
#[must_use]
pub(super) fn starts(
    store: &Store,
    symbol: &Subject,
    segments: &[Segment],
    (tier, basis, session): (Timeframe, Adjustment, EquitySession),
    (from, to): (i64, i64),
    now: i64,
) -> Vec<i64> {
    let interval = Interval::of_item(tier, symbol);
    let bases = Bases::new(store, symbol, basis, (from, now));
    let rows = segments.iter().filter_map(|s| {
        let basis = if symbol.class() == Some(InstrumentClass::Equity) {
            bases.of(s.provider)?
        } else {
            products::basis(Some(s.provider))
        };
        let p = store.find(&symbol.key(), interval, basis, Some(s.provider), session)?;
        (store.read(&p, tier, s.from_utc.max(from), s.to_utc.min(to))).ok()
    });
    rows.flatten().map(|bar| bar.time).collect()
}

/// The members of `symbol`'s bars read `g`, best first: the providers
/// serving its class and basis, those [`HistoryPlane::source`] ranks first
/// (fetched from, but under `store_only`), then those holding a series it
/// passes over. Empty where the read is pinned, priced, a spread's, or has
/// fewer than two. A provider on another equity basis that the store's held
/// corporate actions do not settle sits out, and they are read behind for the
/// next read ([`read_actions_behind`]).
pub(super) fn members<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    (to, now): (i64, i64),
) -> Vec<Member> {
    let Some(timeframe) = g.timeframe else {
        return Vec::new();
    };
    let Some(class) = class_of(symbol) else {
        return Vec::new();
    };
    if policy.provider.is_some() || policy.dry_run {
        return Vec::new();
    }
    let basis = basis(g, policy);
    let equity = class == InstrumentClass::Equity;
    // Ranked at the read's end: a member whose depth stops short still
    // fills from its floor. Each on its own basis: an equity's `Bases`
    // judges the read's. An equity's at `regular`, which every vendor of
    // its bars serves, so a minute ranks the same in every view.
    let probe = Get {
        symbols: vec![symbol.clone()],
        class: Some(class),
        adjustment: None,
        from: Some(to - 1),
        to,
        limit: None,
        at: None,
        session: if equity {
            Some(EquitySession::Regular)
        } else {
            g.session
        },
        ..g.clone()
    };
    // A refusal ranks none: the stored series still compose, as offline.
    let sources = plane
        .source(&probe, products::Span::History, class, policy)
        .unwrap_or_default();
    let (grants, interval) = (plane.grants(), Interval::of_item(timeframe, symbol));
    let floor = |p| {
        grants
            .depth(p, class, interval, now)
            .map_or(i64::MIN, |depth| depth.start(now))
    };
    let bases = Bases::new(store, symbol, basis, (from(g), now));
    let basis_of = |p| {
        if equity {
            bases.of(p)
        } else {
            Some(series_basis(g, policy, symbol, p))
        }
    };
    let session = g.session_for(class);
    let found = |p, basis| (store.find(&symbol.key(), interval, basis, Some(p), session)).is_some();
    let walked: Vec<(ProviderId, Adjustment, bool)> = (sources.iter())
        .filter(|&&p| holds_for(policy, p))
        .filter_map(|&p| Some((p, basis_of(p)?, true)))
        .collect();
    let stored: Vec<(ProviderId, Adjustment, bool)> = (capped().into_iter())
        .filter(|(_, cap)| cap.classes.contains(&class))
        .map(|(p, _)| p)
        .filter(|p| !sources.contains(p) && holds_for(policy, *p))
        .filter(|&p| !equity || holds_any(store, symbol, interval, p, session))
        .filter_map(|p| Some((p, basis_of(p)?, false)))
        .filter(|&(p, basis, _)| found(p, basis))
        .collect();
    if bases.unknown() && !policy.store_only {
        read_actions_behind(plane, symbol, policy, (from(g), now));
    }
    // A member serving no session nested in the read is asked nothing.
    let members: Vec<(Member, Option<EquitySession>)> = (walked.into_iter().chain(stored))
        .map(|(provider, basis, fetches)| {
            let asked = asked_in(provider, class, interval, session);
            let member = Member {
                provider,
                fetches: fetches && !policy.store_only && asked.is_some(),
                floor: floor(provider),
                basis,
                session: asked.unwrap_or(session),
            };
            (member, asked)
        })
        .collect();
    // None serving the read's session: the non-composed path refuses it.
    if members.len() < 2 || members.iter().all(|(_, asked)| *asked != Some(session)) {
        return Vec::new();
    }
    members.into_iter().map(|(m, _)| m).collect()
}

/// Whether `p`'s stored series may answer a read on `policy`: never a plugin's
/// process's for a read an order acts on ([`Policy::acts`]).
fn holds_for(policy: &Policy, p: ProviderId) -> bool {
    !(policy.acts && super::plugin::facts(p).is_some_and(|facts| facts.process))
}

/// `symbol`'s corporate actions over `window` read behind off each provider
/// in their walk ([`HistoryPlane::behind`]), never waited on: a provider on
/// another basis joins the read after they land ([`Bases::of`]).
fn read_actions_behind<P: HistoryPlane + ?Sized>(
    plane: &P,
    symbol: &Subject,
    policy: &Policy,
    (from, now): (i64, i64),
) {
    let ask = reference::actions_ask(symbol, from, now);
    let walk = plane.source(
        &ask,
        source::span(&ask),
        InstrumentClass::Equity,
        &Policy::default(),
    );
    for provider in walk.unwrap_or_default() {
        let pinned = Policy {
            provider: Some(provider),
            lane: policy.lane,
            ..Policy::default()
        };
        plane.behind(DataProduct::CorporateActions, &ask, &pinned);
    }
}

/// One symbol's bars read as the store holds them: each provider's series of
/// it, a member's on its basis, any other's on the read's, in its session, at
/// the timeframe's base interval.
#[derive(Clone, Copy)]
struct Held<'a> {
    store: &'a Store,
    /// The plans a member's lateness is read under ([`super::held_through`]).
    grants: &'a super::grants::Grants,
    g: &'a Get,
    policy: &'a Policy,
    symbol: &'a Subject,
    members: &'a [Member],
    timeframe: Timeframe,
}

impl<'a> Held<'a> {
    fn of(
        store: &'a Store,
        grants: &'a super::grants::Grants,
        g: &'a Get,
        policy: &'a Policy,
        symbol: &'a Subject,
        members: &'a [Member],
    ) -> Self {
        Self {
            store,
            grants,
            g,
            policy,
            symbol,
            members,
            timeframe: g.timeframe.expect("a bars read names its timeframe"),
        }
    }

    fn class(&self) -> InstrumentClass {
        self.symbol.class().unwrap_or(InstrumentClass::Equity)
    }

    fn session(&self) -> EquitySession {
        self.g.session_for(self.class())
    }

    fn basis(&self, provider: ProviderId) -> Adjustment {
        (self.members.iter().find(|m| m.provider == provider)).map_or_else(
            || series_basis(self.g, self.policy, self.symbol, provider),
            |m| m.basis,
        )
    }

    /// `provider`'s series, its fetches those reaching into the read and the
    /// windows beside it.
    fn series(&self, provider: ProviderId) -> Option<Provenance> {
        let reach = Some((
            from(self.g) - WINDOW_REACH,
            self.g.to.saturating_add(WINDOW_REACH),
        ));
        let (key, interval) = (
            self.symbol.key(),
            Interval::of_item(self.timeframe, self.symbol),
        );
        let (basis, session) = (self.basis(provider), self.session());
        (self.store).find_over(&key, interval, basis, Some(provider), session, reach)
    }

    /// The member `provider` is: a join's side always is one.
    fn member(&self, provider: ProviderId) -> Member {
        *(self.members.iter())
            .find(|m| m.provider == provider)
            .expect("a join's side is a member")
    }

    fn asks(&self, m: &Member, span: (i64, i64)) -> bool {
        asks(m, self.session(), span)
    }

    /// `provider`'s base bars over `[from, to)`.
    ///
    /// # Errors
    /// A held row that does not read ([`super::unreadable`]).
    fn rows(&self, provider: ProviderId, (from, to): (i64, i64)) -> Result<Vec<OHLCV>, ReadError> {
        let base = Interval::of_item(self.timeframe, self.symbol).timeframe();
        let Some(series) = self.series(provider) else {
            return Ok(Vec::new());
        };
        (self.store.read(&series, base, from, to))
            .map_err(|why| super::unreadable(&series, Some(provider), &why))
    }

    fn holds(&self, provider: ProviderId, (from, to): (i64, i64)) -> bool {
        (self.series(provider))
            .is_some_and(|series| pieces(series.held(), from, to, 0, i64::MAX).is_empty())
    }

    /// When `provider` fetched any of `[from, to)`, each time.
    fn fetched_at(&self, provider: ProviderId, (from, to): (i64, i64)) -> Vec<i64> {
        (self.series(provider).iter())
            .flat_map(|series| series.fetches().to_vec())
            .filter(|fetch| fetch.from < to && from < fetch.to)
            .map(|fetch| fetch.at_utc)
            .collect()
    }

    /// `provider`'s base bars beside `at`, after it where `after`: the chart
    /// session ([`super::chart_session`]) of the bar nearest `at`, a `24h` day
    /// from 20:00 ET the evening before, or its [`DAILY_WINDOW`] nearest daily
    /// bars.
    ///
    /// # Errors
    /// As [`Self::rows`].
    fn window(&self, provider: ProviderId, at: i64, after: bool) -> Result<Vec<OHLCV>, ReadError> {
        let span = if after {
            (at, at + WINDOW_REACH)
        } else {
            (at - WINDOW_REACH, at)
        };
        let mut bars = self.rows(provider, span)?;
        let n = bars.len();
        if !self.timeframe.is_intraday() {
            return Ok(if after {
                bars.truncate(DAILY_WINDOW);
                bars
            } else {
                bars.split_off(n.saturating_sub(DAILY_WINDOW))
            });
        }
        let nearest = if after { bars.first() } else { bars.last() };
        let day = nearest.and_then(|bar| {
            super::chart_session(&self.symbol.key(), self.class(), self.session(), bar.time)
        });
        bars.retain(|bar| day.is_some_and(|(open, close)| (open..close).contains(&bar.time)));
        Ok(bars)
    }

    /// The `[start, end)` of the read's bar that `t` falls inside of, where
    /// `t` is not its start: a join there would split it. `None` at the base
    /// interval, which no join splits.
    fn straddled(&self, t: i64) -> Option<(i64, i64)> {
        let tf = self.timeframe;
        if Interval::of_item(tf, self.symbol).timeframe() == tf {
            return None;
        }
        let (start, end) = if tf.is_intraday() {
            let (open, close) =
                super::chart_session(&self.symbol.key(), self.class(), self.session(), t)?;
            let start = taji_types::bar_start_from(t, tf, open);
            (start, (start + tf.seconds()).min(close))
        } else {
            let start = taji_types::bar_start(t, tf);
            (start, super::next_start(start, tf))
        };
        (start != t).then_some((start, end))
    }
}

/// What `series` holds only as an answer that added nothing: each fetch's span
/// less what any fetch `added` rows over, so an answer of only its overlap
/// passes its span on. Rows anywhere in a span hold it from the first to the
/// last, and [`answering`] keeps off-session spans, so a closed night or a tip
/// past the close passes nothing on.
fn rowless(series: &Provenance, added: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let spans = (series.fetches().iter())
        .filter(|fetch| fetch.from < fetch.to)
        .fold(Vec::new(), |all, fetch| union(&all, (fetch.from, fetch.to)));
    without(&spans, added)
}

/// `spans` without `cut`, both sorted and disjoint.
fn without(spans: &[(i64, i64)], cut: &[(i64, i64)]) -> Vec<(i64, i64)> {
    (spans.iter())
        .flat_map(|&(a, b)| pieces(cut, a, b, 0, i64::MAX))
        .collect()
}

/// Each member's spans for [`sweep`], best first: what it holds with rows or
/// over no session, then what it holds only as an answer adding nothing
/// ([`rowless`]) where no member that fetches and reaches it is yet to be
/// asked. The rest of such an answer holds for no one, so it is lacking and [`fill`] passes it
/// down: a closed night is nothing to ask another vendor for.
fn answering(held: &Held, members: &[Member], now: i64) -> Vec<(ProviderId, Vec<(i64, i64)>)> {
    let (key, class) = (held.symbol.key(), held.class());
    let interval = Interval::of_item(held.timeframe, held.symbol);
    let in_session = |&(a, b): &(i64, i64)| {
        let tier = interval.timeframe();
        super::tail_start(&key, class, tier, held.g.session_for(class), 1, b) >= a
    };
    let series: Vec<_> = (members.iter())
        .map(|m| {
            let series = held.series(m.provider);
            let spans = series.as_ref().map_or(Vec::new(), |s| s.held().to_vec());
            // A fetch's span may run past what it held, which stops at its ceiling.
            let empty = series.as_ref().map_or(Vec::new(), |s| {
                let added = held.store.added(&s.id);
                without(&spans, &without(&spans, &rowless(s, &added)))
                    .into_iter()
                    .filter(in_session)
                    .collect()
            });
            (*m, spans, empty)
        })
        .collect();
    let unasked = |(a, b): (i64, i64)| -> Vec<(i64, i64)> {
        (series.iter())
            .filter(|(m, ..)| m.fetches)
            .flat_map(|(m, spans, _)| {
                let on = (key.as_str(), class, m.session);
                let reach = super::held_through(m.provider, on, interval, held.grants, now);
                pieces(spans, a.max(m.floor), b.min(reach), 0, i64::MAX)
            })
            .fold(Vec::new(), |open, piece| union(&open, piece))
    };
    let rows = (series.iter()).map(|(m, spans, empty)| (m.provider, without(spans, empty)));
    let settled = (series.iter()).map(|(m, _, empty)| {
        let open: Vec<(i64, i64)> = empty.iter().flat_map(|&e| unasked(e)).collect();
        (m.provider, without(empty, &open))
    });
    rows.chain(settled).collect()
}

/// `symbol`'s plan over `[from, to)` of `g`: with `members`, each instant of
/// their whole held spans the best-ranked one's holding it ([`answering`]), no
/// join splitting a bar of `g`'s timeframe, clipped to the read; without, the one series the
/// read takes, the pinned provider's, else any provider's lacking least
/// ([`series_basis`]).
#[must_use]
pub(super) fn plan(
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    (to, now): (i64, i64),
    members: &[Member],
    grants: &super::grants::Grants,
) -> Plan {
    let from = from(g);
    if matches!(symbol, Subject::Spread(_)) {
        return Plan {
            runs: vec![(None, from, to)],
            ..Plan::default()
        };
    }
    let held = Held::of(store, grants, g, policy, symbol, members);
    if !members.is_empty() {
        let mut plan = sweep(&answering(&held, members, now), from, to, &held);
        plan.provider = members.iter().find(|m| m.fetches).map(|m| m.provider);
        return plan;
    }
    let unheld = |spans: &[(i64, i64)]| spans.iter().map(|(a, b)| b - a).sum::<i64>();
    let mut best: Option<(ProviderId, Vec<_>, i64)> = None;
    let candidates = (capped().into_iter())
        .map(|(p, _)| p)
        .chain([ProviderId::SYNTHETIC])
        .filter(|p| policy.provider.is_none_or(|pinned| pinned == *p) && holds_for(policy, *p));
    for provider in candidates {
        let Some(series) = held.series(provider) else {
            continue;
        };
        let spans = series.held().to_vec();
        let lacking = unheld(&pieces(&spans, from, to, 0, i64::MAX));
        if best.as_ref().is_none_or(|(_, _, least)| lacking < *least) {
            best = Some((provider, spans, lacking));
        }
        if lacking == 0 {
            break;
        }
    }
    match best {
        Some((provider, spans, _)) => {
            // One series has no join, so only the read's own span is swept.
            let spans = (spans.into_iter())
                .map(|(a, b)| (a.max(from), b.min(to)))
                .filter(|(a, b)| a < b)
                .collect();
            Plan {
                provider: Some(provider),
                ..sweep(&[(provider, spans)], from, to, &held)
            }
        }
        None => Plan {
            lacking: vec![(from, to)],
            provider: policy.provider,
            ..Plan::default()
        },
    }
}

/// The hull of `held` and `[from, to)` cut where any of `held` starts or
/// ends, each piece the first's holding it whole, adjacent pieces of one
/// provider one run, its joins kept, then clipped to `[from, to)`. A cut
/// between two providers inside a bar of `read`'s timeframe moves to that
/// bar's edges, so the bar is the first's holding it whole, else lacking.
fn sweep(held: &[(ProviderId, Vec<(i64, i64)>)], from: i64, to: i64, read: &Held) -> Plan {
    let mut cuts: BTreeSet<i64> = BTreeSet::from([from, to]);
    for (_, spans) in held {
        for &(a, b) in spans {
            cuts.extend([a, b]);
        }
    }
    let owner = |a: i64, b: i64| {
        held.iter()
            .find(|(_, spans)| spans.iter().any(|&(s, e)| s <= a && b <= e))
            .map(|(p, _)| *p)
    };
    for t in cuts.clone() {
        let (Some(&a), Some(&b)) = (cuts.range(..t).next_back(), cuts.range(t + 1..).next()) else {
            continue;
        };
        let (left, right) = (owner(a, t), owner(t, b));
        if !cuts.contains(&t) || left.is_none() || right.is_none() || left == right {
            continue;
        }
        if let Some((start, end)) = read.straddled(t) {
            cuts.retain(|cut| !(start < *cut && *cut < end));
            cuts.extend([start, end]);
        }
    }
    let cuts: Vec<i64> = cuts.into_iter().collect();
    let whole = of_pieces(
        cuts.windows(2)
            .map(|piece| (owner(piece[0], piece[1]), piece[0], piece[1])),
    );
    let joins = (whole.runs.iter().zip(whole.runs.iter().skip(1)))
        .filter_map(|(&(early, a, b), &(late, c, d))| {
            Some(Join {
                at: c,
                early: (early?, (a, b)),
                late: (late?, (c, d)),
            })
        })
        .filter(|join| join.early.0 != join.late.0)
        .collect();
    let clip = |(a, b): (i64, i64)| (a.max(from), b.min(to));
    Plan {
        runs: (whole.runs.into_iter())
            .filter_map(|(provider, a, b)| {
                let (a, b) = clip((a, b));
                (a < b).then_some((provider, a, b))
            })
            .collect(),
        lacking: (whole.lacking.into_iter().map(clip))
            .filter(|(a, b)| a < b)
            .collect(),
        joins,
        provider: None,
    }
}

/// Pieces of time in order, each a provider's or none's, as a plan:
/// adjacent ones of one owner joined.
fn of_pieces(pieces: impl IntoIterator<Item = (Option<ProviderId>, i64, i64)>) -> Plan {
    let mut plan = Plan::default();
    let mut last: Option<(Option<ProviderId>, i64, i64)> = None;
    let mut push = |piece: (Option<ProviderId>, i64, i64)| match piece.0 {
        Some(_) => plan.runs.push(piece),
        None => plan.lacking.push((piece.1, piece.2)),
    };
    for (owner, a, b) in pieces {
        match &mut last {
            Some((held, _, end)) if *held == owner && *end == a => *end = b,
            _ => {
                if let Some(done) = last.replace((owner, a, b)) {
                    push(done);
                }
            }
        }
    }
    if let Some(done) = last {
        push(done);
    }
    plan
}

/// `members` with those that `refused` this read fetching nothing, so no span
/// an answer added nothing to waits on them.
pub(super) fn asking(members: &[Member], refused: &[(ProviderId, ReadError)]) -> Vec<Member> {
    (members.iter())
        .map(|m| Member {
            fetches: m.fetches && !refused.iter().any(|(p, _)| *p == m.provider),
            ..*m
        })
        .collect()
}

/// Each span `symbol`'s composed plan lacks fetched at once, near ones off one
/// member as one ([`coalesced`]), futures built newest first so the newest
/// reaches each gate first, off the best-ranked member that fetches and
/// reaches it, from its floor, the next one starting at [`gate::first_page`]
/// ([`race`]); under `refresh` the whole read first. A
/// member answering a refusal that [`spills`] is asked nothing more
/// (`refused`), and the plan is made again. None fetching, it fetches nothing.
///
/// # Errors
/// Any other refusal.
#[allow(clippy::too_many_arguments)]
pub(super) async fn fill<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    (to, now): (i64, i64),
    members: &[Member],
) -> Result<Filled, ReadError> {
    let mut filled = Filled::default();
    let mut tried: BTreeSet<((i64, i64), ProviderId)> = BTreeSet::new();
    let mut refresh = policy.refresh;
    let rank = |p: ProviderId| members.iter().position(|m| m.provider == p);
    let grants = &plane.grants();
    let holder = Held::of(store, grants, g, policy, symbol, members);
    loop {
        let lacking = if refresh {
            vec![(from(g), to)]
        } else {
            let asking = asking(members, &filled.refused);
            plan(store, g, policy, symbol, (to, now), &asking, grants).lacking
        };
        let round: Vec<((i64, i64), Member, Option<Member>)> = (lacking.iter().rev())
            .filter_map(|&gap| {
                let mut able = members.iter().filter(|m| {
                    holder.asks(m, gap)
                        && !filled.refused.iter().any(|(p, _)| *p == m.provider)
                        && !tried.contains(&(gap, m.provider))
                        && (refresh || !holder.holds(m.provider, gap))
                });
                Some((gap, *able.next()?, able.next().copied()))
            })
            .collect();
        let round = coalesced(round, &holder);
        if round.is_empty() {
            filled.refused.sort_by_key(|(p, _)| rank(*p));
            return Ok(filled);
        }
        let races = (round.iter()).map(|&(gap, first, next)| {
            race(plane, store, g, policy, symbol, gap, refresh, first, next)
        });
        let answered = futures_util::future::join_all(races).await;
        refresh = false;
        for (&(gap, ..), asked) in round.iter().zip(answered) {
            for (member, got) in asked {
                tried.insert((gap, member.provider));
                filled.count(&got);
                if gap.1 == to
                    && let Ok(Some(part)) = &got
                    && part.error.is_none()
                    && let Some(forming) = forming_of(g, symbol, part, to)
                {
                    let better = filled.forming.as_ref().is_none_or(|(p, _)| {
                        rank(member.provider).unwrap_or(usize::MAX) < rank(*p).unwrap_or(usize::MAX)
                    });
                    if better {
                        filled.forming = Some((member.provider, forming));
                    }
                }
                match refused_by(got) {
                    Some(e) if !spills(&e) => return Err(e),
                    Some(e) if !filled.refused.iter().any(|(p, _)| *p == member.provider) => {
                        filled.refused.push((member.provider, e));
                    }
                    _ => {}
                }
            }
        }
    }
}

/// `part` cut to its bars still forming at `to`, the bars [`Hub::fetch`]
/// answers and never stores; `None` where none is.
fn forming_of(g: &Get, symbol: &Subject, part: &Part, to: i64) -> Option<Part> {
    let class = super::read::classed(g, symbol).ok()?;
    let (key, timeframe) = (symbol.key(), g.timeframe?);
    let batch = part.rows.batch()?;
    let first = taji_brokerage::read::ohlcv(batch).iter().position(|bar| {
        super::shown_forming(&key, class, timeframe, g.session_for(class), bar.time, to)
    })?;
    // The hours it lacks are its stored run's to state.
    let batch = super::read::with_gaps(batch.slice(first, batch.num_rows() - first), Vec::new());
    Some(Part {
        count: batch.num_rows(),
        rows: Rows::Batch(batch),
        ..part.clone()
    })
}

/// `round`, newest first, each gap joined to the older one beside it where
/// both ask the same members, the first or a member ranked before it holds
/// what lies between, and their [`super::pieces`] reaches into it meet: one
/// request, where two would collide on the series' claim and run one after
/// the other. So a `24h` read's nights behind a vendor holding the days are
/// one request, not one a night.
fn coalesced(
    round: Vec<((i64, i64), Member, Option<Member>)>,
    held: &Held,
) -> Vec<((i64, i64), Member, Option<Member>)> {
    let reach = 2 * super::overlap(Interval::of_item(held.timeframe, held.symbol));
    let holds = |first: Member, between: (i64, i64)| {
        (held.members.iter())
            .take_while(|m| m.provider != first.provider)
            .chain([&first])
            .any(|m| held.holds(m.provider, between))
    };
    let mut joined: Vec<((i64, i64), Member, Option<Member>)> = Vec::new();
    for (gap, first, next) in round {
        match joined.last_mut() {
            Some((newer, f, n))
                if (*f, *n) == (first, next)
                    && newer.0 - gap.1 < reach
                    && holds(first, (gap.1, newer.0)) =>
            {
                newer.0 = gap.0;
            }
            _ => joined.push((gap, first, next)),
        }
    }
    joined
}

/// One member's answer to a gap: a [`fetch`]'s.
type Asked = (Member, Result<Option<Part>, ReadError>);

/// Whether `[from, to)` of `g` lies inside one bar begun before it, so the
/// read holds no bar whole and lacks nothing.
pub(super) fn inside_a_bar(
    store: &Store,
    grants: &super::grants::Grants,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    to: i64,
) -> bool {
    Held::of(store, grants, g, policy, symbol, &[])
        .straddled(from(g))
        .is_some_and(|(_, end)| to <= end)
}

/// `gap`, from the start of the bar it opens inside where the read holds that
/// bar whole, fetched off `first`, and past [`gate::first_page`] off `next` too,
/// `first` then hushed ([`silent`]): the first answer with rows wins and the
/// other is dropped; its call is cancelled and it is not `refused`, what it
/// stored stays, and a dropped `first` is [`Store::hedge`]d over its span for
/// [`reclaim`]. A refusal or an empty answer waits on the other. One entry per
/// member asked, a dropped one's `Ok(None)`. A hedge rather than a cut-off: a
/// slow member may be the only one holding the gap.
#[allow(clippy::too_many_arguments)]
async fn race<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    gap: (i64, i64),
    refresh: bool,
    first: Member,
    next: Option<Member>,
) -> Vec<Asked> {
    let grants = &plane.grants();
    let held = Held::of(store, grants, g, policy, symbol, &[]);
    let start = held.straddled(gap.0).map_or(gap.0, |(start, _)| start);
    let start = if start < from(g) { gap.0 } else { start };
    let asked = |m: Member| {
        let span = (start.max(m.floor), gap.1);
        fetch(plane, store, g, policy, symbol, m, span, refresh)
    };
    let (Some(next), Some(page)) = (next, gate::first_page()) else {
        return vec![(first, asked(first).await)];
    };
    let mut slow = std::pin::pin!(asked(first));
    tokio::select! {
        got = &mut slow => return vec![(first, got)],
        () = tokio::time::sleep(page) => hush(plane, first.provider),
    }
    let other = std::pin::pin!(asked(next));
    match futures_util::future::select(slow, other).await {
        Either::Left((got, other)) => settled((first, got), next, other).await,
        Either::Right((got, slow)) => {
            if rows(&got) {
                let (id, span) = (
                    member_series(g, symbol, first),
                    (gap.0.max(first.floor), gap.1),
                );
                if let Err(why) = store.hedge(&id, span) {
                    log::warn!("pulls: {id} ({why})");
                }
            }
            settled((next, got), first, slow).await
        }
    }
}

/// `member`'s [`fetch`] of `span` it lost on a hedge, as its own read on the
/// hub's runtime where there is one: a read that stops waiting on it leaves it
/// to land behind. Answered, the span is cleared ([`Store::unhedge`]), so the
/// next read takes its rows.
async fn behind<P: HistoryPlane + ?Sized>(
    plane: &P,
    held: &Held<'_>,
    member: Member,
    span: (i64, i64),
) -> Result<Option<Part>, ReadError> {
    let (store, g, policy, symbol) = (held.store, held.g, held.policy, held.symbol);
    let id = member_series(g, symbol, member);
    let Some(hub) = plane.hub() else {
        let got = fetch(plane, store, g, policy, symbol, member, span, false).await;
        answered(store, &id, span, &got);
        return got;
    };
    let (store, g, policy, symbol) = (store.clone(), g.clone(), *policy, symbol.clone());
    // Its own read, never the asking one's: a dropped waiter would skip the
    // calls not yet made.
    let read = gate::Read {
        lane: gate::READ.try_with(|r| r.lane).unwrap_or(policy.lane),
        wanted: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
    };
    let task = hub
        .runtime
        .clone()
        .spawn(gate::READ.scope(read, async move {
            let got = fetch(&*hub, &store, &g, &policy, &symbol, member, span, false).await;
            answered(&store, &id, span, &got);
            got
        }));
    match task.await {
        Ok(got) => got,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

/// `span` of `id` cleared of its hedge where `got` answered.
fn answered(store: &Store, id: &str, span: (i64, i64), got: &Result<Option<Part>, ReadError>) {
    if matches!(got, Ok(Some(part)) if part.error.is_none())
        && let Err(why) = store.unhedge(id, span)
    {
        log::warn!("pulls: {id} ({why})");
    }
}

/// Whether `provider` went unanswered past a read's [`gate::first_page`] and
/// has answered no call since ([`gate::Gate::silent`]).
fn silent<P: HistoryPlane + ?Sized>(plane: &P, provider: ProviderId) -> bool {
    plane
        .hub()
        .is_some_and(|hub| hub.gate(provider).is_ok_and(|gate| gate.silent()))
}

fn hush<P: HistoryPlane + ?Sized>(plane: &P, provider: ProviderId) {
    if let Some(hub) = plane.hub()
        && let Ok(gate) = hub.gate(provider)
    {
        gate.hush();
    }
}

/// Whether a fetch answered rows.
fn rows(got: &Result<Option<Part>, ReadError>) -> bool {
    matches!(got, Ok(Some(part)) if part.error.is_none() && part.count > 0)
}

/// `won`, the race's first answer, and `other`'s: dropped behind rows, else
/// waited on.
async fn settled(
    won: Asked,
    other: Member,
    rest: impl std::future::Future<Output = Result<Option<Part>, ReadError>>,
) -> Vec<Asked> {
    let got = if rows(&won.1) { Ok(None) } else { rest.await };
    vec![won, (other, got)]
}

/// Whether a member's refusal passes its gap to the next member.
fn spills(e: &ReadError) -> bool {
    matches!(
        e,
        ReadError::RateLimited { .. }
            | ReadError::NotServed { .. }
            | ReadError::NotListed { .. }
            | ReadError::NotLinked { .. }
            | ReadError::Vendor { .. }
            | ReadError::FetchFirst { .. }
    )
}

/// `span` of `symbol` fetched off `member` alone on its basis, in its
/// session, and stored: its part, a rate limit's partial one with its
/// `error`; `Err` its refusal.
#[allow(clippy::too_many_arguments)]
async fn fetch<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    member: Member,
    (from, to): (i64, i64),
    refresh: bool,
) -> Result<Option<Part>, ReadError> {
    let session = if member.session == super::read::session_of(g, symbol) {
        g.session
    } else {
        Some(member.session)
    };
    let one = Get {
        symbols: vec![symbol.clone()],
        adjustment: member_adjustment(symbol, member.basis),
        from: Some(from),
        to,
        limit: None,
        at: None,
        session,
        ..g.clone()
    };
    let pinned = Policy {
        provider: Some(member.provider),
        refresh,
        store_only: false,
        ..*policy
    };
    let answer = plane.fetch(&one, &pinned, &store.paid()).await?;
    match (
        answer.parts.into_iter().next(),
        answer.missing.into_iter().next(),
    ) {
        (Some(part), _) => Ok(Some(part)),
        (None, Some(missing)) => Err(missing.error),
        (None, None) => Ok(None),
    }
}

/// A [`fetch`]'s refusal: its error, or its part's.
fn refused_by(got: Result<Option<Part>, ReadError>) -> Option<ReadError> {
    got.map(|part| part.and_then(|part| part.error))
        .unwrap_or_else(Some)
}

/// One run of a plan read: its provider, its span, its rows.
struct Run {
    provider: ProviderId,
    span: (i64, i64),
    part: Part,
}

impl Run {
    /// Its bars from `end` on dropped.
    fn end_at(&mut self, end: i64) {
        let Rows::Batch(batch) = &self.part.rows else {
            return;
        };
        if self.span.1 <= end {
            return;
        }
        let bars = taji_brokerage::read::ohlcv(batch);
        self.part.count = bars.partition_point(|bar| bar.time < end);
        self.part.rows = Rows::Batch(batch.slice(0, self.part.count));
        self.span.1 = end;
    }
}

/// `symbol`'s composed read `g` off the store as at `now`: each run of its
/// plan read in turn, `g`'s `limit` across them all, then each of its plan's
/// joins at an instant in `policy.joins` checked ([`check`]), else in the
/// read's interior; clamped, none at or past its rows' end; one that passed
/// and is unchanged since, not again ([`Passed`]). A join whose
/// better-ranked side lost a hedge over the other's run is first
/// [`reclaim`]ed. A check or reclaim that fetched a side makes the read again.
///
/// # Errors
/// [`ReadError::Seam`] for a join rejected; a member's refusal where a join's
/// sides hold no bar in common; a read's or refetch's refusal.
#[allow(clippy::too_many_arguments)]
pub(super) async fn answer<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    members: &[Member],
    filled: &Filled,
    now: i64,
) -> Result<Part, ReadError> {
    let grants = &plane.grants();
    let held = Held::of(store, grants, g, policy, symbol, members);
    let span = (from(g), g.to);
    let (lo, hi) = (policy.joins).unwrap_or((span.0.saturating_add(1), span.1.saturating_sub(1)));
    let mut refused = filled.refused.clone();
    let mut filled = filled.clone();
    let mut refetched: Vec<i64> = Vec::new();
    let mut reclaimed: Vec<(ProviderId, (i64, i64))> = Vec::new();
    'read: loop {
        let asking = asking(members, &filled.refused);
        let plan = plan(store, g, policy, symbol, (g.to, now), &asking, grants);
        let (mut runs, clamped) = read_runs(&held, &plan, now)?;
        if let (Some((provider, part)), Some(&(from_utc, end)), false) =
            (&filled.forming, plan.lacking.last(), clamped)
            && end == g.to
        {
            // A forming bar is the fetch's whole, never the stored part of it.
            let forming = part.rows.batch().map(taji_brokerage::read::ohlcv);
            let first = forming.and_then(|bars| Some(bars.first()?.time));
            let start = first.map_or(from_utc, |first| first.min(from_utc));
            runs.retain_mut(|run| {
                run.end_at(start);
                run.part.count > 0
            });
            runs.push(Run {
                provider: *provider,
                span: (start, g.to),
                part: part.clone(),
            });
        }
        let end = (runs.last()).and_then(|run| run.part.through_utc.filter(|_| clamped));
        let hi = end.map_or(hi, |end| hi.min(end - 1));
        for join in (plan.joins.iter()).filter(|join| (lo..=hi).contains(&join.at)) {
            let reclaiming = reclaim(
                plane,
                &held,
                members,
                join,
                span,
                (&mut refused, &mut filled),
                &mut reclaimed,
            );
            if reclaiming.await? {
                continue 'read;
            }
            if passed(&held, members, join) {
                continue;
            }
            let checked = check(
                plane,
                &held,
                members,
                join,
                span,
                &mut refused,
                &mut refetched,
            );
            if !checked.await? {
                continue 'read;
            }
            // A side refused this read was judged on what it held, not what
            // it would fetch: the next read checks again.
            let sides = [join.early.0, join.late.0];
            if !refused.iter().any(|(p, _)| sides.contains(p)) {
                let (key, judged) = Passed::of(&held, members, join);
                lock(&PASSED).insert(key, judged);
            }
        }
        let basis = (symbol.class() == Some(InstrumentClass::Equity)).then(|| basis(g, policy));
        return Ok(composed(symbol, runs, clamped, &filled, basis));
    }
}

/// `plan`'s runs read off the store, the runs serving rows, and whether rows
/// remain past them: `g`'s `limit` spent.
fn read_runs(held: &Held, plan: &Plan, now: i64) -> Result<(Vec<Run>, bool), ReadError> {
    let read = |provider: ProviderId, (from, to): (i64, i64), limit| {
        let run = Get {
            symbols: vec![held.symbol.clone()],
            adjustment: member_adjustment(held.symbol, held.basis(provider)),
            from: Some(from),
            to,
            limit,
            ..held.g.clone()
        };
        let pinned = Policy {
            provider: Some(provider),
            store_only: true,
            ..*held.policy
        };
        super::read::sole_part(super::read::held_bars_at(
            held.store,
            &run,
            &pinned,
            false,
            held.grants,
            now,
        ))
    };
    let runs: Vec<(ProviderId, (i64, i64))> = (plan.runs.iter())
        .filter_map(|&(provider, from, to)| Some((provider?, (from, to))))
        .collect();
    let mut out = Vec::new();
    let mut left = held.g.limit;
    for (i, &(provider, span)) in runs.iter().enumerate() {
        if left == Some(0) {
            let more = (runs[i..].iter())
                .any(|&(p, span)| read(p, span, Some(1)).is_ok_and(|part| part.count > 0));
            return Ok((out, more));
        }
        let part = read(provider, span, left)?;
        left = left.map(|n| n.saturating_sub(part.count));
        let clamped = part.clamped;
        if part.count > 0 {
            out.push(Run {
                provider,
                span,
                part,
            });
        }
        if clamped {
            return Ok((out, true));
        }
    }
    Ok((out, false))
}

/// Whether `join`'s worse-ranked side's run within `span` was fetched off
/// the better-ranked side, `filled` counting it: where that side lost a hedge
/// over it ([`race`]), fetches, reaches it, is not [`silent`], was not
/// `refused` in this read and was not `reclaimed` for it in this read. Its
/// rows own the run and the join goes; answered, its lost span is cleared.
/// Unanswered at [`gate::first_page`] it is hushed and finishes [`behind`]
/// the read, which answers off the held rows.
///
/// # Errors
/// A refusal that does not [`spills`].
async fn reclaim<P: HistoryPlane + ?Sized>(
    plane: &P,
    held: &Held<'_>,
    members: &[Member],
    join: &Join,
    span: (i64, i64),
    (refused, filled): (&mut Vec<(ProviderId, ReadError)>, &mut Filled),
    reclaimed: &mut Vec<(ProviderId, (i64, i64))>,
) -> Result<bool, ReadError> {
    let member = |p: ProviderId| members.iter().find(|m| m.provider == p).copied();
    let rank = |p: ProviderId| members.iter().position(|m| m.provider == p);
    let (Some(early), Some(late)) = (member(join.early.0), member(join.late.0)) else {
        return Ok(false);
    };
    let (high, run) = if rank(early.provider) <= rank(late.provider) {
        (early, join.late.1)
    } else {
        (late, join.early.1)
    };
    let id = member_series(held.g, held.symbol, high);
    let lost = (held.store.hedged(&id).into_iter())
        .map(|(a, b)| (a.max(run.0).max(span.0), b.min(run.1).min(span.1)))
        .find(|(a, b)| a < b);
    let Some(lost) = lost else {
        return Ok(false);
    };
    if !high.fetches
        || high.floor >= lost.1
        || refused.iter().any(|(p, _)| *p == high.provider)
        || reclaimed.contains(&(high.provider, lost))
        || silent(plane, high.provider)
    {
        return Ok(false);
    }
    reclaimed.push((high.provider, lost));
    let asked = behind(plane, held, high, (lost.0.max(high.floor), lost.1));
    let got = match gate::first_page() {
        Some(page) => {
            let Ok(got) = tokio::time::timeout(page, asked).await else {
                hush(plane, high.provider);
                return Ok(false);
            };
            got
        }
        None => asked.await,
    };
    filled.count(&got);
    match refused_by(got) {
        Some(e) if !spills(&e) => return Err(e),
        Some(e) if refused.iter().all(|(p, _)| *p != high.provider) => {
            refused.push((high.provider, e));
        }
        _ => {}
    }
    Ok(true)
}

/// `side`'s fetch of a join's `window`, given [`gate::first_page`].
async fn window_fetch<P: HistoryPlane + ?Sized>(
    plane: &P,
    held: &Held<'_>,
    side: ProviderId,
    window: (i64, i64),
) -> Result<Option<Part>, ReadError> {
    let (g, policy, symbol) = (held.g, held.policy, held.symbol);
    let got = fetch(
        plane,
        held.store,
        g,
        policy,
        symbol,
        held.member(side),
        window,
        false,
    );
    match gate::first_page() {
        Some(page) => (tokio::time::timeout(page, got).await).unwrap_or_else(|_| {
            Err(ReadError::RateLimited {
                tried: Vec::new(),
                provider: side,
                rest_after: None,
                reason: format!("no window within {}s", page.as_secs()),
            })
        }),
        None => got.await,
    }
}

/// Whether `join` passes [`seam`] off the store; `false` once a side was
/// fetched again, so the read over `span` is made again.
///
/// Each side's window is its own base bars nearest the join on its side; a
/// side with none passes it unchecked. A side can fetch a window where it
/// fetches and its floor is at or before the window's start. The window
/// compared is the better-ranked side's where the other holds a bar of it or
/// can fetch it, else the other's where the better-ranked one does, else the
/// better-ranked one's. A side that can fetch it, was not `refused` in this
/// read and does not hold it fetches it once, both sides at once, each given
/// [`gate::first_page`] (no second member: the other side fetches the window
/// too); refused or
/// silent past it, it joins `refused` and the window is judged as held.
/// Rejected, a side that fetches, was not refused, and whose every fetch over
/// the window is older than the other side's every one is fetched again with
/// `refresh`, once a join a read
/// (`refetched`): its run within `span` with the window, from its floor. The
/// better-ranked side's window sharing no bar and neither side refused, that
/// side fetches the other's once in its place, the same once: a delayed side never reaches the better
/// side's newest bars, and a join with a single bar on that side would refuse
/// for good.
///
/// # Errors
/// [`ReadError::Seam`] for a rejection; where the sides hold no bar in
/// common, the refusal of a side lacking the window; the refetch's refusal,
/// in its error or its part's.
async fn check<P: HistoryPlane + ?Sized>(
    plane: &P,
    held: &Held<'_>,
    members: &[Member],
    join: &Join,
    span: (i64, i64),
    refused: &mut Vec<(ProviderId, ReadError)>,
    refetched: &mut Vec<i64>,
) -> Result<bool, ReadError> {
    #[cfg(test)]
    tests::CHECKS.with(|n| n.set(n.get() + 1));
    let rank = |p: ProviderId| members.iter().position(|m| m.provider == p);
    let fetches = |p: ProviderId| rank(p).is_some_and(|i| members[i].fetches);
    let floor = |p: ProviderId| rank(p).map_or(i64::MIN, |i| members[i].floor);
    let asks = |p: ProviderId, span| rank(p).is_some_and(|i| held.asks(&members[i], span));
    let refusal = |p: ProviderId, refused: &[(ProviderId, ReadError)]| {
        (refused.iter()).find_map(|(r, e)| (*r == p).then(|| e.clone()))
    };
    let base = Interval::of_item(held.timeframe, held.symbol)
        .timeframe()
        .seconds();
    let (g, policy, symbol) = (held.g, held.policy, held.symbol);
    let ((early, early_run), (late, late_run), at) = (join.early, join.late, join.at);
    let nearest = |side: ProviderId, after: bool| -> Result<Option<(i64, i64)>, ReadError> {
        let bars = held.window(side, at, after)?;
        Ok(bars
            .first()
            .zip(bars.last())
            .map(|(first, last)| (first.time, last.time + base)))
    };
    let (Some(early_window), Some(late_window)) = (nearest(early, false)?, nearest(late, true)?)
    else {
        return Ok(true);
    };
    let ((high, high_window), (low, low_window)) = if rank(early) <= rank(late) {
        ((early, early_window), (late, late_window))
    } else {
        ((late, late_window), (early, early_window))
    };
    // Before its floor a side answers empty, which would read as its newest
    // fetch and make the other side look stale.
    let can_fetch =
        |side: ProviderId, window: (i64, i64)| asks(side, window) && floor(side) <= window.0;
    let reaches = |side: ProviderId, window: (i64, i64)| -> Result<bool, ReadError> {
        Ok(can_fetch(side, window) || !held.rows(side, window)?.is_empty())
    };
    let window = if reaches(low, high_window)? {
        high_window
    } else if reaches(high, low_window)? {
        low_window
    } else {
        high_window
    };
    let sides = [high, low].into_iter().filter(|&side| {
        can_fetch(side, window) && refusal(side, refused).is_none() && !held.holds(side, window)
    });
    let windows =
        sides.map(|side| async move { (side, window_fetch(plane, held, side, window).await) });
    for (side, got) in futures_util::future::join_all(windows.collect::<Vec<_>>()).await {
        if let Some(e) = refused_by(got) {
            refused.push((side, e));
        }
    }
    let (high_rows, low_rows) = (held.rows(high, window)?, held.rows(low, window)?);
    let by_volume = held.symbol.class() != Some(InstrumentClass::Index);
    let Err(why) = seam(&high_rows, &low_rows, by_volume) else {
        return Ok(true);
    };
    let shared = (high_rows.iter())
        .any(|bar| (low_rows.binary_search_by_key(&bar.time, |low| low.time)).is_ok());
    // A delayed side answers without the better side's newest bars, which says
    // nothing of where they overlap: the better side fetches the other window,
    // and the read is made again over a join that has one to judge. A side
    // that refused stays its refusal, below.
    if !shared
        && window == high_window
        && can_fetch(high, low_window)
        && refusal(high, refused).is_none()
        && refusal(low, refused).is_none()
        && !held.holds(high, low_window)
        && !refetched.contains(&at)
    {
        refetched.push(at);
        match refused_by(window_fetch(plane, held, high, low_window).await) {
            Some(e) => refused.push((high, e)),
            None => return Ok(false),
        }
    }
    if !shared
        && let Some(e) = [high, low]
            .into_iter()
            .filter(|side| !held.holds(*side, window))
            .find_map(|side| refusal(side, refused))
    {
        return Err(e);
    }
    let run = |side: ProviderId| if side == early { early_run } else { late_run };
    for (side, other) in [(high, low), (low, high)] {
        let (mine, theirs) = (
            held.fetched_at(side, window),
            held.fetched_at(other, window),
        );
        let stale = (mine.iter().max().zip(theirs.iter().min()))
            .is_some_and(|(newest, oldest)| newest < oldest);
        if stale && fetches(side) && refusal(side, refused).is_none() && !refetched.contains(&at) {
            refetched.push(at);
            let (from, to) = (run(side).0.max(span.0), run(side).1.min(span.1));
            let whole = if from < to {
                (from.min(window.0), to.max(window.1))
            } else {
                window
            };
            let whole = (whole.0.max(floor(side)), whole.1);
            let got = fetch(
                plane,
                held.store,
                g,
                policy,
                symbol,
                held.member(side),
                whole,
                true,
            )
            .await;
            return match refused_by(got) {
                Some(e) => Err(e),
                None => Ok(false),
            };
        }
    }
    Err(ReadError::Seam {
        providers: vec![high, low],
        at,
        reason: format!(
            "{} and {} disagree where they join at {at}: {why}; ask again from {at}",
            high.wire(),
            low.wire()
        ),
    })
}

/// A join's [`check`] as what it judged: the read's members and each side's
/// fetches reaching the join's windows. A join passed and unchanged since is
/// not checked again; a write to either side is a fetch there.
#[derive(PartialEq)]
struct Passed {
    members: Vec<Member>,
    fetches: [Vec<(i64, i64, i64, usize)>; 2],
}

/// Where a join's last pass is held: its store root, sides' series ids, the
/// read's session (no part of an id) and the join's instant.
type JoinKey = (std::path::PathBuf, [String; 2], EquitySession, i64);

/// Each join passed, process-wide like the store's locks.
static PASSED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<JoinKey, Passed>>> =
    std::sync::LazyLock::new(Default::default);

impl Passed {
    fn of(held: &Held, members: &[Member], join: &Join) -> (JoinKey, Self) {
        let windows = (join.at - WINDOW_REACH, join.at + WINDOW_REACH);
        let side = |p: ProviderId| {
            let fetches = (held.series(p).iter())
                .flat_map(|series| series.fetches().to_vec())
                .filter(|f| f.from < windows.1 && windows.0 < f.to)
                .map(|f| (f.at_utc, f.from, f.to, f.rows))
                .collect();
            (member_series(held.g, held.symbol, held.member(p)), fetches)
        };
        let ((early, early_fetches), (late, late_fetches)) =
            (side(join.early.0), side(join.late.0));
        // A depth's floor moves with the clock; a window it passes is held.
        let members = (members.iter())
            .map(|m| Member { floor: 0, ..*m })
            .collect();
        (
            (
                held.store.root.clone(),
                [early, late],
                held.session(),
                join.at,
            ),
            Self {
                members,
                fetches: [early_fetches, late_fetches],
            },
        )
    }
}

/// Whether `join` passed its [`check`] as it stands now.
fn passed(held: &Held, members: &[Member], join: &Join) -> bool {
    let (key, judged) = Passed::of(held, members, join);
    lock(&PASSED).get(&key) == Some(&judged)
}

/// Whether `low` agrees with `high` at the bar times both hold, zero-volume
/// bars skipped when `by_volume` (an index has none, so every bar votes): the
/// median of each bar's largest open, high, low or close difference relative
/// to `high`'s is at most [`SEAM_PRICE`]. Volume is each vendor's own and is
/// not compared.
///
/// # Errors
/// Why it does not, in words; no shared bar is a rejection.
fn seam(high: &[OHLCV], low: &[OHLCV], by_volume: bool) -> Result<(), String> {
    let f = |d: Decimal| d.to_f64().unwrap_or(f64::NAN);
    let mut prices = Vec::new();
    for h in high {
        let Ok(at) = low.binary_search_by_key(&h.time, |bar| bar.time) else {
            continue;
        };
        let l = &low[at];
        if by_volume && (h.volume.is_zero() || l.volume.is_zero()) {
            continue;
        }
        let pairs = [
            (h.open, l.open),
            (h.high, l.high),
            (h.low, l.low),
            (h.close, l.close),
        ];
        let differ = pairs
            .iter()
            .map(|&(h, l)| ((f(l) - f(h)) / f(h)).abs())
            .fold(0.0, f64::max);
        prices.push(differ);
    }
    let Some(price) = median(&mut prices) else {
        return Err("no bar both hold".into());
    };
    if price > SEAM_PRICE {
        return Err(format!(
            "their median bar differs by {:.3}% in price",
            price * 100.0
        ));
    }
    Ok(())
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        f64::midpoint(values[mid - 1], values[mid])
    } else {
        values[mid]
    })
}

/// `runs`, one composed read's runs serving rows in order, as one part: its
/// rows in turn, a segment per provider's stretch of runs (the last run's
/// cut where its rows end when `clamped`), off the newest run's provider and
/// series (no `dataset_id` where several providers serve it), an equity's
/// on the read's `basis`, which every member's equals; `filled` its source
/// and cost.
fn composed(
    symbol: &Subject,
    runs: Vec<Run>,
    clamped: bool,
    filled: &Filled,
    basis: Option<Adjustment>,
) -> Part {
    let mut segments: Vec<Segment> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let to = if clamped && i + 1 == runs.len() {
            run.part.through_utc.unwrap_or(run.span.1)
        } else {
            run.span.1
        };
        match segments.last_mut() {
            Some(last) if last.provider == run.provider => last.to_utc = to,
            _ => segments.push(Segment {
                provider: run.provider,
                from_utc: run.span.0,
                to_utc: to,
            }),
        }
    }
    let batches: Vec<&arrow::array::RecordBatch> = runs
        .iter()
        .filter_map(|run| run.part.rows.batch())
        .collect();
    let mut schema = batches
        .last()
        .map_or_else(taji_brokerage::read::bars_schema, |b| b.schema());
    let mut metadata = schema.metadata().clone();
    if segments.len() > 1 {
        // A dataset id names one series; this part reads several.
        metadata.remove(taji_brokerage::read::meta::DATASET_ID);
    }
    if let Some(basis) = basis {
        metadata.insert(
            taji_brokerage::read::meta::ADJUSTMENT,
            taji_brokerage::adjustment_word(basis),
        );
    }
    schema = std::sync::Arc::new(schema.as_ref().clone().with_metadata(metadata));
    let gaps = (batches.iter())
        .flat_map(|batch| super::read::stated_gaps(batch))
        .collect();
    let batch = arrow::compute::concat_batches(&schema, batches).expect("one product's schema");
    let batch = super::read::with_gaps(batch, gaps);
    let last = runs.last().map(|run| &run.part);
    Part {
        tried: Vec::new(),
        symbol: Some(symbol.clone()),
        class: symbol.class(),
        provider: segments.last().map(|s| s.provider),
        source: if filled.fetched {
            Source::Vendor
        } else {
            Source::Store
        },
        fetched_at_utc: runs.iter().filter_map(|run| run.part.fetched_at_utc).max(),
        through_utc: last.and_then(|part| part.through_utc),
        count: batch.num_rows(),
        clamped,
        rows: Rows::Batch(batch),
        error: None,
        cost_usd: filled.cost_usd,
        segments,
    }
}

/// The basis an equity bars read is on: the asked, else the pin's.
#[must_use]
pub(super) fn basis(g: &Get, policy: &Policy) -> Adjustment {
    g.adjustment
        .unwrap_or_else(|| products::basis(policy.provider))
}

/// The basis `provider`'s series of `symbol` is read on: an equity's the
/// read's one, any other's its own ([`source::bars_basis`]).
#[must_use]
pub(super) fn series_basis(
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    provider: ProviderId,
) -> Adjustment {
    let own = if symbol.class() == Some(InstrumentClass::Equity) {
        policy.provider
    } else {
        Some(provider)
    };
    source::bars_basis(g.adjustment, symbol.class(), own)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use taji_plugin::vendor::VendorError;

    use taji_brokerage::data_request::{Access, Depth, ProviderCap};
    use taji_brokerage::traits::HistoricalData;
    use taji_brokerage::{Answer, BrokerageError, DataProduct, EquitySession, Miss};
    use taji_types::Adjustment;

    use super::super::grants::ClassGrant;
    use super::super::series::{SeriesAsk, SeriesEvent};
    use super::super::store::{Fetch, Series};
    use super::super::tests::store;
    use super::super::{Hub, lock};
    use super::*;

    thread_local! {
        /// Every [`check`] begun on this thread.
        pub(super) static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// 09:30 ET Monday 2026-09-14, the first of five regular sessions.
    const OPEN: i64 = 1_789_392_600;
    const SESSION: i64 = 390 * 60;
    /// A clock where Robinhood's 41-day and Schwab's 48-day minute floors
    /// straddle the fixture's days: the first past day 2, the second before day 0.
    const LATER: i64 = OPEN + 45 * DAY;

    fn day(n: i64) -> i64 {
        OPEN + n * DAY
    }

    fn minutes(days: std::ops::Range<i64>) -> Vec<i64> {
        days.flat_map(|n| (day(n)..day(n) + SESSION).step_by(60))
            .collect()
    }

    fn bar(time: i64, price: i64) -> OHLCV {
        let px = Decimal::from(price);
        OHLCV {
            time,
            open: px,
            high: px,
            low: px,
            close: px,
            volume: Decimal::from(1_000),
            vwap: None,
            ..OHLCV::default()
        }
    }

    type Fut<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

    /// A vendor's regular-session minutes at one price; each window it was
    /// asked kept; every read rate limited while `limited` holds, refused
    /// while `broken` does, answered `delay` late, and never while `held` does.
    struct Tape {
        bars: BTreeMap<i64, OHLCV>,
        asked: Mutex<Vec<(i64, i64)>>,
        limited: AtomicBool,
        broken: AtomicBool,
        delay: Mutex<Option<Duration>>,
        held: AtomicBool,
        sessions: Mutex<Vec<EquitySession>>,
    }

    impl Tape {
        fn of(times: &[i64], price: i64) -> Arc<Self> {
            Self::holding(times.iter().map(|&t| bar(t, price)))
        }

        fn holding(bars: impl IntoIterator<Item = OHLCV>) -> Arc<Self> {
            Arc::new(Self {
                bars: bars.into_iter().map(|bar| (bar.time, bar)).collect(),
                asked: Mutex::new(Vec::new()),
                limited: AtomicBool::new(false),
                broken: AtomicBool::new(false),
                delay: Mutex::new(None),
                held: AtomicBool::new(false),
                sessions: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> Vec<(i64, i64)> {
            lock(&self.asked).clone()
        }

        /// The session of each window asked in one.
        fn sessions(&self) -> Vec<EquitySession> {
            lock(&self.sessions).clone()
        }
    }

    impl HistoricalData for Tape {
        fn get_bars(&self, _: &Subject, _: Timeframe, start: i64, end: i64) -> Fut<'_, Vec<OHLCV>> {
            lock(&self.asked).push((start, end));
            if self.limited.load(Ordering::Relaxed) {
                return Box::pin(async { Err(BrokerageError::RateLimited { retry_after_ms: 1 }) });
            }
            if self.broken.load(Ordering::Relaxed) {
                return Box::pin(async { Err(BrokerageError::Provider("refused".into())) });
            }
            let bars = self.bars.range(start..end).map(|(_, bar)| *bar).collect();
            let (delay, held) = (*lock(&self.delay), self.held.load(Ordering::Relaxed));
            Box::pin(async move {
                if held {
                    std::future::pending::<()>().await;
                }
                if let Some(delay) = delay {
                    tokio::time::sleep(delay).await;
                }
                Ok(bars)
            })
        }

        fn get_bars_adjusted(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: Adjustment,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }

        fn get_bars_session(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: Adjustment,
            session: EquitySession,
        ) -> Fut<'_, Vec<OHLCV>> {
            lock(&self.sessions).push(session);
            self.get_bars(item, timeframe, start, end)
        }
    }

    /// A hub linking TradeStation and Alpaca off `ts` and `alpaca`, its store.
    fn rig(ts: &Arc<Tape>, alpaca: &Arc<Tape>) -> (Arc<Hub>, tempfile::TempDir) {
        let (tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_tradestation::provider(), ts.clone());
        hub.seat(taji_alpaca::provider(), alpaca.clone());
        *lock(&hub.wanted) = vec![taji_tradestation::provider(), taji_alpaca::provider()];
        (hub, tmp)
    }

    /// `provider`'s equity grant refused.
    fn refused(hub: &Hub, provider: ProviderId) {
        hub.seat_grants(
            provider,
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(ClassGrant {
                    access: Some(Access::Refused),
                    ..ClassGrant::default()
                }),
            )]),
        );
    }

    /// TradeStation's days 0 and 1 at 100, fetched day 4, and Alpaca's days 1
    /// and 2 at 200, fetched day 3: their join at day 1's close disagrees,
    /// Alpaca's side the stale one.
    fn restated(hub: &Hub) {
        stored(
            hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        stored(hub, taji_alpaca::provider(), &minutes(1..3), 200, day(3));
    }

    /// `provider`'s minutes at `times` and `price` stored as one fetch at
    /// `fetched_at`.
    fn stored(hub: &Hub, provider: ProviderId, times: &[i64], price: i64, fetched_at: i64) {
        let span = (times[0], times[times.len() - 1] + 60);
        stored_over(hub, provider, times, price, fetched_at, span);
    }

    /// [`stored`], the fetch over `span`.
    fn stored_over(
        hub: &Hub,
        provider: ProviderId,
        times: &[i64],
        price: i64,
        fetched_at: i64,
        span: (i64, i64),
    ) {
        stored_on(
            hub,
            provider,
            times,
            price,
            fetched_at,
            span,
            Adjustment::SplitSpinoff,
            EquitySession::Regular,
        );
    }

    /// [`stored_over`] on `basis`, in `session`.
    #[allow(clippy::too_many_arguments)]
    fn stored_on(
        hub: &Hub,
        provider: ProviderId,
        times: &[i64],
        price: i64,
        fetched_at: i64,
        span: (i64, i64),
        basis: Adjustment,
        session: EquitySession,
    ) {
        let aapl = ("AAPL", InstrumentClass::Equity);
        stored_item(
            hub, aapl, provider, times, price, fetched_at, span, basis, session,
        );
    }

    /// [`stored_on`] for the `class` item `symbol`.
    #[allow(clippy::too_many_arguments)]
    fn stored_item(
        hub: &Hub,
        (symbol, class): (&str, InstrumentClass),
        provider: ProviderId,
        times: &[i64],
        price: i64,
        fetched_at: i64,
        span: (i64, i64),
        basis: Adjustment,
        session: EquitySession,
    ) {
        let bars: Vec<OHLCV> = times.iter().map(|&t| bar(t, price)).collect();
        let series = Series {
            symbol: symbol.into(),
            class,
            interval: Interval::OneMinute,
            adjustment: basis,
            provider,
            session,
        };
        let fetch = Fetch {
            at_utc: fetched_at,
            from: span.0,
            to: span.1,
            rows: bars.len(),
            cost_usd: Decimal::ZERO,
        };
        hub.store
            .seed(&series, &bars, span, false, fetch, None, None)
            .expect("stored");
    }

    /// [`stored`] at `interval`'s tier, folded and held through `to`'s bucket.
    fn stored_tier(hub: &Hub, provider: ProviderId, interval: Interval, times: &[i64], to: i64) {
        let minutes: Vec<OHLCV> = times.iter().map(|&t| bar(t, 100)).collect();
        let on = ("AAPL", InstrumentClass::Equity, EquitySession::Regular);
        let to = super::super::tier_floor(on, interval, to);
        let bars: Vec<OHLCV> = super::super::aggregate_session(
            &minutes,
            interval.timeframe(),
            "AAPL",
            InstrumentClass::Equity,
            EquitySession::Regular,
        )
        .into_iter()
        .filter(|bar| bar.time < to)
        .collect();
        let series = Series {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            interval,
            adjustment: Adjustment::SplitSpinoff,
            provider,
            session: EquitySession::Regular,
        };
        let fetch = Fetch {
            at_utc: day(3),
            from: times[0],
            to,
            rows: bars.len(),
            cost_usd: Decimal::ZERO,
        };
        hub.store
            .seed(&series, &bars, (times[0], to), false, fetch, None, None)
            .expect("stored");
    }

    fn ask(from: i64, to: i64, limit: Option<usize>) -> Get {
        Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(from),
            limit,
            ..Get::new(
                DataProduct::Bars,
                vec!["equity:AAPL".parse().expect("an item")],
                to,
            )
        }
    }

    /// [`read_at`] now, its writes landed: a read after it reuses them.
    async fn read(hub: &Hub, g: &Get) -> Result<Part, ReadError> {
        let part = read_at(hub, g, taji_types::clock::now().as_second()).await;
        hub.store.settled().expect("landed");
        part
    }

    async fn read_at(hub: &Hub, g: &Get, now: i64) -> Result<Part, ReadError> {
        let answer: Result<Answer, Miss> = hub.get(g, &Policy::default(), now).await?;
        super::super::sole_part(Ok(answer.expect("rows, no miss")))
    }

    fn times(part: &Part) -> Vec<i64> {
        part.rows
            .batch()
            .map(taji_brokerage::read::ohlcv)
            .unwrap_or_default()
            .iter()
            .map(|bar| bar.time)
            .collect()
    }

    fn segment(provider: ProviderId, from_utc: i64, to_utc: i64) -> Segment {
        Segment {
            provider,
            from_utc,
            to_utc,
        }
    }

    /// TradeStation, ranked first, rate limited: Alpaca fills the read.
    #[tokio::test]
    async fn a_rate_limited_member_spills_to_the_next() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        ts.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let part = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect("Alpaca's");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [segment(taji_alpaca::provider(), day(0), day(2) + SESSION)]
        );
        assert_eq!(ts.asked().len(), 1, "asked once, then passed over");
        assert!(!alpaca.asked().is_empty());
    }

    /// TradeStation, ranked first, silent while day 1 is read: Alpaca wins it
    /// at the first page. Days 0 and 2 come off TradeStation. A read across
    /// the three asks TradeStation for day 1 before checking a join and answers
    /// off it alone, Alpaca asked nothing; the next read asks nobody.
    async fn a_hedge_won_span_returns_to_the_best_member(alpaca_limited: bool) {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        timed(&hub, &ask(day(0), day(1), None)).await;
        ts.held.store(true, Ordering::Relaxed);
        let (part, took) = timed(&hub, &ask(day(1), day(1) + SESSION, None)).await;
        assert_eq!(took, Duration::from_secs(5));
        assert_eq!(
            part.segments,
            [segment(taji_alpaca::provider(), day(1), day(1) + SESSION)]
        );
        ts.held.store(false, Ordering::Relaxed);
        timed(&hub, &ask(day(1) + SESSION, day(2) + SESSION, None)).await;
        alpaca.limited.store(alpaca_limited, Ordering::Relaxed);
        let asked = (ts.asked().len(), alpaca.asked().len());
        let g = ask(day(0), day(2) + SESSION, None);
        let (part, _) = timed(&hub, &g).await;
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [segment(
                taji_tradestation::provider(),
                day(0),
                day(2) + SESSION
            )]
        );
        assert_eq!(part.source, Source::Vendor);
        assert_eq!(
            (ts.asked().len(), alpaca.asked().len()),
            (asked.0 + 1, asked.1)
        );
        timed(&hub, &g).await;
        assert_eq!(
            (ts.asked().len(), alpaca.asked().len()),
            (asked.0 + 1, asked.1),
            "a second read asks nobody"
        );
    }

    /// TradeStation, ranked first, silent from the read of day 1 on: Alpaca
    /// wins it at the first page, and each of three reads across days 0 and 1
    /// then answers off the held rows at once, TradeStation asked nothing
    /// more while it stays silent.
    #[tokio::test(start_paused = true)]
    async fn reads_over_a_hedged_span_wait_on_no_silent_member() {
        let (ts, alpaca) = (Tape::of(&minutes(0..2), 100), Tape::of(&minutes(0..2), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        timed(&hub, &ask(day(0), day(1), None)).await;
        ts.held.store(true, Ordering::Relaxed);
        let (_, took) = timed(&hub, &ask(day(1), day(1) + SESSION, None)).await;
        assert_eq!(took, Duration::from_secs(5));
        let asked = ts.asked().len();
        for _ in 0..3 {
            let (part, took) = timed(&hub, &ask(day(0), day(1) + SESSION, None)).await;
            assert_eq!(times(&part), minutes(0..2));
            assert!(took < Duration::from_secs(1), "{took:?}");
        }
        assert_eq!(ts.asked().len(), asked, "{:?}", ts.asked());
    }

    /// TradeStation, ranked first, holding the first week and silent from
    /// the start: a series' first paint over three weeks of sessions, past
    /// TradeStation's 5,000-bar first request so read in chunks at once and
    /// then whole across the join, waits one first page in all. Schwab is the
    /// member beside it: its bars reach the hub's now, as Alpaca's do not.
    #[tokio::test(start_paused = true)]
    async fn a_first_paint_waits_one_first_page_on_a_silent_member() {
        let held: Vec<i64> = (0..19)
            .filter(|n| n % 7 < 5)
            .flat_map(|n| minutes(n..n + 1))
            .collect();
        let (ts, schwab) = (Tape::of(&held, 100), Tape::of(&held, 100));
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_tradestation::provider(), ts.clone());
        hub.seat(taji_schwab::provider(), schwab.clone());
        *lock(&hub.wanted) = vec![taji_tradestation::provider(), taji_schwab::provider()];
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..5),
            100,
            day(5),
        );
        ts.held.store(true, Ordering::Relaxed);
        hub.clock_at(day(18) + SESSION);
        let start = tokio::time::Instant::now();
        let mut series = series_from(&hub, day(0));
        let SeriesEvent::History { bars, .. } = series.recv().await else {
            panic!("a history");
        };
        let took = start.elapsed();
        eprintln!(
            "first paint {took:?}: TradeStation asked {:?}, Schwab {:?}",
            ts.asked(),
            schwab.asked()
        );
        assert_eq!(bars.len(), held.len());
        assert!(took <= Duration::from_secs(5), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_hedge_won_span_returns_past_a_rate_limited_member() {
        a_hedge_won_span_returns_to_the_best_member(true).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hedge_won_span_returns_past_a_healthy_member() {
        a_hedge_won_span_returns_to_the_best_member(false).await;
    }

    /// A read of `hub` timed on the paused clock; one that never answers
    /// fails rather than hangs.
    async fn timed(hub: &Hub, g: &Get) -> (Part, Duration) {
        let start = tokio::time::Instant::now();
        let part = tokio::time::timeout(Duration::from_secs(60), read(hub, g))
            .await
            .expect("an answer")
            .expect("rows");
        (part, start.elapsed())
    }

    /// TradeStation, ranked first, answers 1 s late; both gaps around the
    /// days it holds wait that 1 s together.
    #[tokio::test(start_paused = true)]
    async fn two_gaps_fetch_at_once() {
        let (ts, alpaca) = (Tape::of(&minutes(0..5), 100), Tape::of(&minutes(0..5), 100));
        *lock(&ts.delay) = Some(Duration::from_secs(1));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(1..4),
            100,
            day(5),
        );
        let (part, took) = timed(&hub, &ask(day(0), day(4) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..5));
        assert_eq!(took, Duration::from_secs(1));
        assert_eq!(ts.asked().len(), 2);
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// TradeStation, ranked first, holds day 1 alone and answers 1 s late: the
    /// gaps either side, whose day overlaps into it meet, are one request and
    /// wait that 1 s once.
    #[tokio::test(start_paused = true)]
    async fn near_gaps_fetch_as_one() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        *lock(&ts.delay) = Some(Duration::from_secs(1));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(1..2),
            100,
            day(3),
        );
        let (part, took) = timed(&hub, &ask(day(0), day(2) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(took, Duration::from_secs(1));
        assert_eq!(ts.asked().len(), 1, "{:?}", ts.asked());
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// TradeStation never answers: at the first page Alpaca is asked and
    /// answers the gap, TradeStation asked once.
    #[tokio::test(start_paused = true)]
    async fn a_silent_member_hands_its_gap_on_at_the_first_page() {
        let (ts, alpaca) = (Tape::of(&minutes(0..1), 100), Tape::of(&minutes(0..1), 100));
        ts.held.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (part, took) = timed(&hub, &ask(day(0), day(0) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(took, Duration::from_secs(5));
        assert_eq!(
            part.segments,
            [segment(taji_alpaca::provider(), day(0), day(0) + SESSION)]
        );
        assert_eq!(ts.asked().len(), 1);
    }

    /// TradeStation answers inside the first page: Alpaca is asked nothing.
    #[tokio::test(start_paused = true)]
    async fn a_member_answering_inside_the_first_page_keeps_its_gap() {
        let (ts, alpaca) = (Tape::of(&minutes(0..1), 100), Tape::of(&minutes(0..1), 100));
        *lock(&ts.delay) = Some(Duration::from_secs(4));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (part, took) = timed(&hub, &ask(day(0), day(0) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(took, Duration::from_secs(4));
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// Alpaca, asked at the first page, refuses: TradeStation's late answer
    /// is the read's.
    #[tokio::test(start_paused = true)]
    async fn a_refused_next_member_waits_on_the_first() {
        let (ts, alpaca) = (Tape::of(&minutes(0..1), 100), Tape::of(&minutes(0..1), 100));
        *lock(&ts.delay) = Some(Duration::from_secs(8));
        alpaca.broken.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (part, took) = timed(&hub, &ask(day(0), day(0) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(took, Duration::from_secs(8));
        assert_eq!(
            part.segments,
            [segment(
                taji_tradestation::provider(),
                day(0),
                day(0) + SESSION
            )]
        );
        assert_eq!(alpaca.asked().len(), 1);
    }

    /// TradeStation, ranked first, answers empty: Alpaca is asked and its bars
    /// answer, and the next read asks neither again.
    #[tokio::test]
    async fn an_empty_answer_passes_to_the_next_member() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&minutes(0..1), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = ask(day(0), day(0) + SESSION, None);
        let part = read(&hub, &g).await.expect("Alpaca's");
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(
            part.segments,
            [segment(taji_alpaca::provider(), day(0), day(0) + SESSION)]
        );
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
        let again = read(&hub, &g).await.expect("the store's");
        assert_eq!(times(&again), minutes(0..1));
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
    }

    /// An empty answer already in the store marks its span held for its own
    /// member alone: Alpaca's stored bars answer and TradeStation is not asked
    /// again.
    #[tokio::test]
    async fn a_stored_empty_answer_hides_no_other_members_bars() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let span = (day(0), day(0) + SESSION);
        stored_over(&hub, taji_tradestation::provider(), &[], 100, day(4), span);
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 100, day(3));
        let part = read(&hub, &ask(span.0, span.1, None))
            .await
            .expect("Alpaca's");
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(
            part.segments,
            [segment(taji_alpaca::provider(), span.0, span.1)]
        );
        assert!(ts.asked().is_empty(), "{:?}", ts.asked());
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// Fetched rows over the span later overrule an empty answer of it.
    #[tokio::test]
    async fn a_later_answer_with_rows_overrules_an_empty_one() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let span = (day(0), day(0) + SESSION);
        stored_over(&hub, taji_tradestation::provider(), &[], 100, day(3), span);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(4),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 200, day(2));
        let part = read(&hub, &ask(span.0, span.1, None))
            .await
            .expect("TradeStation's");
        assert_eq!(
            part.segments,
            [segment(taji_tradestation::provider(), span.0, span.1)]
        );
    }

    /// Every member answering empty is an empty read, not a miss, each asked
    /// once; the next read asks none.
    #[tokio::test]
    async fn every_member_empty_is_an_empty_read() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = ask(day(0), day(0) + SESSION, None);
        let part = read(&hub, &g).await.expect("no miss");
        assert_eq!(part.count, 0);
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
        read(&hub, &g).await.expect("no miss");
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
    }

    /// Empty answers to now settle: past Alpaca's ceiling it can be asked
    /// nothing, so TradeStation's empty answer stands there and nothing misses.
    #[tokio::test]
    async fn an_empty_read_to_now_misses_nothing_past_a_ceiling() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let now = taji_types::clock::now().as_second();
        let now = now - now.rem_euclid(60);
        let part = read(&hub, &ask(now - 7_200, now, None))
            .await
            .expect("no miss");
        assert_eq!(part.count, 0);
    }

    /// The same at a held clock: Alpaca's ceiling on Basic stands 960 s before
    /// the hub's now, not the real one, so it is asked nothing.
    #[tokio::test]
    async fn an_empty_read_to_a_held_now_misses_nothing_past_a_ceiling() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
        hub.clock_at(day(1) + 3_600);
        let now = hub.wall();
        let part = read_at(&hub, &ask(now - 600, now, None), now)
            .await
            .expect("no miss");
        assert_eq!(part.count, 0);
        assert_eq!(alpaca.asked(), []);
    }

    /// A read its vendor rate limits whole may be asked again its wait after
    /// the hub's now, a held clock's too.
    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_read_rests_from_the_hubs_clock() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        ts.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        hub.clock_at(day(1) + 3_600);
        let now = hub.wall();
        let policy = Policy {
            provider: Some(taji_tradestation::provider()),
            ..Policy::default()
        };
        let g = ask(day(0), day(0) + SESSION, None);
        let refused = (hub.fetch(&g, &policy, &super::super::Paid::default())).await;
        let rest = match &refused {
            Err(ReadError::RateLimited { rest_after, .. }) => *rest_after,
            Ok(answer) => match answer.missing.first().map(|missing| &missing.error) {
                Some(ReadError::RateLimited { rest_after, .. }) => *rest_after,
                _ => panic!("{refused:?}"),
            },
            Err(_) => panic!("{refused:?}"),
        };
        assert_eq!(rest, Some(now + 1));
        assert_eq!(hub.until(now + 1), Duration::from_secs(1));
    }

    /// Alpaca able, TradeStation answering empty past the first page: the race
    /// waits on Alpaca's bars.
    #[tokio::test(start_paused = true)]
    async fn an_empty_first_answer_past_the_first_page_waits_on_the_next() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&minutes(0..1), 100));
        *lock(&ts.delay) = Some(Duration::from_secs(6));
        *lock(&alpaca.delay) = Some(Duration::from_secs(3));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (part, took) = timed(&hub, &ask(day(0), day(0) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(took, Duration::from_secs(8));
    }

    /// A night between Alpaca's days, fetched off TradeStation, answers empty
    /// and is no span to ask Alpaca for.
    #[tokio::test]
    async fn a_closed_night_answered_empty_passes_nothing_on() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 100, day(4));
        stored(&hub, taji_alpaca::provider(), &minutes(1..2), 100, day(4));
        let part = read(&hub, &ask(day(0), day(1) + SESSION, None))
            .await
            .expect("Alpaca's days");
        assert_eq!(times(&part), minutes(0..2));
        assert_eq!(ts.asked(), [(day(0) + SESSION, day(1))]);
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// TradeStation holds days 2 and 3 and its vendor nothing older: asked for
    /// days 0 and 1 it answers only the overlap into day 2, so Alpaca is asked.
    #[tokio::test]
    async fn an_overlap_only_answer_passes_the_span_on() {
        let (ts, alpaca) = (Tape::of(&minutes(2..4), 100), Tape::of(&minutes(0..4), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(2..4),
            100,
            day(4),
        );
        let part = read(&hub, &ask(day(0), day(3) + SESSION, None))
            .await
            .expect("both");
        assert_eq!(ts.asked(), [(day(0), day(3))]);
        assert_eq!(times(&part), minutes(0..4));
        assert_eq!(
            part.segments,
            [
                segment(taji_alpaca::provider(), day(0), day(2)),
                segment(taji_tradestation::provider(), day(2), day(3) + SESSION),
            ]
        );
    }

    /// TradeStation's answer has rows in the newer half of its gap: it keeps
    /// that half and the older half passes down.
    #[tokio::test]
    async fn a_partial_answer_keeps_its_rows_and_passes_the_rest_on() {
        let (ts, alpaca) = (Tape::of(&minutes(1..4), 100), Tape::of(&minutes(0..2), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(2..4),
            100,
            day(4),
        );
        let part = read(&hub, &ask(day(0), day(3) + SESSION, None))
            .await
            .expect("both");
        assert_eq!(times(&part), minutes(0..4));
        assert_eq!(
            part.segments,
            [
                segment(taji_alpaca::provider(), day(0), day(1)),
                segment(taji_tradestation::provider(), day(1), day(3) + SESSION),
            ]
        );
    }

    /// TradeStation's crypto answer cut at its row count holds only its
    /// newer days: the older span passes to Alpaca, which also fetches the
    /// join's window once, and a repeat read asks neither.
    #[tokio::test]
    async fn a_cut_crypto_answer_passes_its_older_span_to_the_next_member() {
        let all: Vec<i64> = (day(0)..day(4)).step_by(60).collect();
        let cut: Vec<i64> = (day(2)..day(4)).step_by(60).collect();
        let (ts, alpaca) = (Tape::of(&cut, 100), Tape::of(&all, 100));
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_tradestation::provider(), ts.clone());
        hub.seat(taji_alpaca::provider(), alpaca.clone());
        *lock(&hub.wanted) = vec![taji_tradestation::provider(), taji_alpaca::provider()];
        let g = ask_item("crypto:BTC/USD", day(0), day(4));
        let part = read(&hub, &g).await.expect("both");
        assert_eq!(times(&part), all);
        assert_eq!(
            part.segments,
            [
                segment(taji_alpaca::provider(), day(0), day(2)),
                segment(taji_tradestation::provider(), day(2), day(4)),
            ]
        );
        assert_eq!(ts.asked().len(), 1, "{:?}", ts.asked());
        let asks = alpaca.asked();
        assert_eq!(asks.len(), 2, "{asks:?}");
        assert_eq!(asks[0], (day(0), day(2)));
        assert!(asks[1].0 < day(2) && day(2) < asks[1].1, "{asks:?}");
        assert_eq!(times(&read(&hub, &g).await.expect("the store's")), all);
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 2));
    }

    /// A thin name's first quiet minutes pass down once; the next read asks
    /// neither member again.
    #[tokio::test]
    async fn quiet_minutes_pass_down_once_then_are_settled() {
        let traded = &minutes(0..1)[60..];
        let (ts, alpaca) = (Tape::of(traded, 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = ask(day(0), day(0) + SESSION, None);
        let part = read(&hub, &g).await.expect("TradeStation's");
        assert_eq!(times(&part), traded);
        assert_eq!(ts.asked(), [(day(0), day(0) + SESSION)]);
        assert_eq!(alpaca.asked(), [(day(0), day(0) + 3_600)]);
        for _ in 0..2 {
            assert_eq!(times(&read(&hub, &g).await.expect("the store's")), traded);
        }
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
    }

    /// A closed market's tip adds no vendor call: the fetch past the held
    /// close answers its overlap, so the next member is asked nothing.
    #[tokio::test]
    async fn a_tip_past_the_close_asks_the_next_member_nothing() {
        let (ts, alpaca) = (Tape::of(&minutes(0..1), 100), Tape::of(&minutes(0..1), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(4),
        );
        let part = read(&hub, &ask(day(0), day(0) + SESSION + 3_600, None))
            .await
            .expect("TradeStation's");
        assert_eq!(times(&part), minutes(0..1));
        assert_eq!(ts.asked().len(), 1);
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
    }

    /// Alpaca's plan refuses equities, but the minutes it holds answer
    /// where TradeStation, ranked first, holds none; TradeStation fills only
    /// the day nothing holds, and Alpaca is asked nothing.
    #[tokio::test]
    async fn a_refused_members_rows_answer() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&minutes(0..4), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        refused(&hub, taji_alpaca::provider());
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(1..3),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(2..4), 100, day(4));
        let part = read(&hub, &ask(day(0), day(3) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(times(&part), minutes(0..4));
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(2) + SESSION),
                segment(taji_alpaca::provider(), day(2) + SESSION, day(3) + SESSION),
            ]
        );
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
        assert!(
            ts.asked().iter().all(|&(from, _)| from < day(1)),
            "{:?}",
            ts.asked()
        );
    }

    /// Alpaca's minutes are twice TradeStation's at their join: the side
    /// fetched first is fetched again once, its whole run with the window,
    /// then the read refuses `seam`.
    #[tokio::test]
    async fn a_restated_side_is_refilled_once_then_refuses() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&minutes(0..4), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let refused = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect_err("the seam refuses");
        let ReadError::Seam { providers, at, .. } = &refused else {
            panic!("{refused:?}");
        };
        assert_eq!(
            providers,
            &[taji_tradestation::provider(), taji_alpaca::provider()]
        );
        assert_eq!(*at, day(1) + SESSION);
        assert_eq!(
            alpaca.asked(),
            [(day(1), day(2) + SESSION)],
            "refilled once"
        );
        assert!(ts.asked().is_empty(), "{:?}", ts.asked());
    }

    /// A `24h` join at 22:00 ET is checked over the 24h day it falls in,
    /// from 20:00 ET: TradeStation's stored `24h` minutes, ranked over
    /// Alpaca's, disagree only before 20:00, in the day before, so the join
    /// passes where the New York calendar day refuses it.
    #[tokio::test]
    async fn a_24h_join_after_20_et_is_checked_over_its_24h_day() {
        // Tuesday 2026-09-15 04:00, 20:00 and 22:00 ET; Wednesday 20:00 ET.
        let (four, eight, ten) = (day(1) - 19_800, day(1) + 37_800, day(1) + 45_000);
        let close = day(2) + 37_800;
        let span = |from: i64, to: i64| (from..to).step_by(60).collect::<Vec<i64>>();
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&span(four, close), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let h24 = |provider, times: &[i64], price, over| {
            stored_on(
                &hub,
                provider,
                times,
                price,
                day(3),
                over,
                Adjustment::SplitSpinoff,
                EquitySession::H24,
            );
        };
        h24(
            taji_tradestation::provider(),
            &span(four, eight),
            200,
            (four, eight),
        );
        h24(
            taji_tradestation::provider(),
            &span(eight, ten),
            100,
            (eight, ten),
        );
        h24(
            taji_alpaca::provider(),
            &span(ten, close),
            100,
            (ten, close),
        );
        let g = Get {
            session: Some(EquitySession::H24),
            ..ask(four, close, None)
        };
        let part = read(&hub, &g).await.expect("the join passes");
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), four, ten),
                segment(taji_alpaca::provider(), ten, close),
            ]
        );
    }

    /// TradeStation's extended minutes and Alpaca's `24h` ones, stored at one
    /// price; Sunday 20:00, Monday 04:00 and Monday 20:00 ET.
    fn extended_and_24h(hub: &Hub) -> (i64, i64, i64) {
        let (sunday, four, eight) = (day(0) - 48_600, day(0) - 19_800, day(0) + 37_800);
        let on = |provider, (from, to): (i64, i64), session| {
            let times: Vec<i64> = (from..to).step_by(60).collect();
            let basis = Adjustment::SplitSpinoff;
            stored_on(
                hub,
                provider,
                &times,
                100,
                day(3),
                (from, to),
                basis,
                session,
            );
        };
        on(
            taji_tradestation::provider(),
            (four, eight),
            EquitySession::Extended,
        );
        on(taji_alpaca::provider(), (sunday, eight), EquitySession::H24);
        (sunday, four, eight)
    }

    fn in_session(session: EquitySession, from: i64, to: i64) -> Get {
        Get {
            session: Some(session),
            ..ask(from, to, None)
        }
    }

    /// TradeStation, ranked first and serving no night, answers its minutes
    /// in every view; Alpaca only the night a `24h` chart adds.
    #[tokio::test]
    async fn a_minute_is_one_vendors_in_every_view() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (sunday, four, eight) = extended_and_24h(&hub);
        let segments = async |session, from, to| {
            let part = read(&hub, &in_session(session, from, to)).await;
            part.expect("answered").segments
        };
        let (tradestation, alpaca) = (taji_tradestation::provider(), taji_alpaca::provider());
        assert_eq!(
            segments(EquitySession::Regular, day(0), day(0) + SESSION).await,
            [segment(tradestation, day(0), day(0) + SESSION)]
        );
        assert_eq!(
            segments(EquitySession::Extended, four, eight).await,
            [segment(tradestation, four, eight)]
        );
        assert_eq!(
            segments(EquitySession::H24, sunday, eight).await,
            [
                segment(alpaca, sunday, four),
                segment(tradestation, four, eight)
            ]
        );
    }

    /// A `24h` read of three days, nothing stored: TradeStation, serving no
    /// night, is asked once in its extended session, never a night; Alpaca
    /// the nights as one request.
    #[tokio::test]
    async fn a_24h_read_asks_a_vendor_with_no_night_only_its_sessions() {
        let extended = (0..3)
            .flat_map(|n| (day(n) - 19_800..day(n) + 37_800).step_by(60))
            .collect::<Vec<i64>>();
        let (sunday, wednesday) = (day(0) - 48_600, day(2) + 37_800);
        let every: Vec<i64> = (sunday..wednesday).step_by(60).collect();
        let (ts, alpaca) = (Tape::of(&extended, 100), Tape::of(&every, 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = in_session(EquitySession::H24, sunday, wednesday);
        let part = read(&hub, &g).await.expect("answered");
        assert_eq!(times(&part), every);
        let [a, t] = [taji_alpaca::provider(), taji_tradestation::provider()];
        assert_eq!(
            (part.segments.iter())
                .map(|s| s.provider)
                .collect::<Vec<_>>(),
            [a, t, a, t, a, t]
        );
        assert_eq!(ts.asked().len(), 1, "{:?}", ts.asked());
        assert_eq!(ts.sessions(), [EquitySession::Extended]);
        assert!(
            (alpaca.sessions().iter()).all(|&s| s == EquitySession::H24),
            "{:?}",
            alpaca.sessions()
        );
        assert!(alpaca.asked().len() <= 2, "{:?}", alpaca.asked());
    }

    /// A hub linking Alpaca alone off `alpaca`, its extended Monday held at
    /// `price` as one fetch on Monday evening; Monday 04:00 and 20:00 ET.
    fn alone(alpaca: &Arc<Tape>, price: i64) -> (Arc<Hub>, tempfile::TempDir, (i64, i64)) {
        let (tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_alpaca::provider(), alpaca.clone());
        *lock(&hub.wanted) = vec![taji_alpaca::provider()];
        let (four, eight) = (day(0) - 19_800, day(0) + 37_800);
        let extended: Vec<i64> = (four..eight).step_by(60).collect();
        stored_on(
            &hub,
            taji_alpaca::provider(),
            &extended,
            price,
            eight,
            (four, eight),
            Adjustment::SplitSpinoff,
            EquitySession::Extended,
        );
        (hub, tmp, (four, eight))
    }

    /// Alpaca alone linked, its extended Monday held: a `24h` read of the day
    /// asks it, in `24h`, the night and the window's first hour (a settle),
    /// and answers every minute.
    #[tokio::test]
    async fn a_single_vendors_extended_day_answers_its_24h_view() {
        let sunday = day(0) - 48_600;
        let alpaca = Tape::of(
            &(sunday..day(0) + 37_800).step_by(60).collect::<Vec<_>>(),
            100,
        );
        let (hub, _tmp, (four, eight)) = alone(&alpaca, 100);
        let part = read(&hub, &in_session(EquitySession::H24, sunday, eight)).await;
        let every: Vec<i64> = (sunday..eight).step_by(60).collect();
        assert_eq!(times(&part.expect("answered")), every);
        assert_eq!(alpaca.asked(), [(sunday, four + 3_600)]);
        assert_eq!(alpaca.sessions(), [EquitySession::H24]);
    }

    /// Alpaca's extended Monday held at 400, then a 4:1 split: every minute it
    /// serves since is at 100. A `24h` read from Monday re-sends the window's
    /// last hour, finds it restated, and answers on one basis.
    #[tokio::test]
    async fn a_split_between_a_window_and_its_widening_is_restated() {
        let tuesday = day(1) + 37_800;
        let every: Vec<i64> = (day(0) - 19_800..tuesday).step_by(60).collect();
        let alpaca = Tape::of(&every, 100);
        let (hub, _tmp, (four, _)) = alone(&alpaca, 400);
        let part = read(&hub, &in_session(EquitySession::H24, four, tuesday)).await;
        let part = part.expect("answered");
        assert_eq!(times(&part), every);
        let bases: BTreeSet<Decimal> = closes(&part).into_iter().collect();
        assert_eq!(bases, BTreeSet::from([Decimal::from(100)]));
    }

    /// `provider`'s `interval` bars over `[from, to)` at 100, stored in
    /// `session` as one fetch.
    fn stored_bars(
        hub: &Hub,
        provider: ProviderId,
        interval: Interval,
        (from, to): (i64, i64),
        session: EquitySession,
    ) {
        let step = usize::try_from(interval.timeframe().seconds()).expect("a step");
        let bars: Vec<OHLCV> = (from..to).step_by(step).map(|t| bar(t, 100)).collect();
        let series = Series {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            interval,
            adjustment: Adjustment::SplitSpinoff,
            provider,
            session,
        };
        let fetch = Fetch {
            at_utc: day(3),
            from,
            to,
            rows: bars.len(),
            cost_usd: Decimal::ZERO,
        };
        (hub.store)
            .seed(&series, &bars, (from, to), false, fetch, None, None)
            .expect("stored");
    }

    /// A `24h` 3h chart counts its bars from 20:00 ET over the day
    /// TradeStation holds in its extended session too: 05:00, 08:00, never
    /// its own 04:00 open's grid.
    #[tokio::test]
    async fn a_nested_session_reads_on_the_views_grid() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (sunday, four, eight) = (day(0) - 48_600, day(0) - 19_800, day(0) + 37_800);
        let [a, t] = [taji_alpaca::provider(), taji_tradestation::provider()];
        stored_bars(
            &hub,
            t,
            Interval::Hour,
            (four, eight),
            EquitySession::Extended,
        );
        stored_bars(&hub, a, Interval::Hour, (sunday, eight), EquitySession::H24);
        let g = Get {
            timeframe: Some(Timeframe::multi(3, taji_types::BaseUnit::Hour)),
            ..in_session(EquitySession::H24, sunday, eight)
        };
        let part = read(&hub, &g).await.expect("answered");
        assert_eq!(
            times(&part),
            (sunday..eight).step_by(10_800).collect::<Vec<_>>()
        );
        let five = four + 3_600;
        assert_eq!(
            part.segments,
            [segment(a, sunday, five), segment(t, five, eight)]
        );
    }

    /// The hours under a composed 2h history are each stretch's own
    /// provider's: two TradeStation lacks inside its stretch stay lacking though Alpaca
    /// holds them.
    #[tokio::test]
    async fn the_starts_under_a_composed_history_are_each_stretchs_own() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let [a, t] = [taji_alpaca::provider(), taji_tradestation::provider()];
        let session = EquitySession::Extended;
        let at = |hour: i64| day(0) - 19_800 + hour * 3_600;
        stored_bars(&hub, t, Interval::Hour, (at(0), at(4)), session);
        stored_bars(&hub, a, Interval::Hour, (at(0), at(16)), session);
        let segments = [segment(t, at(0), at(6)), segment(a, at(6), at(16))];
        let g = in_session(session, at(0), at(16));
        let got = starts(
            &hub.store,
            &g.symbols[0],
            &segments,
            (Timeframe::OneHour, Adjustment::SplitSpinoff, session),
            (at(1), at(9)),
            at(16),
        );
        assert_eq!(got, [1, 2, 3, 6, 7, 8].map(at));
    }

    /// An extended 45m chart counts from 04:00 across the regular session
    /// TradeStation holds as `regular` spans: 09:15, 10:00, never a restart
    /// at 09:30.
    #[tokio::test]
    async fn a_regular_span_reads_on_the_extended_grid() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let (four, eight) = (day(0) - 19_800, day(0) + 37_800);
        let (t, five) = (taji_tradestation::provider(), Interval::FiveMinute);
        let (open, close) = (day(0), day(0) + SESSION);
        stored_bars(&hub, t, five, (four, open), EquitySession::Extended);
        stored_bars(&hub, t, five, (open, close), EquitySession::Regular);
        stored_bars(&hub, t, five, (close, eight), EquitySession::Extended);
        let g = Get {
            timeframe: Some(Timeframe::multi(45, taji_types::BaseUnit::Minute)),
            ..in_session(EquitySession::Extended, four, eight)
        };
        let part = read(&hub, &g).await.expect("answered");
        assert_eq!(
            times(&part),
            (four..eight).step_by(2_700).collect::<Vec<_>>()
        );
        assert_eq!(part.segments, [segment(t, four, eight)]);
    }

    /// A `24h` read whose only night member is rate limited answers the days
    /// and names that limit for the nights, never a vendor with no night.
    #[tokio::test]
    async fn a_rate_limited_night_names_its_limit() {
        let (sunday, four, eight) = (day(0) - 48_600, day(0) - 19_800, day(0) + 37_800);
        let extended: Vec<i64> = (four..eight).step_by(60).collect();
        let (ts, alpaca) = (Tape::of(&extended, 100), Tape::of(&[], 100));
        alpaca.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = in_session(EquitySession::H24, sunday, eight);
        let now = taji_types::clock::now().as_second();
        let answer = (hub.get(&g, &Policy::default(), now).await)
            .expect("answered")
            .expect("the days' rows");
        let errors: Vec<&ReadError> = answer.missing.iter().map(|m| &m.error).collect();
        assert!(
            matches!(
                errors[..],
                [ReadError::RateLimited { provider, .. }] if *provider == taji_alpaca::provider()
            ),
            "{errors:?}"
        );
    }

    /// A `pre` read asks no member serving no session nested in it:
    /// TradeStation, ranked first, serves extended, not pre.
    #[tokio::test]
    async fn a_member_serving_no_nested_session_is_not_asked() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let g = in_session(EquitySession::Pre, day(0) - 19_800, day(0));
        let now = taji_types::clock::now().as_second();
        let symbol = &g.symbols[0];
        let asked: Vec<(ProviderId, bool)> = (members(
            &*hub,
            &hub.store,
            &g,
            &Policy::default(),
            symbol,
            (now, now),
        )
        .iter())
        .map(|m| (m.provider, m.fetches))
        .collect();
        assert_eq!(
            asked,
            [
                (taji_tradestation::provider(), false),
                (taji_alpaca::provider(), true)
            ]
        );
    }

    /// A bad print among agreeing bars passes, as does a twentieth of the
    /// volume; a 0.3% price mismatch does not.
    #[test]
    fn one_bad_print_and_a_thin_volume_pass_and_a_price_mismatch_fails() {
        let high: Vec<OHLCV> = (0..10).map(|i| bar(i * 60, 100)).collect();
        let mut low = high.clone();
        low[3] = bar(180, 110);
        assert_eq!(seam(&high, &low, true), Ok(()));
        let thin: Vec<OHLCV> = high
            .iter()
            .map(|bar| OHLCV {
                volume: bar.volume / Decimal::from(20),
                ..*bar
            })
            .collect();
        assert_eq!(seam(&high, &thin, true), Ok(()));
        let off: Vec<OHLCV> = high
            .iter()
            .map(|bar| OHLCV {
                open: bar.open * Decimal::new(1003, 3),
                high: bar.high * Decimal::new(1003, 3),
                low: bar.low * Decimal::new(1003, 3),
                close: bar.close * Decimal::new(1003, 3),
                ..*bar
            })
            .collect();
        assert!(seam(&high, &off, true).is_err());
        assert!(seam(&high, &[], true).is_err(), "no shared bar");
    }

    /// Zero-volume filler on a volume class votes nowhere; an index has no
    /// volume, so every shared bar votes and a price mismatch refuses.
    #[test]
    fn an_index_seam_is_checked_on_price_where_volume_is_zero() {
        let high: Vec<OHLCV> = (0..10).map(|i| bar(i * 60, 100)).collect();
        let unvolumed = |price| -> Vec<OHLCV> {
            (0..10)
                .map(|i| OHLCV {
                    volume: Decimal::ZERO,
                    ..bar(i * 60, price)
                })
                .collect()
        };
        assert_eq!(seam(&high, &unvolumed(100), false), Ok(()));
        let why = seam(&high, &unvolumed(101), false).expect_err("1% apart");
        assert!(why.contains("1.000% in price"), "{why}");
        assert_eq!(
            seam(&high, &unvolumed(101), true),
            Err("no bar both hold".into()),
            "filler does not vote"
        );
    }

    /// The second page of a read clamped inside TradeStation's run crosses
    /// its join to Alpaca's.
    #[tokio::test]
    async fn a_second_page_crosses_a_seam() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..3), 100, day(3));
        let g = ask(day(0), day(2) + SESSION, Some(500));
        let now = taji_types::clock::now().as_second();
        let first = super::super::page(&*hub, &g, &Policy::default(), now)
            .await
            .expect("a page")
            .expect("rows");
        let [part] = first.answer.parts.as_slice() else {
            panic!("{:?}", first.answer);
        };
        assert_eq!(times(part), minutes(0..3)[..500]);
        let cursor = first.cursor.expect("a cursor");
        let second = super::super::next_page(&*hub, &cursor)
            .await
            .expect("the cursor")
            .expect("a page")
            .expect("rows");
        let [part] = second.answer.parts.as_slice() else {
            panic!("{:?}", second.answer);
        };
        let all = minutes(0..3);
        assert_eq!(times(part), all[500..1000]);
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), all[500], day(1) + SESSION),
                segment(taji_alpaca::provider(), day(1) + SESSION, all[999] + 60),
            ]
        );
        assert!(
            ts.asked().is_empty() && alpaca.asked().is_empty(),
            "{:?} {:?}",
            ts.asked(),
            alpaca.asked()
        );
    }

    fn closes(part: &Part) -> Vec<Decimal> {
        (part.rows.batch().map(taji_brokerage::read::ohlcv))
            .unwrap_or_default()
            .iter()
            .map(|bar| bar.close)
            .collect()
    }

    /// Alpaca's run is twice TradeStation's, and Alpaca now sends the right
    /// bars: its whole run is fetched again, not only the window, so every
    /// bar it serves is corrected.
    #[tokio::test]
    async fn a_refetch_corrects_the_whole_stale_run() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&minutes(0..4), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let part = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect("corrected");
        assert_eq!(times(&part), minutes(0..3));
        assert!(
            closes(&part).iter().all(|c| *c == Decimal::from(100)),
            "{:?}",
            closes(&part)
        );
        assert_eq!(alpaca.asked(), [(day(1), day(2) + SESSION)]);
    }

    /// Alpaca fetched the window before TradeStation, then a later tail:
    /// the window's own fetch, not the series' newest, picks Alpaca to fetch
    /// again.
    #[tokio::test]
    async fn a_later_tail_fetch_does_not_flip_the_refetched_side() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&minutes(0..4), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        stored(&hub, taji_alpaca::provider(), &minutes(3..4), 200, day(5));
        let refused = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect_err("the seam refuses");
        assert!(matches!(refused, ReadError::Seam { .. }), "{refused:?}");
        assert_eq!(alpaca.asked(), [(day(1), day(2) + SESSION)]);
        assert!(ts.asked().is_empty(), "{:?}", ts.asked());
    }

    /// A series refused at a seam starts at it, its gaps state what the seam
    /// cut off, and a reach or a scroll back before it is refused with it.
    #[tokio::test]
    async fn a_seam_floors_the_series_scroll_back() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&minutes(0..4), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let mut series = series_from(&hub, day(0));
        let SeriesEvent::History { bars, gaps, .. } = series.recv().await else {
            panic!("a history");
        };
        let at = day(1) + SESSION;
        assert!(bars.iter().all(|bar| bar.time >= at), "{:?}", bars.first());
        assert!(gaps.contains(&(day(0), at)), "{gaps:?}");
        let older = series.reach(day(0), |_, _, _| {}).await;
        assert!(matches!(older, Err(ReadError::Seam { .. })), "{older:?}");
        assert!(
            series.extend(&[day(0)], true, |_, _, _| {}).await.is_err(),
            "refused at the seam"
        );
    }

    /// Alpaca, refused, holds from day 2; TradeStation fills before it and
    /// holds nothing of Alpaca's: the window is Alpaca's first session,
    /// fetched off TradeStation, and the one join passes.
    #[tokio::test]
    async fn a_refused_members_side_gives_the_window() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&minutes(0..4), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        refused(&hub, taji_alpaca::provider());
        stored(&hub, taji_alpaca::provider(), &minutes(2..4), 100, day(4));
        let part = read(&hub, &ask(day(0), day(3) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(times(&part), minutes(0..4));
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(2)),
                segment(taji_alpaca::provider(), day(2), day(3) + SESSION),
            ]
        );
        assert!(
            (ts.asked().iter()).any(|&(from, to)| from <= day(2) && day(2) + SESSION <= to),
            "the window fetched: {:?}",
            ts.asked()
        );
    }

    /// TradeStation's 1h tier holds to 10:30 of day 1, Alpaca's both days:
    /// the 2h bar that join falls in goes whole to Alpaca, no bar split.
    #[tokio::test]
    async fn a_join_never_splits_a_two_hour_bar() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let held: Vec<i64> = (minutes(0..1).into_iter())
            .chain((day(1)..day(1) + 78 * 60).step_by(60))
            .collect();
        let hour = Interval::Hour;
        stored_tier(
            &hub,
            taji_tradestation::provider(),
            hour,
            &held,
            day(1) + 78 * 60,
        );
        stored_tier(&hub, taji_alpaca::provider(), hour, &minutes(0..2), day(2));
        let g = Get {
            timeframe: Some(Timeframe::multi(2, taji_types::BaseUnit::Hour)),
            ..ask(day(0), day(1) + SESSION, None)
        };
        let part = read(&hub, &g).await.expect("two hours");
        let bars = (part.rows.batch().map(taji_brokerage::read::ohlcv)).unwrap_or_default();
        let starts: Vec<i64> = (0..2)
            .flat_map(|n| (0..4).map(move |h| day(n) + h * 7_200))
            .collect();
        assert_eq!(bars.iter().map(|bar| bar.time).collect::<Vec<_>>(), starts);
        assert_eq!(
            bars[4].volume,
            Decimal::from(120_000),
            "day 1's first two hours whole"
        );
        assert_eq!(part.segments[1].from_utc, day(1));
    }

    /// Each run's hours with no bar are the composed part's `gaps`, in order.
    #[tokio::test]
    async fn a_composed_hour_read_states_every_runs_gaps() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let hour = |n: i64, h: i64| (day(n) + h * 3_600, day(n) + (h + 1) * 3_600);
        let (early, late) = (hour(0, 3), hour(1, 2));
        let less = |days, (from, to): (i64, i64)| -> Vec<i64> {
            (minutes(days).into_iter())
                .filter(|t| !(from..to).contains(t))
                .collect()
        };
        let (first, both) = (less(0..1, early), less(0..2, late));
        let tier = Interval::Hour;
        stored_tier(&hub, taji_tradestation::provider(), tier, &first, day(1));
        stored_tier(&hub, taji_alpaca::provider(), tier, &both, day(2));
        let g = Get {
            timeframe: Some(Timeframe::OneHour),
            ..ask(day(0), day(1) + SESSION, None)
        };
        let part = read(&hub, &g).await.expect("two days");
        assert_eq!(part.segments.len(), 2, "{:?}", part.segments);
        let stated = super::super::stated_gaps(part.rows.batch().expect("a batch"));
        let gap = |(from, to): (i64, i64)| serde_json::json!({"from_utc": from, "to_utc": to});
        assert_eq!(stated, [gap(early), gap(late)]);
    }

    /// TradeStation, ranked first, rate limited and Alpaca refused, holding
    /// day 2 alone: the read answers Alpaca's day, the rest `missing` as
    /// TradeStation's rate limit.
    #[tokio::test]
    async fn a_rate_limited_gap_answers_what_is_held() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        ts.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        refused(&hub, taji_alpaca::provider());
        stored(&hub, taji_alpaca::provider(), &minutes(2..3), 100, day(4));
        let now = taji_types::clock::now().as_second();
        let answer = hub
            .get(
                &ask(day(0), day(2) + SESSION, None),
                &Policy::default(),
                now,
            )
            .await
            .expect("answered")
            .expect("no miss");
        let [part] = answer.parts.as_slice() else {
            panic!("{answer:?}");
        };
        assert_eq!(times(part), minutes(2..3));
        let [missing] = answer.missing.as_slice() else {
            panic!("{:?}", answer.missing);
        };
        assert!(
            matches!(
                missing.error,
                ReadError::RateLimited { provider, .. }
                    if provider == taji_tradestation::provider()
            ),
            "{:?}",
            missing.error
        );
    }

    /// Nothing linked, two stored series compose.
    #[tokio::test]
    async fn two_stored_series_compose_offline() {
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..3), 100, day(3));
        let part = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        let providers: Vec<ProviderId> = part.segments.iter().map(|s| s.provider).collect();
        assert_eq!(
            providers,
            [taji_tradestation::provider(), taji_alpaca::provider()]
        );
    }

    /// A join passed is not checked again until a write to a side: two reads
    /// check it once, a fetch of Alpaca's day 2 between them twice.
    #[tokio::test]
    async fn a_join_passed_is_checked_again_only_after_a_write() {
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let alpaca = taji_alpaca::provider();
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(3),
        );
        stored(&hub, alpaca, &minutes(1..3), 100, day(3));
        let g = ask(day(0), day(2) + SESSION, None);
        let checks = async || {
            let before = CHECKS.with(std::cell::Cell::get);
            let part = read(&hub, &g).await.expect("composed");
            assert_eq!(part.segments.len(), 2);
            CHECKS.with(std::cell::Cell::get) - before
        };
        assert_eq!((checks().await, checks().await), (1, 0));
        stored(&hub, alpaca, &minutes(2..3), 100, day(4));
        assert_eq!((checks().await, checks().await), (1, 0));
    }

    /// Alpaca's day 3, past the read, does not read: the join's window off
    /// it refuses the read, never passing the join unchecked.
    #[tokio::test]
    async fn an_unreadable_window_refuses_the_join() {
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..4), 200, day(4));
        let series = (hub.store)
            .find(
                "AAPL",
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                Some(taji_alpaca::provider()),
                EquitySession::Regular,
            )
            .expect("Alpaca's series");
        // A volume DECIMAL(38,10) holds and a `Decimal` does not.
        super::super::store::execute(
            &hub.store.root,
            &format!(
                "UPDATE bars_1m SET volume = 1e27 WHERE dataset = {} AND t = {}",
                super::super::store::layout::dataset_id(&series.id),
                day(3)
            ),
        )
        .expect("day 3 unreadable");
        let refused = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect_err("unreadable");
        assert!(
            matches!(&refused, ReadError::Vendor { reason, .. } if reason.contains("does not read")),
            "{refused:?}"
        );
    }

    /// A tail of 600 minutes that TradeStation's thinned day and Alpaca's
    /// newest, which starts inside the tail, hold too few of is read again
    /// back across both.
    #[tokio::test]
    async fn a_composed_tail_reads_back_across_both() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let thinned: Vec<i64> = (minutes(0..1).into_iter())
            .chain((day(1)..day(1) + SESSION).step_by(120))
            .collect();
        stored(&hub, taji_tradestation::provider(), &thinned, 100, day(3));
        let late: Vec<i64> = ((day(1) + 300 * 60..day(1) + SESSION).step_by(60))
            .chain(minutes(2..3))
            .collect();
        stored(&hub, taji_alpaca::provider(), &late, 100, day(3));
        let g = Get {
            timeframe: Some(Timeframe::OneMinute),
            limit: Some(600),
            ..Get::new(
                DataProduct::Bars,
                vec!["equity:AAPL".parse().expect("an item")],
                day(2) + SESSION,
            )
        };
        let part = read(&hub, &g).await.expect("a tail");
        assert_eq!(part.count, 600);
        let providers: Vec<ProviderId> = part.segments.iter().map(|s| s.provider).collect();
        assert_eq!(
            providers,
            [taji_tradestation::provider(), taji_alpaca::provider()]
        );
    }

    /// A first page inside TradeStation's run serves no join and answers;
    /// the next, crossing the restated join, refuses.
    #[tokio::test]
    async fn a_page_checks_only_its_joins() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let g = ask(day(0), day(2) + SESSION, Some(500));
        let now = taji_types::clock::now().as_second();
        let first = super::super::page(&*hub, &g, &Policy::default(), now)
            .await
            .expect("a page")
            .expect("rows");
        assert_eq!(first.answer.parts.len(), 1, "{:?}", first.answer.missing);
        let cursor = first.cursor.expect("a cursor");
        let second = super::super::next_page(&*hub, &cursor)
            .await
            .expect("the cursor")
            .expect("answered")
            .expect("no miss");
        let refused = super::super::sole_part(Ok(second.answer)).expect_err("the seam");
        assert!(matches!(refused, ReadError::Seam { .. }), "{refused:?}");
    }

    /// Alpaca's run starts at TradeStation's close, its first bar a day on:
    /// its segment starts where its run does, and a page TradeStation's rows
    /// fill whole, the rest bare, mints no cursor.
    #[tokio::test]
    async fn segments_follow_the_plans_runs() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(0..2), 100, day(3));
        let part = read(&hub, &ask(day(0), day(1) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(0) + SESSION),
                segment(taji_alpaca::provider(), day(0) + SESSION, day(1) + SESSION),
            ]
        );
        let now = taji_types::clock::now().as_second();
        let bare = ask(day(0), day(1), Some(390));
        let page = super::super::page(&*hub, &bare, &Policy::default(), now)
            .await
            .expect("a page")
            .expect("rows");
        assert_eq!(page.cursor, None, "{:?}", page.answer.parts[0].segments);
    }

    fn series_ask(from: i64) -> SeriesAsk {
        SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from,
        }
    }

    fn series_from(hub: &Arc<Hub>, from: i64) -> super::super::series::Series {
        hub.series(&series_ask(from), &Policy::default())
    }

    /// A live 2h read at 10:47 of day 1, TradeStation's 1h tier holding all
    /// it can (to 10:30) and no member fetching: the forming 09:30 bar is
    /// served off the tier's whole hour.
    #[tokio::test]
    async fn a_live_two_hour_read_keeps_its_forming_bar() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        ts.limited.store(true, Ordering::Relaxed);
        alpaca.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let held: Vec<i64> = (minutes(0..1).into_iter())
            .chain((day(1)..day(1) + 77 * 60).step_by(60))
            .collect();
        let hour = Interval::Hour;
        stored_tier(
            &hub,
            taji_tradestation::provider(),
            hour,
            &held,
            day(1) + 77 * 60,
        );
        let now = day(1) + 77 * 60 + 30;
        let g = Get {
            timeframe: Some(Timeframe::multi(2, taji_types::BaseUnit::Hour)),
            ..ask(day(0), now, None)
        };
        let answer = (hub.get(&g, &Policy::default(), now).await)
            .expect("answered")
            .expect("no miss");
        let [part] = answer.parts.as_slice() else {
            panic!("{answer:?}");
        };
        let bars = (part.rows.batch().map(taji_brokerage::read::ohlcv)).unwrap_or_default();
        let last = bars.last().expect("bars");
        assert_eq!((last.time, last.volume), (day(1), Decimal::from(60_000)));
    }

    /// An unpinned daily read at 19:30Z (15:30 ET) of a weekday, on a held hub
    /// clock, answers the forming day as a pinned read does, the first read
    /// and the one after it, and never stores it; past the close (20:00Z) the
    /// day is read as final, off the store.
    #[tokio::test(start_paused = true)]
    async fn an_unpinned_daily_read_at_a_live_clock_has_the_forming_day() {
        let midnight = |n: i64| day(n) - day(n).rem_euclid(DAY);
        let days: Vec<i64> = (0..5).map(midnight).collect();
        let (ts, alpaca) = (Tape::of(&days, 100), Tape::of(&days, 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        let held = Policy {
            store_only: true,
            ..Policy::default()
        };
        let read = |policy: Policy| {
            let hub = hub.clone();
            async move {
                let now = hub.wall();
                let g = Get {
                    timeframe: Some(Timeframe::Daily),
                    ..ask(midnight(0), now, None)
                };
                let answer = (hub.get(&g, &policy, now).await)
                    .expect("answered")
                    .expect("no miss");
                hub.store.settled().expect("landed");
                answer
            }
        };
        hub.clock_at(day(4) + 6 * 3_600);
        for n in 0..2 {
            let answer = read(Policy::default()).await;
            let [part] = answer.parts.as_slice() else {
                panic!("{answer:?}");
            };
            assert_eq!(times(part), days, "read {n}: {:?}", answer.missing);
            assert!(answer.missing.is_empty(), "read {n}: {:?}", answer.missing);
        }
        let stored = read(held).await;
        assert_eq!(
            stored.parts.first().map(times),
            Some(days[..4].to_vec()),
            "the forming day is never stored"
        );
        hub.clock_at(day(4) + 7 * 3_600);
        let closed = read(Policy::default()).await;
        let [part] = closed.parts.as_slice() else {
            panic!("{closed:?}");
        };
        assert_eq!(times(part), days, "{:?}", closed.missing);
        let stored = read(held).await;
        assert!(stored.missing.is_empty(), "{:?}", stored.missing);
        assert_eq!(stored.parts.first().map(times), Some(days), "final, stored");
    }

    /// A composed weekly read on a Friday mid-session answers the running week
    /// once, all five days of it, first off the vendors and then with its
    /// closed days stored, by either member; one starting inside a week leaves
    /// that week out, and one inside the running week answers no bar and lacks
    /// nothing.
    #[tokio::test(start_paused = true)]
    async fn a_composed_weekly_read_answers_whole_weeks() {
        let midnight = |n: i64| day(n) - day(n).rem_euclid(DAY);
        let days: Vec<i64> = (-7..5)
            .filter(|n| !(-2..0).contains(n))
            .map(midnight)
            .collect();
        for refusing in [false, true] {
            let (ts, alpaca) = (Tape::of(&days, 100), Tape::of(&days, 100));
            let (hub, _tmp) = rig(&ts, &alpaca);
            hub.clock_at(day(4) + 6 * 3_600);
            let now = hub.wall();
            let weeks = |from: i64| {
                let g = Get {
                    timeframe: Some(Timeframe::Weekly),
                    ..ask(from, now, None)
                };
                let hub = hub.clone();
                async move {
                    let answer = (hub.get(&g, &Policy::default(), now).await)
                        .expect("answered")
                        .expect("no miss");
                    hub.store.settled().expect("landed");
                    assert!(answer.missing.is_empty(), "{:?}", answer.missing);
                    let [part] = answer.parts.as_slice() else {
                        panic!("{answer:?}");
                    };
                    (part.rows.batch().map(taji_brokerage::read::ohlcv))
                        .unwrap_or_default()
                        .iter()
                        .map(|bar| (bar.time, bar.volume))
                        .collect::<Vec<_>>()
                }
            };
            let whole = |n| (midnight(n), Decimal::from(5_000));
            for n in 0..3 {
                if n == 1 {
                    // The running day's own member changes: its week is still one bar.
                    ts.limited.store(refusing, Ordering::Relaxed);
                }
                let what = format!("read {n}, TradeStation limited {refusing}");
                assert_eq!(weeks(midnight(-7)).await, [whole(-7), whole(0)], "{what}");
                assert_eq!(weeks(midnight(-5)).await, [whole(0)], "{what}");
                assert_eq!(weeks(midnight(2)).await, [], "{what}");
            }
        }
    }

    /// A composed daily read whose whole span is the forming day answers it,
    /// with nothing missing, and the store still lacks it.
    #[tokio::test(start_paused = true)]
    async fn a_composed_read_of_only_the_forming_day_answers_it() {
        let midnight = |n: i64| day(n) - day(n).rem_euclid(DAY);
        let days: Vec<i64> = (0..5).map(midnight).collect();
        let (ts, alpaca) = (Tape::of(&days, 100), Tape::of(&days, 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        hub.clock_at(day(4) + 6 * 3_600);
        let now = hub.wall();
        let g = Get {
            timeframe: Some(Timeframe::Daily),
            ..ask(midnight(4), now, None)
        };
        let answer = (hub.get(&g, &Policy::default(), now).await)
            .expect("answered")
            .expect("no miss");
        hub.store.settled().expect("landed");
        let [part] = answer.parts.as_slice() else {
            panic!("{answer:?}");
        };
        assert_eq!(times(part), [midnight(4)]);
        assert!(answer.missing.is_empty(), "{:?}", answer.missing);
        let held = Policy {
            store_only: true,
            ..Policy::default()
        };
        let lacks = match (hub.get(&g, &held, now).await).expect("answered") {
            Err(_) => true,
            Ok(stored) => !stored.missing.is_empty() || stored.parts.iter().all(|p| p.count == 0),
        };
        assert!(lacks, "the forming day is never stored");
    }

    /// Schwab, linked, is a member beside TradeStation's and Alpaca's stored
    /// series: it fetches the day neither holds.
    #[tokio::test]
    async fn a_linked_member_fetches_the_gap_beside_stored_members() {
        let schwab = Tape::of(&minutes(0..3), 100);
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.clock_at(LATER);
        hub.seat(taji_schwab::provider(), schwab.clone());
        *lock(&hub.wanted) = vec![taji_schwab::provider()];
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..2), 100, day(3));
        let part = read_at(&hub, &ask(day(0), day(2) + SESSION, None), LATER)
            .await
            .expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(0) + SESSION),
                segment(taji_alpaca::provider(), day(1), day(1) + SESSION),
                segment(taji_schwab::provider(), day(1) + SESSION, day(2) + SESSION),
            ]
        );
    }

    /// A composed read whose gap is fetched off a member answers while the
    /// writer is held: the read reads its own queued fetch back.
    #[test]
    fn a_composed_read_that_fetches_answers_while_a_write_is_held() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let _inside = rt.enter();
        let schwab = Tape::of(&minutes(0..3), 100);
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), rt.handle().clone(), store);
        hub.clock_at(LATER);
        hub.seat(taji_schwab::provider(), schwab.clone());
        *lock(&hub.wanted) = vec![taji_schwab::provider()];
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(3),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..2), 100, day(3));
        let release = crate::hub::fake::hold_writer(&hub.store);
        let (done, answered) = std::sync::mpsc::channel();
        let (reader, handle) = (hub.clone(), rt.handle().clone());
        let reading = std::thread::spawn(move || {
            let g = ask(day(0), day(2) + SESSION, None);
            let _ = done.send(handle.block_on(read_at(&reader, &g, LATER)));
        });
        let read = answered
            .recv_timeout(crate::hub::fake::HANG)
            .expect("the read waited on the writer");
        release.send(()).expect("the writer waits");
        reading.join().expect("the reader");
        let part = read.expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(0) + SESSION),
                segment(taji_alpaca::provider(), day(1), day(1) + SESSION),
                segment(taji_schwab::provider(), day(1) + SESSION, day(2) + SESSION),
            ]
        );
    }

    /// Alpaca, refusing, holds the last hour of TradeStation's window: its
    /// refused window fetch leaves that hour, which agrees, and the read
    /// answers.
    #[tokio::test]
    async fn a_refused_window_fetch_is_judged_as_held() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        alpaca.broken.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        let late: Vec<i64> = ((day(1) + 330 * 60..day(1) + SESSION).step_by(60))
            .chain(minutes(2..3))
            .collect();
        stored(&hub, taji_alpaca::provider(), &late, 100, day(4));
        let part = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        assert!(!alpaca.asked().is_empty(), "the window was asked");
    }

    /// Alpaca, silent, holds the last hour of TradeStation's window: its window
    /// fetch is dropped at the first page as a refusal, and the read answers.
    #[tokio::test(start_paused = true)]
    async fn a_silent_window_fetch_costs_the_first_page() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        alpaca.held.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        let late: Vec<i64> = ((day(1) + 330 * 60..day(1) + SESSION).step_by(60))
            .chain(minutes(2..3))
            .collect();
        stored(&hub, taji_alpaca::provider(), &late, 100, day(4));
        let (part, took) = timed(&hub, &ask(day(0), day(2) + SESSION, None)).await;
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(took, Duration::from_secs(5));
        assert!(!alpaca.asked().is_empty(), "the window was asked");
    }

    /// Both sides of a join silent over a window neither holds whole: their
    /// window fetches run at once, and the read waits one first page.
    #[tokio::test(start_paused = true)]
    async fn both_sides_silent_over_a_window_cost_one_first_page() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        ts.held.store(true, Ordering::Relaxed);
        alpaca.held.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        let morning: Vec<i64> = (day(1)..day(1) + 180 * 60).step_by(60).collect();
        let afternoon: Vec<i64> = (day(1) + 300 * 60..day(1) + SESSION).step_by(60).collect();
        stored(&hub, taji_tradestation::provider(), &morning, 100, day(4));
        stored(&hub, taji_tradestation::provider(), &afternoon, 100, day(4));
        let late: Vec<i64> = ((day(1) + 330 * 60..day(1) + SESSION).step_by(60))
            .chain(minutes(2..3))
            .collect();
        stored(&hub, taji_alpaca::provider(), &late, 100, day(4));
        let (_, took) = timed(&hub, &ask(day(1) + 310 * 60, day(2) + SESSION, None)).await;
        assert_eq!((ts.asked().len(), alpaca.asked().len()), (1, 1));
        assert!(took <= Duration::from_secs(5), "{took:?}");
    }

    /// TradeStation's fetch spans day 0 to day 1, its bars only day 0's: a
    /// page clamped in Alpaca's run ends TradeStation's segment where
    /// Alpaca's starts, only the last at its rows, and names no series.
    #[tokio::test]
    async fn a_clamped_page_cuts_only_its_last_segment() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored_over(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(3),
            (day(0), day(1)),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(0..2), 100, day(3));
        let now = taji_types::clock::now().as_second();
        let g = ask(day(0), day(1) + SESSION, Some(400));
        let page = super::super::page(&*hub, &g, &Policy::default(), now)
            .await
            .expect("a page")
            .expect("rows");
        let [part] = page.answer.parts.as_slice() else {
            panic!("{:?}", page.answer);
        };
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(1)),
                segment(taji_alpaca::provider(), day(1), day(1) + 10 * 60),
            ]
        );
        let batch = part.rows.batch().expect("rows");
        assert_eq!(
            taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::DATASET_ID),
            None
        );
    }

    /// A series opened on Alpaca's day 2 scrolled back across the restated
    /// join with TradeStation: nothing before the join is served, and the
    /// floor holds.
    #[tokio::test]
    async fn a_scroll_back_stops_at_a_restated_join() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&minutes(0..4), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let mut series = series_from(&hub, day(2));
        let SeriesEvent::History { bars, .. } = series.recv().await else {
            panic!("a history");
        };
        assert!(!bars.is_empty());
        let first = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(
            matches!(&first, Ok((older, None)) if older.is_empty()),
            "{first:?}"
        );
        let again = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(
            matches!(again, Err(ReadError::Seam { at, .. }) if at == day(1) + SESSION),
            "the floor holds: {again:?}"
        );
    }

    /// Three chunks back across the restated join: the newest lands, the
    /// middle one stops at the seam, and the oldest is dropped unsent.
    #[tokio::test]
    async fn a_seam_in_a_series_middle_chunk_lands_the_newer_and_drops_the_older() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&minutes(0..4), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        restated(&hub);
        let start = day(2) + 2 * 3_600;
        let mut series = series_from(&hub, start);
        let SeriesEvent::History { bars, .. } = series.recv().await else {
            panic!("a history");
        };
        assert!(
            bars.iter().all(|bar| bar.time >= start),
            "{:?}",
            bars.first()
        );
        let starts = [day(2), day(1) + 2 * 3_600, day(0) + 2 * 3_600];
        let mut landed = Vec::new();
        let middle = series
            .extend(&starts, true, |bars, _, _| landed.push(bars.len()))
            .await;
        assert_eq!(landed, [120]);
        assert!(
            matches!(&middle, Ok((older, _)) if older.is_empty()),
            "{middle:?}"
        );
        let again = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(
            matches!(again, Err(ReadError::Seam { at, .. }) if at == day(1) + SESSION),
            "the series starts at the seam: {again:?}"
        );
    }

    /// TradeStation, rate limited at the first load, Alpaca's (refused) two
    /// days answer; a later fill brings TradeStation's restated day between
    /// them: the join is checked, refused, and none of its bars are sent,
    /// but the days on screen stay: no floor, no gap over them.
    #[tokio::test]
    async fn a_fill_checks_the_joins_it_makes() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 200), Tape::of(&[], 100));
        ts.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        refused(&hub, taji_alpaca::provider());
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 100, day(4));
        stored(&hub, taji_alpaca::provider(), &minutes(2..3), 100, day(4));
        let mut series = series_from(&hub, day(0));
        let SeriesEvent::History {
            bars, gaps: loaded, ..
        } = series.recv().await
        else {
            panic!("a history");
        };
        assert_eq!(bars.len(), 2 * 390);
        ts.limited.store(false, Ordering::Relaxed);
        series.fill().await;
        let (mut sent, mut gaps) = (Vec::new(), Vec::new());
        while let Ok(event) = series.recv_or(std::future::ready(())).await {
            match event {
                SeriesEvent::Closed(bar) => sent.push(bar.time),
                SeriesEvent::Gaps(set) => gaps.extend(set),
                _ => {}
            }
        }
        assert!(sent.is_empty(), "{} restated bars sent", sent.len());
        let shown: Vec<i64> = minutes(0..1).into_iter().chain(minutes(2..3)).collect();
        assert!(
            (gaps.iter()).all(|&(from, to)| !shown.iter().any(|t| (from..to).contains(t))),
            "{gaps:?}"
        );
        let older = series.extend(&[day(0) - DAY], true, |_, _, _| {}).await;
        assert!(!matches!(older, Err(ReadError::Seam { .. })), "{older:?}");
        day_1_is_a_gap(&mut series, loaded).await;
    }

    /// The last gaps sent since `loaded`, after a recompute (a fill sends
    /// none itself), name every minute of day 1.
    async fn day_1_is_a_gap(series: &mut super::super::series::Series, loaded: Vec<(i64, i64)>) {
        let mut last = loaded;
        while let Ok(event) = series.recv_or(std::future::ready(())).await {
            if let SeriesEvent::Gaps(set) = event {
                last = set;
            }
        }
        assert!(
            minutes(1..2)
                .iter()
                .all(|t| last.iter().any(|&(from, to)| (from..to).contains(t))),
            "the refused span stays a gap: {last:?}"
        );
    }

    /// [`a_fill_checks_the_joins_it_makes`] with Alpaca's stale side
    /// refetched, the refetch rate limited: no bar is sent and day 1 stays a
    /// gap though TradeStation's day is stored.
    #[tokio::test]
    async fn a_rate_limited_refetch_leaves_the_fill_a_gap() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 200), Tape::of(&[], 100));
        ts.limited.store(true, Ordering::Relaxed);
        alpaca.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 100, day(4));
        stored(&hub, taji_alpaca::provider(), &minutes(2..3), 100, day(4));
        let mut series = series_from(&hub, day(0));
        let SeriesEvent::History {
            bars, gaps: loaded, ..
        } = series.recv().await
        else {
            panic!("a history");
        };
        assert_eq!(bars.len(), 2 * 390);
        ts.limited.store(false, Ordering::Relaxed);
        let asked = alpaca.asked().len();
        series.fill().await;
        let mut sent = Vec::new();
        while let Ok(event) = series.recv_or(std::future::ready(())).await {
            if let SeriesEvent::Closed(bar) = event {
                sent.push(bar.time);
            }
        }
        assert!(alpaca.asked().len() > asked, "no refetch");
        assert!(sent.is_empty(), "{} bars sent", sent.len());
        alpaca.limited.store(false, Ordering::Relaxed);
        let older = series.extend(&[day(0) - DAY], true, |_, _, _| {}).await;
        assert!(older.is_ok(), "{older:?}");
        day_1_is_a_gap(&mut series, loaded).await;
    }

    /// TradeStation's run starts at Monday's close, its first bar Friday's,
    /// past a scroll-back's widening: the scroll-back to Monday checks the
    /// join with Alpaca's restated Monday and refuses at it, twice.
    #[tokio::test]
    async fn a_scroll_back_checks_its_join_across_a_long_closure() {
        let (ts, alpaca) = (Tape::of(&minutes(0..5), 100), Tape::of(&minutes(0..5), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 200, day(5));
        stored_over(
            &hub,
            taji_tradestation::provider(),
            &minutes(4..5),
            100,
            day(5),
            (day(0) + SESSION, day(4) + SESSION),
        );
        let mut series = series_from(&hub, day(0) + SESSION);
        let SeriesEvent::History { .. } = series.recv().await else {
            panic!("a history");
        };
        let at = day(0) + SESSION;
        let first = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(
            matches!(first, Err(ReadError::Seam { at: seam, .. }) if seam == at),
            "{first:?}"
        );
        let again = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(matches!(again, Err(ReadError::Seam { .. })), "{again:?}");
    }

    /// Nothing holds day 1, between TradeStation's day 0 and Alpaca's days 2
    /// and 3, and both vendors are rate limited: each scroll-back refuses
    /// with the limit, and no bar before day 2 is served.
    #[tokio::test]
    async fn a_composed_scroll_back_keeps_its_refusals() {
        let (ts, alpaca) = (Tape::of(&[], 200), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            200,
            day(4),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(2..4), 100, day(4));
        let mut series = series_from(&hub, day(2));
        let SeriesEvent::History { bars, .. } = series.recv().await else {
            panic!("a history");
        };
        assert!(
            bars.iter().all(|bar| bar.time >= day(2)),
            "{:?}",
            bars.first()
        );
        ts.limited.store(true, Ordering::Relaxed);
        alpaca.limited.store(true, Ordering::Relaxed);
        for from in [day(1), day(0)] {
            let older = series.extend(&[from], true, |_, _, _| {}).await;
            assert!(
                matches!(older, Err(ReadError::RateLimited { .. })),
                "{from}: {older:?}"
            );
        }
    }

    /// [`a_fill_checks_the_joins_it_makes`] with TradeStation agreeing: day
    /// 1 is sent, and the vendor is asked for the gap and its joins' windows
    /// alone, once.
    #[tokio::test]
    async fn a_fill_asks_the_vendor_for_its_gap_and_windows_only() {
        let (ts, alpaca) = (Tape::of(&minutes(0..4), 100), Tape::of(&[], 100));
        ts.limited.store(true, Ordering::Relaxed);
        let (hub, _tmp) = rig(&ts, &alpaca);
        refused(&hub, taji_alpaca::provider());
        stored(&hub, taji_alpaca::provider(), &minutes(0..1), 100, day(4));
        stored(&hub, taji_alpaca::provider(), &minutes(2..3), 100, day(4));
        let mut series = series_from(&hub, day(0));
        let SeriesEvent::History { bars, .. } = series.recv().await else {
            panic!("a history");
        };
        assert_eq!(bars.len(), 2 * 390);
        let loaded = (ts.asked().len(), alpaca.asked().len());
        ts.limited.store(false, Ordering::Relaxed);
        series.fill().await;
        let mut sent = Vec::new();
        while let Ok(event) = series.recv_or(std::future::ready(())).await {
            if let SeriesEvent::Closed(bar) = event {
                sent.push(bar.time);
            }
        }
        assert_eq!(sent, minutes(1..2));
        let asked: Vec<(i64, i64)> = (ts.asked()[loaded.0..].iter())
            .chain(&alpaca.asked()[loaded.1..])
            .copied()
            .collect();
        // The gap, then day 0's and day 2's sessions, each reaching a day
        // into what TradeStation holds beside it: the store's restatement
        // overlap (`hub::pieces`).
        assert_eq!(
            asked,
            [
                (day(0) + SESSION, day(2)),
                (day(0), day(1) + SESSION),
                (day(1), day(2) + SESSION)
            ]
        );
        let filled = (ts.asked().len(), alpaca.asked().len());
        series.fill().await;
        assert_eq!((ts.asked().len(), alpaca.asked().len()), filled);
    }

    /// Page 1 ends at TradeStation's close, where Alpaca's run starts: it
    /// checks no join and asks no vendor. Page 2 checks that join, Alpaca
    /// fetching TradeStation's window: it answers where Alpaca agrees and
    /// refuses where it does not.
    #[tokio::test]
    async fn a_page_ending_at_a_join_checks_it_on_the_next() {
        for price in [100, 200] {
            let (ts, alpaca) = (
                Tape::of(&minutes(0..5), 100),
                Tape::of(&minutes(0..5), price),
            );
            let (hub, _tmp) = rig(&ts, &alpaca);
            stored(
                &hub,
                taji_tradestation::provider(),
                &minutes(0..1),
                100,
                day(3),
            );
            stored_over(
                &hub,
                taji_alpaca::provider(),
                &minutes(1..2),
                price,
                day(3),
                (day(0) + SESSION, day(2)),
            );
            let g = ask(day(0), day(1) + SESSION, Some(390));
            let now = taji_types::clock::now().as_second();
            let first = super::super::page(&*hub, &g, &Policy::default(), now)
                .await
                .expect("a page")
                .expect("rows");
            let [part] = first.answer.parts.as_slice() else {
                panic!("{:?}", first.answer);
            };
            assert_eq!(times(part), minutes(0..1));
            assert_eq!(part.provider, Some(taji_tradestation::provider()));
            assert_eq!(part.through_utc, Some(day(0) + SESSION));
            assert!(
                ts.asked().is_empty() && alpaca.asked().is_empty(),
                "{:?} {:?}",
                ts.asked(),
                alpaca.asked()
            );
            let cursor = first.cursor.expect("a cursor");
            let second = super::super::next_page(&*hub, &cursor)
                .await
                .expect("the cursor")
                .expect("answered")
                .expect("no miss");
            if price == 100 {
                let [part] = second.answer.parts.as_slice() else {
                    panic!("{:?}", second.answer);
                };
                assert_eq!(times(part), minutes(1..2));
                // Day 0's session, reaching a day into Alpaca's held day 1:
                // the store's restatement overlap (`hub::pieces`).
                assert_eq!(alpaca.asked(), [(day(0), day(1) + SESSION)]);
            } else {
                let refused = super::super::sole_part(Ok(second.answer)).expect_err("the seam");
                assert!(
                    matches!(refused, ReadError::Seam { at, .. } if at == day(0) + SESSION),
                    "{refused:?}"
                );
            }
        }
    }

    /// TradeStation's days, fetched after Alpaca's day but before Alpaca's
    /// fetch of TradeStation's window, disagree with it: the first read
    /// fetches TradeStation's side again, once, and neither read asks more.
    #[tokio::test]
    async fn a_rejected_join_is_refetched_once_across_reads() {
        let (ts, alpaca) = (Tape::of(&minutes(0..5), 100), Tape::of(&minutes(0..5), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        stored_over(
            &hub,
            taji_alpaca::provider(),
            &minutes(2..3),
            200,
            day(3),
            (day(1) + SESSION, day(2) + SESSION),
        );
        let g = ask(day(0), day(2) + SESSION, None);
        for _ in 0..2 {
            let refused = read(&hub, &g).await.expect_err("the seam");
            assert!(
                matches!(refused, ReadError::Seam { at, .. } if at == day(1) + SESSION),
                "{refused:?}"
            );
        }
        // The window, reaching a day into Alpaca's held day 2: the store's
        // restatement overlap (`hub::pieces`).
        assert_eq!(alpaca.asked(), [(day(1), day(2) + SESSION)], "the window");
        assert_eq!(ts.asked(), [(day(0), day(1) + SESSION)], "the one refetch");
    }

    /// A delayed source's history under the better source's newest bar, as a
    /// chart loaded before the vault opened holds: the later window the worse
    /// side cannot reach shares no bar, so the better side fetches the earlier
    /// window, where the two can be compared.
    #[tokio::test]
    async fn a_join_with_no_shared_bar_tries_the_other_window() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..2), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(0..2), 100, day(4));
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(2..3),
            100,
            day(4),
        );
        let part = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect("the join passes on the earlier window");
        assert_eq!(times(&part), minutes(0..3));
        assert!(
            ts.asked()
                .iter()
                .any(|&(from, to)| from < day(2) && to > day(1)),
            "the better side asked the earlier window: {:?}",
            ts.asked()
        );
    }

    /// The other window is still a check: sources that disagree there refuse.
    #[tokio::test]
    async fn the_other_window_still_refuses_a_disagreement() {
        let (ts, alpaca) = (Tape::of(&minutes(0..3), 200), Tape::of(&minutes(0..2), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(0..2), 100, day(4));
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(2..3),
            200,
            day(4),
        );
        let refused = read(&hub, &ask(day(0), day(2) + SESSION, None))
            .await
            .expect_err("the sources are apart");
        let ReadError::Seam { reason, .. } = refused else {
            panic!("{refused:?}");
        };
        assert!(reason.contains("in price"), "{reason}");
    }

    /// TradeStation's fetch past Alpaca's day holds no bar: the join there
    /// takes no window, so TradeStation never comes to own Alpaca's day.
    #[tokio::test]
    async fn an_empty_side_takes_no_window() {
        let (ts, alpaca) = (Tape::of(&[], 100), Tape::of(&[], 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(&hub, taji_alpaca::provider(), &minutes(2..3), 100, day(4));
        let wide = read(&hub, &ask(day(2), day(4), None))
            .await
            .expect("Alpaca's day");
        assert_eq!(times(&wide), minutes(2..3));
        assert_eq!(
            wide.segments,
            [segment(taji_alpaca::provider(), day(2), day(2) + SESSION)]
        );
        let part = read(&hub, &ask(day(2), day(2) + SESSION, None))
            .await
            .expect("Alpaca's day");
        assert_eq!(times(&part), minutes(2..3));
        assert_eq!(part.provider, Some(taji_alpaca::provider()));
        assert!(
            ts.asked().iter().all(|&(from, _)| from >= day(2) + SESSION),
            "{:?}",
            ts.asked()
        );
    }

    /// Alpaca's depth starts at day 1, the day it holds; TradeStation holds
    /// day 0 to it. Alpaca cannot fetch TradeStation's window, so the window
    /// is Alpaca's day 1, fetched off TradeStation, and the join passes: no
    /// empty answer from Alpaca, no refresh of TradeStation (its refetch
    /// would ask `(day(0), day(1))`).
    #[tokio::test]
    async fn a_member_fetches_no_window_before_its_floor() {
        let (ts, alpaca) = (Tape::of(&minutes(0..2), 100), Tape::of(&minutes(1..2), 100));
        let (hub, _tmp) = rig(&ts, &alpaca);
        hub.seat_grants(
            taji_alpaca::provider(),
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(ClassGrant {
                    depth: Some(Depth::Since(day(1))),
                    ..ClassGrant::default()
                }),
            )]),
        );
        stored_over(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(4),
            (day(0), day(1)),
        );
        stored(&hub, taji_alpaca::provider(), &minutes(1..2), 100, day(4));
        let part = read(&hub, &ask(day(0), day(1) + SESSION, None))
            .await
            .expect("composed");
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(1)),
                segment(taji_alpaca::provider(), day(1), day(1) + SESSION),
            ]
        );
        assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());
        // Alpaca's day 1, reaching back a day into what TradeStation holds
        // (`hub::pieces`).
        assert_eq!(ts.asked(), [(day(0), day(1) + SESSION)]);
    }

    /// A series on `split` first read off Alpaca alone; Massive's `split`
    /// days 0 to 2 then stored and Alpaca refusing: the scroll-back
    /// composes, and its gaps are what the `split` series hold, none.
    #[tokio::test]
    async fn a_scroll_back_that_composes_holds_the_series_basis() {
        let alpaca = Tape::of(&minutes(2..4), 100);
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_alpaca::provider(), alpaca.clone());
        *lock(&hub.wanted) = vec![taji_alpaca::provider()];
        let ask = SeriesAsk {
            adjustment: Some(Adjustment::Split),
            ..series_ask(day(2))
        };
        let mut series = hub.series(&ask, &Policy::default());
        let SeriesEvent::History {
            segments, mut gaps, ..
        } = series.recv().await
        else {
            panic!("a history");
        };
        assert!(segments.is_empty(), "one provider's: {segments:?}");
        stored_on(
            &hub,
            taji_massive::provider(),
            &minutes(0..3),
            100,
            day(4),
            (day(0), day(2) + SESSION),
            Adjustment::Split,
            EquitySession::Regular,
        );
        alpaca.broken.store(true, Ordering::Relaxed);
        let (bars, _) = series
            .extend(&[day(0)], true, |_, _, _| {})
            .await
            .expect("composed");
        assert_eq!(
            bars.iter().map(|bar| bar.time).collect::<Vec<_>>(),
            minutes(0..2)
        );
        assert!(!series.segments().is_empty(), "composed");
        while let Ok(event) = series.recv_or(std::future::ready(())).await {
            if let SeriesEvent::Gaps(set) = event {
                gaps = set;
            }
        }
        assert!(
            (gaps.iter()).all(|&(from, to)| to <= day(0) || from >= day(3) + SESSION),
            "{gaps:?}"
        );
    }

    /// The join rejected and TradeStation's side stale, its refetch is rate
    /// limited: the scroll-back refuses with the limit, not a seam, so the
    /// series does not floor, and once the limit lifts the refetch matches.
    #[tokio::test]
    async fn a_rate_limited_refetch_refuses_with_the_limit() {
        let (ts, alpaca) = (Tape::of(&minutes(0..5), 200), Tape::of(&minutes(0..5), 200));
        let (hub, _tmp) = rig(&ts, &alpaca);
        stored(
            &hub,
            taji_tradestation::provider(),
            &minutes(0..2),
            100,
            day(4),
        );
        stored_over(
            &hub,
            taji_alpaca::provider(),
            &minutes(2..3),
            200,
            day(3),
            (day(1) + SESSION, day(2) + SESSION),
        );
        let mut series = series_from(&hub, day(1) + SESSION);
        let SeriesEvent::History { .. } = series.recv().await else {
            panic!("a history");
        };
        ts.limited.store(true, Ordering::Relaxed);
        let limited = series.extend(&[day(0)], true, |_, _, _| {}).await;
        assert!(
            matches!(limited, Err(ReadError::RateLimited { .. })),
            "{limited:?}"
        );
        ts.limited.store(false, Ordering::Relaxed);
        let (bars, _) = series
            .extend(&[day(0)], true, |_, _, _| {})
            .await
            .expect("no floor");
        assert_eq!(
            bars.iter().map(|bar| bar.time).collect::<Vec<_>>(),
            minutes(0..2)
        );
    }

    /// `item` as an unpinned one-minute bars read from `from` to `to`.
    fn ask_item(item: &str, from: i64, to: i64) -> Get {
        Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(from),
            ..Get::new(DataProduct::Bars, vec![item.parse().expect("an item")], to)
        }
    }

    fn member_order(hub: &Hub, g: &Get) -> Vec<ProviderId> {
        member_order_at(hub, g, taji_types::clock::now().as_second())
    }

    fn member_order_at(hub: &Hub, g: &Get, now: i64) -> Vec<ProviderId> {
        let symbol = &g.symbols[0];
        members(hub, &hub.store, g, &Policy::default(), symbol, (now, now))
            .iter()
            .map(|m| m.provider)
            .collect()
    }

    /// `actions` of AAPL, each Alpaca's `type` and ex-date, held as Alpaca's
    /// `corporate_actions` answer over every span.
    fn actions_held(hub: &Hub, actions: &[(&str, &str)]) {
        let now = taji_types::clock::now().as_second();
        let aapl: Subject = "equity:AAPL".parse().expect("an item");
        let ask = reference::actions_ask(&aapl, 0, now);
        let unit = crate::hub::read::unit(&ask, Some(&aapl), &Policy::default()).expect("a unit");
        let rows: Vec<(i64, String)> = (actions.iter())
            .map(|&(kind, ex)| {
                let at: jiff::civil::Date = ex.parse().expect("a date");
                let ts = (at.in_tz("America/New_York").expect("a New York day"))
                    .timestamp()
                    .as_second();
                let row = serde_json::json!({
                    "ts_utc": ts, "type": kind, "kind": "forward", "symbol": "AAPL",
                    "source_symbol": "AAPL", "new_symbol": "SPUN", "ex_date": ex,
                });
                (ts, row.to_string())
            })
            .collect();
        let key = products::key(&unit, taji_alpaca::provider());
        (hub.store.write(&key, &rows, (0, now + DAY), now)).expect("held");
        hub.store.settled().expect("landed");
    }

    /// An unpinned read of a class's minutes has as members exactly the providers
    /// whose row lists them; an equity's, on a basis the row states. At the
    /// default basis an equity's are every provider listing it whose stated
    /// basis no held corporate action in the window tells from split-spinoff:
    /// none held, only those stating it.
    #[tokio::test]
    async fn an_unpinned_read_has_every_provider_listing_its_class_as_a_member() {
        let _table = super::super::plugin::TABLE.read().await;
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let tape = Tape::of(&[], 100);
        let serving: Vec<ProviderId> = (capped().into_iter())
            .filter(|(_, cap)| !cap.classes.is_empty())
            .map(|(p, _)| p)
            .collect();
        for &provider in &serving {
            hub.seat(provider, tape.clone());
        }
        *lock(&hub.wanted) = serving;
        let now = taji_types::clock::now().as_second();
        for class in InstrumentClass::ALL {
            let item = match class {
                InstrumentClass::Equity => "equity:AAPL",
                InstrumentClass::Index => "index:$SPX",
                InstrumentClass::Future => "future:ESZ26",
                InstrumentClass::Option => "option:SPY260925C00660000",
                InstrumentClass::Crypto => "crypto:BTC/USD",
                InstrumentClass::FutureOption => "future_option:NQZ26 C30750",
                InstrumentClass::Forex => "forex:EUR/USD",
            };
            let minutes = |cap: &ProviderCap| {
                cap.classes.contains(&class)
                    && cap.intervals_of(class).contains(&Interval::OneMinute)
            };
            for (provider, cap) in capped() {
                let g = Get {
                    adjustment: (class == InstrumentClass::Equity).then(|| {
                        cap.adjustments
                            .first()
                            .copied()
                            .unwrap_or(Adjustment::Split)
                    }),
                    ..ask_item(item, now - 3_600, now)
                };
                let order = member_order(&hub, &g);
                // A read with fewer than two providers listing its class is
                // not composed.
                let listing = capped().into_iter().filter(|(_, cap)| minutes(cap));
                let composed = listing.count() >= 2;
                assert_eq!(
                    order.contains(&provider),
                    composed && minutes(cap),
                    "{provider:?} on {class:?}: {order:?}"
                );
            }
        }
        let ex = jiff::Timestamp::from_second(now - 10 * DAY)
            .expect("an instant")
            .strftime("%Y-%m-%d")
            .to_string();
        let all = ["split", "spin_off", "cash_dividend"];
        let unsettled = [
            taji_databento::provider(),
            taji_massive::provider(),
            taji_yahoo::provider(),
            taji_ibkr::provider(),
        ];
        for (held, out) in [
            (Some(&[][..]), &[][..]),
            (Some(&all[..1]), &[taji_databento::provider()][..]),
            (
                Some(&all[1..2]),
                &[
                    taji_databento::provider(),
                    taji_massive::provider(),
                    taji_yahoo::provider(),
                ][..],
            ),
            (Some(&all[2..]), &[][..]),
            (Some(&all[..]), &unsettled[..]),
            (None, &unsettled[..]),
        ] {
            let (_tmp, store) = super::super::tests::store();
            let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
            let serving: Vec<ProviderId> = (capped().into_iter())
                .filter(|(_, cap)| !cap.classes.is_empty())
                .map(|(p, _)| p)
                .collect();
            for &p in &serving {
                hub.seat(p, tape.clone());
            }
            *lock(&hub.wanted) = serving;
            if let Some(kinds) = held {
                let rows: Vec<(&str, &str)> =
                    kinds.iter().map(|&kind| (kind, ex.as_str())).collect();
                actions_held(&hub, &rows);
            }
            let order = member_order(&hub, &ask_item("equity:AAPL", now - 30 * DAY, now));
            let rows = capped();
            let expected: Vec<ProviderId> = (rows.iter())
                .filter(|(_, cap)| cap.classes.contains(&InstrumentClass::Equity))
                .map(|(p, _)| *p)
                .filter(|p| !out.contains(p))
                .collect();
            let mut members = order.clone();
            members.sort_by_key(|p| rows.iter().position(|(c, _)| c == p));
            assert_eq!(members, expected, "{held:?}: {order:?}");
        }
    }

    /// At the default basis, Yahoo (split alone) joins once AAPL's held
    /// corporate actions tell split from split-spinoff by none: Alpaca rate
    /// limited, Yahoo fills the read on its own basis, stored under it, the
    /// part stating split-spinoff. A spinoff in the window keeps Yahoo out:
    /// it is asked nothing.
    #[tokio::test]
    async fn a_split_only_member_fills_a_default_read_where_no_spinoff_tells_them_apart() {
        for (kind, joins) in [("cash_dividend", true), ("spin_off", false)] {
            let (alpaca, yahoo) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
            let (_tmp, store) = store();
            let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
            hub.seat(taji_alpaca::provider(), alpaca.clone());
            hub.seat(taji_yahoo::provider(), yahoo.clone());
            *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_yahoo::provider()];
            actions_held(&hub, &[(kind, "2026-09-15")]);
            alpaca.limited.store(true, Ordering::Relaxed);
            let g = ask(day(0), day(2) + SESSION, None);
            let order = member_order(&hub, &g);
            let found = |basis| {
                (hub.store).find(
                    "AAPL",
                    Interval::OneMinute,
                    basis,
                    Some(taji_yahoo::provider()),
                    EquitySession::Regular,
                )
            };
            if !joins {
                assert!(order.is_empty(), "{order:?}");
                let now = taji_types::clock::now().as_second();
                let _refused = hub.get(&g, &Policy::default(), now).await;
                assert!(yahoo.asked().is_empty());
                continue;
            }
            assert_eq!(order, [taji_alpaca::provider(), taji_yahoo::provider()]);
            let part = read(&hub, &g).await.expect("Yahoo's");
            assert_eq!(times(&part), minutes(0..3));
            assert_eq!(
                part.segments,
                [segment(taji_yahoo::provider(), day(0), day(2) + SESSION)]
            );
            let batch = part.rows.batch().expect("rows");
            assert_eq!(
                taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::ADJUSTMENT),
                Some("split-spinoff")
            );
            assert!(found(Adjustment::Split).is_some());
            assert!(found(Adjustment::SplitSpinoff).is_none());
        }
    }

    /// Corporate actions fetched before an ex-date (stale or not reaching `now`)
    /// are treated as unknown so an off-basis provider sits out until fresh
    /// actions reaching `now` land.
    #[tokio::test]
    async fn stale_held_actions_do_not_admit_an_off_basis_member() {
        let now = taji_types::clock::now().as_second();
        let aapl: Subject = "equity:AAPL".parse().expect("an item");
        let ask = reference::actions_ask(&aapl, now - 30 * DAY, now);
        let unit = crate::hub::read::unit(&ask, Some(&aapl), &Policy::default()).expect("a unit");
        let key = products::key(&unit, taji_alpaca::provider());
        let tail_key = super::super::store::ProductKey {
            asked: Some("tail=1".into()),
            ..key.clone()
        };
        let read_ask = ask_item("equity:AAPL", now - 30 * DAY, now);

        let setup = || {
            let (tmp, store) = store();
            let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
            let tape = Tape::of(&[], 100);
            hub.seat(taji_alpaca::provider(), tape.clone());
            hub.seat(taji_yahoo::provider(), tape);
            *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_yahoo::provider()];
            (tmp, hub)
        };

        // 1. Span fetched two days ago (before a later ex-date), ending two days ago.
        {
            let (_tmp, hub) = setup();
            let fetched_at = now - 2 * DAY;
            hub.store
                .write(&key, &[], (0, fetched_at), fetched_at)
                .expect("held");
            hub.store.settled().expect("landed");
            let order = member_order_at(&hub, &read_ask, now);
            assert!(
                !order.contains(&taji_yahoo::provider()),
                "stale actions ending before now must not admit off-basis member: {order:?}"
            );
        }

        // 2. Span reaching `now`, but fetched more than `tail_fresh` (3,600 s) ago.
        {
            let (_tmp, hub) = setup();
            let fetched_at = now - 7_200;
            hub.store
                .write(&key, &[], (0, now + DAY), fetched_at)
                .expect("held");
            hub.store.settled().expect("landed");
            let order = member_order_at(&hub, &read_ask, now);
            assert!(
                !order.contains(&taji_yahoo::provider()),
                "actions older than tail_fresh must not admit off-basis member: {order:?}"
            );
        }

        // 3. Held span plus stale tail (> 3,600 s old): still excluded; once a fresh
        //    tail reaching `now` lands, the off-basis member joins.
        {
            let (_tmp, hub) = setup();
            let span_end = now - 2 * DAY;
            let stale_at = now - 7_200;
            let stale_tail = serde_json::json!({
                "from_utc": span_end,
                "to_utc": stale_at,
                "rows": [],
            });
            hub.store
                .write_with_tail(
                    &key,
                    Some((&[], (0, span_end))),
                    Some((&tail_key, &stale_tail)),
                    stale_at,
                )
                .expect("held with stale tail");
            hub.store.settled().expect("landed");
            let order = member_order_at(&hub, &read_ask, now);
            assert!(
                !order.contains(&taji_yahoo::provider()),
                "stale tail must not admit off-basis member: {order:?}"
            );

            let fresh_at = now - 60;
            let fresh_tail = serde_json::json!({
                "from_utc": span_end,
                "to_utc": fresh_at,
                "rows": [],
            });
            hub.store
                .write_with_tail(&key, None, Some((&tail_key, &fresh_tail)), fresh_at)
                .expect("fresh tail");
            hub.store.settled().expect("landed");
            let order = member_order_at(&hub, &read_ask, now);
            assert_eq!(
                order,
                [taji_alpaca::provider(), taji_yahoo::provider()],
                "fresh tail reaching now admits off-basis member"
            );
        }
    }

    /// Set once the read has painted; nothing but [`slow_massive`] waits on it.
    static PAINTED: (std::sync::Mutex<bool>, std::sync::Condvar) =
        (std::sync::Mutex::new(false), std::sync::Condvar::new());
    /// Set as [`slow_massive`] answers past its wait.
    static ANSWERED: AtomicBool = AtomicBool::new(false);

    /// Massive's non-bars answers, held until the read paints. The bound frees a
    /// read that waited on them, for its test to name.
    fn slow_massive(line: &str) -> (u16, &'static str) {
        if !line.contains("/v2/aggs") {
            let (painted, told) = &PAINTED;
            let _ = told.wait_timeout_while(
                painted.lock().unwrap(),
                super::super::fake::HANG,
                |painted| !*painted,
            );
            ANSWERED.store(true, Ordering::SeqCst);
        }
        super::super::tests::massive_products(line)
    }

    /// First paint: a default-basis read beside Massive (split, raw), AAPL's
    /// corporate actions not held, answers off Alpaca with Massive's actions
    /// still unanswered behind it; once they land, Massive is a member.
    #[test]
    fn the_actions_read_adds_no_vendor_round_trip_before_first_paint() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let dir = tempfile::tempdir().expect("a state dir");
        let (hub, _seen) = super::super::tests::massive_hub_on(&rt, dir.path(), slow_massive);
        let _inside = rt.enter();
        let (alpaca, massive) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        hub.seat(taji_alpaca::provider(), alpaca);
        hub.seat(taji_massive::provider(), massive);
        *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_massive::provider()];
        let g = ask(day(0), day(2) + SESSION, None);
        let part = rt.block_on(read(&hub, &g)).expect("Alpaca's");
        assert!(
            !ANSWERED.load(Ordering::SeqCst),
            "the read waited on Massive's actions"
        );
        *PAINTED.0.lock().unwrap() = true;
        PAINTED.1.notify_all();
        assert_eq!(part.provider, Some(taji_alpaca::provider()));
        assert_eq!(times(&part), minutes(0..3));
        let mut landed = hub.landed();
        let joined = rt.block_on(async {
            tokio::time::timeout(super::super::fake::HANG, async {
                while member_order(&hub, &g).len() < 2 {
                    let _ = landed.recv().await;
                }
            })
            .await
        });
        assert!(joined.is_ok(), "massive's actions never landed");
        assert_eq!(
            member_order(&hub, &g),
            [taji_massive::provider(), taji_alpaca::provider()]
        );
    }

    /// Robinhood, TradeStation, Alpaca and Schwab (an unmeasured plan ranks
    /// last) compose an equity read at the default basis, in that order; the
    /// middle two rate limited, each is asked once and Schwab fills it.
    #[tokio::test]
    async fn the_new_equity_members_rank_and_spill() {
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.clock_at(LATER);
        let tapes: Vec<(ProviderId, Arc<Tape>)> = [
            taji_robinhood::provider(),
            taji_tradestation::provider(),
            taji_alpaca::provider(),
            taji_schwab::provider(),
        ]
        .into_iter()
        .map(|p| (p, Tape::of(&minutes(0..3), 100)))
        .collect();
        for (provider, tape) in &tapes {
            hub.seat(*provider, tape.clone());
        }
        *lock(&hub.wanted) = tapes.iter().map(|(p, _)| *p).collect();
        for (_, tape) in &tapes[1..3] {
            tape.limited.store(true, Ordering::Relaxed);
        }
        let g = ask(day(0), day(2) + SESSION, None);
        assert_eq!(
            member_order_at(&hub, &g, LATER),
            [
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_alpaca::provider(),
                taji_schwab::provider()
            ]
        );
        let part = read_at(&hub, &g, LATER).await.expect("Schwab's");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [segment(taji_schwab::provider(), day(0), day(2) + SESSION)]
        );
        // Robinhood's 41-day minute floor is past the read: it is asked nothing.
        assert!(tapes[0].1.asked().is_empty());
        for (_, tape) in &tapes[1..] {
            assert_eq!(tape.asked().len(), 1);
        }
    }

    /// On the split basis, Alpaca's landed day, Massive's stored one and
    /// Yahoo's fetched one compose, Alpaca rate limited for the rest: Yahoo,
    /// ranked after it, fills the gap (a stored-only member ranks after the
    /// linked ones).
    #[tokio::test]
    async fn a_rate_limited_alpaca_spills_to_yahoo_beside_the_store() {
        let (alpaca, yahoo) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_alpaca::provider(), alpaca.clone());
        hub.seat(taji_yahoo::provider(), yahoo.clone());
        *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_yahoo::provider()];
        for (provider, days) in [
            (taji_alpaca::provider(), 0..1),
            (taji_massive::provider(), 1..2),
        ] {
            stored_on(
                &hub,
                provider,
                &minutes(days.clone()),
                100,
                day(3),
                (day(days.start), day(days.end - 1) + SESSION),
                Adjustment::Split,
                EquitySession::Regular,
            );
        }
        alpaca.limited.store(true, Ordering::Relaxed);
        let g = Get {
            adjustment: Some(Adjustment::Split),
            ..ask(day(0), day(2) + SESSION, None)
        };
        assert_eq!(
            member_order(&hub, &g),
            [
                taji_alpaca::provider(),
                taji_yahoo::provider(),
                taji_massive::provider()
            ]
        );
        let part = read(&hub, &g).await.expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [
                segment(taji_alpaca::provider(), day(0), day(0) + SESSION),
                segment(taji_massive::provider(), day(1), day(1) + SESSION),
                segment(taji_yahoo::provider(), day(1) + SESSION, day(2) + SESSION),
            ]
        );
        assert!(!yahoo.asked().is_empty());
    }

    /// An unpinned futures read composes TradeStation's stored day and
    /// Massive's fetched ones across a join, TradeStation rate limited.
    #[tokio::test]
    async fn an_unpinned_futures_read_composes_across_a_join() {
        let (ts, massive) = (Tape::of(&minutes(0..3), 100), Tape::of(&minutes(0..3), 100));
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_tradestation::provider(), ts.clone());
        hub.seat(taji_massive::provider(), massive.clone());
        *lock(&hub.wanted) = vec![taji_tradestation::provider(), taji_massive::provider()];
        stored_item(
            &hub,
            ("ESZ26", InstrumentClass::Future),
            taji_tradestation::provider(),
            &minutes(0..1),
            100,
            day(3),
            (day(0), day(0) + SESSION),
            Adjustment::SplitSpinoff,
            EquitySession::Regular,
        );
        ts.limited.store(true, Ordering::Relaxed);
        let g = ask_item("future:ESZ26", day(0), day(2) + SESSION);
        let part = read(&hub, &g).await.expect("composed");
        assert_eq!(times(&part), minutes(0..3));
        assert_eq!(
            part.segments,
            [
                segment(taji_tradestation::provider(), day(0), day(0) + SESSION),
                segment(taji_massive::provider(), day(0) + SESSION, day(2) + SESSION),
            ]
        );
        let batch = part.rows.batch().expect("rows");
        assert_eq!(
            taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::ADJUSTMENT),
            Some("split"),
            "Massive's, as a read of Massive alone states"
        );
    }

    /// 00:00 ET on `day` of `month`, 2026.
    fn midnight(month: i8, day: i8) -> i64 {
        jiff::civil::date(2026, month, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    }

    /// SPY 30m, Alpaca's Oct 26-27 and Yahoo's Oct 28-30 stored, each on its
    /// own basis, and Yahoo's corporate actions of SPY held, read unpinned at
    /// the default basis across their join (Yahoo keyless, Alpaca's key from
    /// the repo `.env`; read-only):
    ///
    /// ```text
    /// set -a; . <repo>/.env; set +a
    /// cargo test -p taji-trading --lib live_spy -- --ignored --nocapture
    /// ```
    #[tokio::test]
    #[ignore = "reads Alpaca (ALPACA_API_KEY/_SECRET) and Yahoo"]
    async fn live_spy_thirty_minutes_compose_alpaca_and_yahoo_at_the_default_basis() {
        let key = std::env::var("ALPACA_API_KEY").expect("ALPACA_API_KEY");
        let secret = std::env::var("ALPACA_API_SECRET").expect("ALPACA_API_SECRET");
        let env = crate::config::Env::Paper;
        let hosts: Vec<String> = (taji_alpaca::HOSTS.iter().copied())
            .chain([taji_alpaca::venue::trading_host(env)])
            .map(str::to_owned)
            .collect();
        let egress = taji_brokerage::egress::Egress::new();
        let login =
            crate::creds::admit_pair(&egress, "alpaca", "alpaca", env, &key, &secret, &hosts, &[]);
        let alpaca = taji_alpaca::AlpacaClient::new(
            login,
            taji_alpaca::PAPER_TRADING_URL,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        );
        let data = std::env::temp_dir().join(format!("compose-live-{}", std::process::id()));
        let worker = taji_python::Worker::direct(&taji_python::dev_home(), &[], &data);
        let yahoo = taji_yahoo::Client::new(worker.expect("a worker"));
        let (_tmp, store) = store();
        let hub = super::super::tests::yahoo_hub(yahoo, tokio::runtime::Handle::current(), store);
        hub.seat(taji_alpaca::provider(), Arc::new(alpaca));
        *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_yahoo::provider()];
        let now = taji_types::clock::now().as_second();
        let get = |from, to| Get {
            timeframe: Some(Timeframe::ThirtyMinute),
            ..ask_item("equity:SPY", from, to)
        };
        let spy: Subject = "equity:SPY".parse().expect("an item");
        let yahoo_pin = Policy {
            provider: Some(taji_yahoo::provider()),
            ..Policy::default()
        };
        let actions = (hub.get(
            &reference::actions_ask(&spy, midnight(10, 26), now),
            &yahoo_pin,
            now,
        ))
        .await
        .expect("yahoo's corporate actions")
        .expect("rows, no miss");
        println!("yahoo actions: {} rows", actions.parts[0].count);
        let join = midnight(10, 28);
        let mut stored = 0;
        for (provider, from, to) in [
            (taji_alpaca::provider(), midnight(10, 26), join),
            (taji_yahoo::provider(), join, midnight(10, 30) + 17 * 3_600),
        ] {
            let pinned = Policy {
                provider: Some(provider),
                ..Policy::default()
            };
            let answer = hub
                .get(&get(from, to), &pinned, now)
                .await
                .expect("read")
                .expect("rows, no miss");
            println!("{provider:?}: {} bars", answer.parts[0].count);
            stored += answer.parts[0].count;
        }
        let g = get(midnight(10, 26), midnight(10, 30) + 17 * 3_600);
        let part = read(&hub, &g).await.expect("composed across the join");
        println!(
            "composed: {} bars, segments {:?}",
            part.count, part.segments
        );
        let providers: Vec<ProviderId> = part.segments.iter().map(|s| s.provider).collect();
        assert_eq!(providers, [taji_alpaca::provider(), taji_yahoo::provider()]);
        assert_eq!(part.segments[0].to_utc, join);
        assert_eq!(part.count, stored, "the join drops and doubles no bar");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unpinned_bars_fall_past_not_listed() {
        use taji_brokerage::data_request::{CostClass, ProviderCap};
        use taji_plugin::Cx;
        use taji_plugin::vendor::{Facts, Seated, Source as PluginSource, Span};

        struct StandIn(&'static Facts, &'static [&'static str]);
        struct StandInBars(&'static str, &'static [&'static str]);
        struct Retract(&'static [&'static str]);
        impl Drop for Retract {
            fn drop(&mut self) {
                let _ = super::super::plugin::swap(self.0, &[]);
            }
        }

        impl HistoricalData for StandInBars {
            fn get_bars(
                &self,
                item: &Subject,
                _: Timeframe,
                start: i64,
                _: i64,
            ) -> Fut<'_, Vec<OHLCV>> {
                let key = item.key();
                if self.1.contains(&key.as_str()) {
                    let row = bar(start, 42);
                    Box::pin(async move { Ok(vec![row]) })
                } else {
                    let msg = format!("{} lists no {key}", self.0);
                    Box::pin(async move { Err(BrokerageError::NotFound(msg)) })
                }
            }

            fn get_bars_adjusted(
                &self,
                item: &Subject,
                tf: Timeframe,
                start: i64,
                end: i64,
                _: Adjustment,
            ) -> Fut<'_, Vec<OHLCV>> {
                self.get_bars(item, tf, start, end)
            }

            fn get_bars_session(
                &self,
                item: &Subject,
                tf: Timeframe,
                start: i64,
                end: i64,
                _: Adjustment,
                _: EquitySession,
            ) -> Fut<'_, Vec<OHLCV>> {
                self.get_bars(item, tf, start, end)
            }
        }

        #[async_trait::async_trait]
        impl PluginSource for StandIn {
            fn facts(&self) -> &'static Facts {
                self.0
            }

            fn seat(&self, _: &Cx) -> Option<Seated> {
                Some(Seated {
                    history: Some(Arc::new(StandInBars(self.0.id, self.1))),
                    live: None,
                    kept: true,
                })
            }

            async fn probe(&self, _: &Cx) -> Option<super::super::plugin::Plan> {
                None
            }

            async fn read(
                &self,
                _: &Cx,
                _: &super::super::products::Unit,
            ) -> Result<serde_json::Value, VendorError> {
                Ok(serde_json::Value::Null)
            }

            fn error(&self, item: &Subject, e: BrokerageError) -> VendorError {
                match e {
                    BrokerageError::NotFound(_) => VendorError::NotListed {
                        provider: ProviderId::from_wire(self.0.id).expect("provider"),
                        symbol: item.key(),
                    },
                    other => taji_plugin::vendor::vendor_error(other),
                }
            }
        }

        const CAP: ProviderCap = ProviderCap {
            classes: &[InstrumentClass::Index],
            intervals: &[Interval::Daily],
            first: &[],
            narrowed: &[],
            depth: &[],
            adjustments: &[Adjustment::Raw],
            volumeless: &[],
            cost: CostClass::Free,
            rate_per_min: 0,
            native: &[],
            clip_s: &[],
            basisless: false,
            forms_day: false,
        };
        static FACTS_A: Facts = Facts {
            id: "probe-bars-a",
            reads: &[(InstrumentClass::Index, DataProduct::Bars, Span::History)],
            bars_cap: Some(&CAP),
            permits: 2,
            ..Facts::NONE
        };
        static FACTS_B: Facts = Facts {
            id: "probe-bars-b",
            reads: &[(InstrumentClass::Index, DataProduct::Bars, Span::History)],
            bars_cap: Some(&CAP),
            permits: 2,
            ..Facts::NONE
        };

        let _table = super::super::plugin::TABLE.write().await;
        super::super::Vendors::default()
            .add(
                vec![
                    Arc::new(|| Arc::new(StandIn(&FACTS_A, &["$A", "$B"])) as _),
                    Arc::new(|| Arc::new(StandIn(&FACTS_B, &["$A", "$C"])) as _),
                ],
                Vec::new(),
                Vec::new(),
            )
            .expect("registered");
        let _retract = Retract(&["probe-bars-a", "probe-bars-b"]);
        let a = ProviderId::from_wire("probe-bars-a").expect("a");
        let b = ProviderId::from_wire("probe-bars-b").expect("b");
        let (_tmp, store) = store();
        let hub = Hub::sourced(
            Vec::new(),
            vec![
                Arc::new(StandIn(&FACTS_A, &["$A", "$B"])),
                Arc::new(StandIn(&FACTS_B, &["$A", "$C"])),
            ],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.reseat(a);
        hub.reseat(b);
        let (d0, d1, now) = (1_704_153_600, 1_704_153_600 + DAY, 1_704_153_600 + 2 * DAY);
        let ask = |sym: &str| Get {
            timeframe: Some(Timeframe::Daily),
            from: Some(d0),
            ..Get::new(DataProduct::Bars, vec![sym.parse().expect("index")], d1)
        };
        let got = hub
            .get(&ask("index:$C"), &Policy::default(), now)
            .await
            .expect("falls past not_listed")
            .expect("rows");
        assert_eq!(got.parts.len(), 1);
        assert_eq!(got.parts[0].provider, Some(b));
        assert_eq!(got.parts[0].count, 1);

        let nope = hub
            .get(&ask("index:$NOPE"), &Policy::default(), now)
            .await
            .expect("answer with missing")
            .expect("no miss");
        assert!(nope.parts.is_empty());
        assert!(matches!(
            &nope.missing[0].error,
            ReadError::NotListed { symbol, .. } if symbol == "$NOPE"
        ));
    }

    mod classes;
    mod vix;
}
