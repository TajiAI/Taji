//! How a resting order fills on one bar: the sim's
//! resting pass and the wire's order preview judge it here. A bar fills a
//! resting order, closed or (a future's, in the sim) still forming; the sim
//! judges an equity's on one live price, its side of the quote else the last
//! print, as a flat bar. A spread has no bars: its bar is its net quote sampled at
//! the minute ([`net_bar`]), which judges its entry ([`Model::NetMid`]) and
//! its exits ([`Model::SpreadStop`]).
//! A caller picks how a bar's path is read ([`Intrabar`]): `touch`, or
//! bounds that fill a market or stop at the bar's favourable or adverse
//! extreme, or that order a bracket's stop and take by the open's nearer
//! extreme; live, the sim and preview read `touch`.

use rust_decimal::{Decimal, RoundingStrategy};

use crate::InstrumentClass;
use crate::facts::Ticks;
use crate::intent::{self, GoodTill, NetPrice, OrderWord, Side, Tif, TifWord, Trail};
use crate::spread::NetQuote;

/// How an order executes: the words a bar judges.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Exec {
    Market,
    Limit(Decimal),
    Stop(Decimal),
    /// Rests a limit at `limit` once `stop` trades.
    StopLimit {
        stop: Decimal,
        limit: Decimal,
    },
    /// The closing auction: the session's last bar's close.
    Moc,
    /// The opening auction: the session's first bar's open.
    Moo,
    /// The closing auction where its limit admits the close.
    Loc(Decimal),
    /// The opening auction where its limit admits the open.
    Loo(Decimal),
    /// A stop `by` dollars (or `by` percent) off the best price since it was
    /// placed: the highest high for a sell, the lowest low for a buy.
    Trailing {
        by: Decimal,
        percent: bool,
    },
}

impl Exec {
    #[must_use]
    pub const fn word(self) -> OrderWord {
        match self {
            Exec::Market => OrderWord::Market,
            Exec::Limit(_) => OrderWord::Limit,
            Exec::Stop(_) => OrderWord::Stop,
            Exec::StopLimit { .. } => OrderWord::StopLimit,
            Exec::Moc => OrderWord::Moc,
            Exec::Moo => OrderWord::Moo,
            Exec::Loc(_) => OrderWord::Loc,
            Exec::Loo(_) => OrderWord::Loo,
            Exec::Trailing { .. } => OrderWord::TrailingStop,
        }
    }
}

/// The intent's words a bar judges; one no bar can judge (a tick trail,
/// MIT, LIT, MTL, the pre-open auction, a vol order) is `Err`.
impl TryFrom<&intent::Exec> for Exec {
    type Error = OrderWord;

    fn try_from(exec: &intent::Exec) -> Result<Self, OrderWord> {
        Ok(match *exec {
            intent::Exec::Market => Exec::Market,
            intent::Exec::Limit(p) => Exec::Limit(p),
            intent::Exec::Stop(p) => Exec::Stop(p),
            intent::Exec::StopLimit { stop, limit } => Exec::StopLimit { stop, limit },
            intent::Exec::Moc => Exec::Moc,
            intent::Exec::Moo => Exec::Moo,
            intent::Exec::Loc(p) => Exec::Loc(p),
            intent::Exec::Loo(p) => Exec::Loo(p),
            intent::Exec::TrailingStop(Trail::Amount(by)) => Exec::Trailing { by, percent: false },
            intent::Exec::TrailingStop(Trail::Percent(by)) => Exec::Trailing { by, percent: true },
            ref other => return Err(other.order_word()),
        })
    }
}

/// How a word fills.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "FillModel"))]
#[serde(rename_all = "snake_case")]
pub enum Model {
    /// A market order at the bar's open; a limit or stop on a touch of its
    /// price, at the open when the bar opens through it; a stop-limit rests
    /// its limit once its stop trades, working that bar only when it opened
    /// through the stop. A repriced order fills from the next bar by its
    /// word's model at the new price.
    Touch,
    /// The session's last bar's close.
    AuctionClose,
    /// The session's first bar's open.
    AuctionOpen,
    /// A group, as a venue that holds it whole does: the entry by `Touch`; from the next bar
    /// its exits by `Touch`, the stop when a bar touches both; one exit's
    /// fill cancels the other. That is the default; a caller's [`Intrabar`]
    /// picks otherwise ([`stop_first`]). The caller owns the group.
    Linked,
    /// A spread at its net, signed as [`NetQuote`] is (a credit negative):
    /// it fills at the net once the minute's net mid costs no more, whichever
    /// word the net carries.
    NetMid,
    /// A spread's exit tranche ([`spread_exit`]): its stop and take by
    /// `Touch` on the net bar read in the entry's word (a credit's net
    /// negated), filling at that net.
    SpreadStop,
}

impl Model {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Model::Touch => "touch",
            Model::AuctionClose => "auction_close",
            Model::AuctionOpen => "auction_open",
            Model::Linked => "linked",
            Model::NetMid => "net_mid",
            Model::SpreadStop => "spread_stop",
        }
    }
}

/// What the fill rules model: a seat's declared `(word, tif)` with no row
/// is `unmodeled`, which the caller refuses.
pub const REGISTRY: [(OrderWord, TifWord, Model); 20] = [
    (OrderWord::Market, TifWord::Day, Model::Touch),
    (OrderWord::Market, TifWord::Gtc, Model::Touch),
    (OrderWord::Limit, TifWord::Day, Model::Touch),
    (OrderWord::Limit, TifWord::Gtc, Model::Touch),
    (OrderWord::Stop, TifWord::Day, Model::Touch),
    (OrderWord::Stop, TifWord::Gtc, Model::Touch),
    (OrderWord::StopLimit, TifWord::Day, Model::Touch),
    (OrderWord::StopLimit, TifWord::Gtc, Model::Touch),
    (OrderWord::Moc, TifWord::Day, Model::AuctionClose),
    (OrderWord::Moo, TifWord::Day, Model::AuctionOpen),
    (OrderWord::Bracket, TifWord::Day, Model::Linked),
    (OrderWord::Bracket, TifWord::Gtc, Model::Linked),
    (OrderWord::Oto, TifWord::Day, Model::Linked),
    (OrderWord::Oto, TifWord::Gtc, Model::Linked),
    (OrderWord::Oco, TifWord::Day, Model::Linked),
    (OrderWord::Oco, TifWord::Gtc, Model::Linked),
    (OrderWord::MultiBracket, TifWord::Day, Model::Linked),
    (OrderWord::MultiBracket, TifWord::Gtc, Model::Linked),
    (OrderWord::MultiLeg, TifWord::Day, Model::NetMid),
    (OrderWord::SpreadStop, TifWord::Gtc, Model::SpreadStop),
];

/// How `(word, tif)` fills on `class`: its [`REGISTRY`] row, else the sim's:
/// Loo and Loc at their auctions, a limit, stop, stop-limit or trailing stop
/// by `Touch`, a spread by `NetMid` and its exits by `SpreadStop` under any
/// tif. `None`: no bar judges it, as MOC and MOO on a future, whose venues
/// run no auction.
#[must_use]
pub fn model(word: OrderWord, tif: TifWord, class: InstrumentClass) -> Option<Model> {
    if class == InstrumentClass::Future && matches!(word, OrderWord::Moc | OrderWord::Moo) {
        return None;
    }
    if let Some(row) = REGISTRY.iter().find(|r| r.0 == word && r.1 == tif) {
        return Some(row.2);
    }
    match (word, tif) {
        (OrderWord::Loo, TifWord::Day) => Some(Model::AuctionOpen),
        (OrderWord::Loc, TifWord::Day) => Some(Model::AuctionClose),
        (
            OrderWord::Limit | OrderWord::Stop | OrderWord::StopLimit | OrderWord::TrailingStop,
            _,
        ) => Some(Model::Touch),
        (OrderWord::MultiLeg, _) => Some(Model::NetMid),
        (OrderWord::SpreadStop, _) => Some(Model::SpreadStop),
        _ => None,
    }
}

/// A spread's minute: its net mid as one flat bar.
#[must_use]
pub fn net_bar(q: &NetQuote, open_at: i64) -> Bar {
    Bar {
        open_at,
        o: q.mid,
        h: q.mid,
        l: q.mid,
        c: q.mid,
        phase: Phase::Intra,
    }
}

/// A spread of `qty` combos resting at `net`: a limit at the signed net, a
/// buy for a debit and a sell for a credit, on the net's ladder `ticks`.
#[must_use]
pub fn spread_resting(
    net: &NetPrice,
    qty: Decimal,
    placed_at: i64,
    tif: TifWord,
    ticks: Option<&Ticks>,
) -> Resting {
    let px = net.signed();
    Resting {
        exec: Exec::Limit(px),
        side: if px < Decimal::ZERO {
            Side::Sell
        } else {
            Side::Buy
        },
        qty,
        placed_at,
        tif,
        expires_at: None,
        tick: grid_at(ticks, px),
        triggered: false,
        extreme: None,
    }
}

/// One leg of a spread's exit tranche: `exec` a `Stop` or a `Limit` (the
/// take) at an amount in the entry's word, on the closing side, a buy for a
/// credit, on the net's ladder `ticks`; judged by [`Model::SpreadStop`].
#[must_use]
pub fn spread_exit(
    net: &NetPrice,
    exec: Exec,
    qty: Decimal,
    placed_at: i64,
    ticks: Option<&Ticks>,
) -> Resting {
    let tick = match exec {
        Exec::Limit(px) | Exec::Stop(px) => grid_at(ticks, px),
        _ => Decimal::ZERO,
    };
    Resting {
        exec,
        side: if matches!(net, NetPrice::Credit(_)) {
            Side::Buy
        } else {
            Side::Sell
        },
        qty,
        placed_at,
        tif: TifWord::Gtc,
        expires_at: None,
        tick,
        triggered: false,
        extreme: None,
    }
}

/// One resting order as the judge reads it. Times are UTC seconds.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Resting {
    pub exec: Exec,
    pub side: Side,
    pub qty: Decimal,
    pub placed_at: i64,
    pub tif: TifWord,
    /// [`expires_at`], computed once at place.
    pub expires_at: Option<i64>,
    /// What a price is rounded to; 0 leaves it as it is.
    pub tick: Decimal,
    /// A stop-limit's stop has traded: the limit rule alone from here.
    pub triggered: bool,
    /// A trailing stop's best price so far.
    pub extreme: Option<Decimal>,
}

/// One 1m bar, closed or forming. An auction word fills only on its phase.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bar {
    /// UTC seconds.
    pub open_at: i64,
    pub o: Decimal,
    pub h: Decimal,
    pub l: Decimal,
    pub c: Decimal,
    pub phase: Phase,
}

/// Where a bar sits in its session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Intra,
    /// The session's first bar.
    SessionOpen,
    /// The session's last bar.
    SessionClose,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Fill { price: Decimal },
    Expire,
    Working,
}

/// [`Resting::tick`] at `px` on `ticks`, 0 for no ladder.
#[must_use]
pub fn grid_at(ticks: Option<&Ticks>, px: Decimal) -> Decimal {
    ticks.map_or(Decimal::ZERO, |ticks| ticks.at(px))
}

/// When an unfilled order stops working, `None` never: an equity's or
/// option's Day (and Ioc/Fok) at the close of the first session closing after
/// `placed_at`, a future's at the first weekday 17:00 ET after it (exchange
/// holidays not modelled), Gtd at its date's close or its instant, Gtc
/// never; a pair, an index or a currency never.
#[must_use]
pub fn expires_at(
    class: InstrumentClass,
    tif: Tif,
    placed_at: jiff::Timestamp,
) -> Option<jiff::Timestamp> {
    let future = matches!(
        class,
        InstrumentClass::Future | InstrumentClass::FutureOption
    );
    if !future && !matches!(class, InstrumentClass::Equity | InstrumentClass::Option) {
        return None;
    }
    let close = |date: jiff::civil::Date| {
        if future {
            crate::calendar::et_wall_instant(date, 17, 0)
        } else {
            crate::calendar::session_end_utc(date)
        }
    };
    match tif {
        Tif::Gtc => None,
        Tif::Gtd(GoodTill::Date(date)) => close(date),
        Tif::Gtd(GoodTill::At(at)) => Some(at),
        // `Dtc`, `Gtx`, `Minutes` and the broker-specific forms end as a Day order does.
        Tif::Day
        | Tif::Ioc
        | Tif::Fok
        | Tif::Dtc
        | Tif::Gtx
        | Tif::Minutes
        | Tif::EndOfWeek
        | Tif::EndOfMonth
        | Tif::NextEndOfMonth => {
            let ny = jiff::tz::TimeZone::get("America/New_York").ok()?;
            let start = placed_at.to_zoned_datetime(ny).date();
            (0..14)
                .filter_map(|days| start.checked_add(jiff::Span::new().days(days)).ok())
                .filter(|date| {
                    !future
                        || !matches!(
                            date.weekday(),
                            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                        )
                })
                .filter_map(close)
                .find(|end| *end > placed_at)
        }
    }
}

/// How a caller reads the path inside one bar. `Touch` is [`Model::Touch`]
/// as written; `Best` fills a market at its side's favourable extreme and
/// lets a bracket's take fill before its stop; `Worst` fills a market and a
/// stop at the adverse extreme, a limit only once traded through, and a
/// bracket's stop first; `Path` reads open, the nearer extreme (the low on
/// a tie), the farther, the close, to order a bracket's stop and take.
/// `Best` and `Worst` are bounds: they ignore the open-through order `Path`
/// respects.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intrabar {
    #[default]
    Touch,
    Best,
    Path,
    Worst,
}

impl Intrabar {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Intrabar::Touch => "touch",
            Intrabar::Best => "best",
            Intrabar::Path => "path",
            Intrabar::Worst => "worst",
        }
    }
}

impl std::str::FromStr for Intrabar {
    type Err = String;

    fn from_str(w: &str) -> Result<Self, String> {
        Ok(match w {
            "touch" => Intrabar::Touch,
            "best" => Intrabar::Best,
            "path" => Intrabar::Path,
            "worst" => Intrabar::Worst,
            _ => return Err(format!("fill {w}: one of touch best path worst")),
        })
    }
}

/// Whether a bracket's stop fills before its take when `bar` reaches both,
/// `buy` the exits' side (a buy closes a short, its stop above).
#[must_use]
pub fn stop_first(fill: Intrabar, buy: bool, stop: Decimal, take: Decimal, bar: &Bar) -> bool {
    match fill {
        Intrabar::Touch | Intrabar::Worst => true,
        Intrabar::Best => false,
        Intrabar::Path => {
            let (o, h, l) = (bar.o, bar.h, bar.l);
            if (!buy && o <= stop) || (buy && o >= stop) {
                return true;
            }
            if (!buy && o >= take) || (buy && o <= take) {
                return false;
            }
            let high_first = h - o < o - l;
            high_first == buy
        }
    }
}

/// [`judge_by`] under `Touch`.
#[must_use]
#[inline(always)]
pub fn judge(model: Model, r: &mut Resting, bar: &Bar) -> Verdict {
    judge_by(Intrabar::Touch, model, r, bar)
}

/// `r` on `bar` by `model`, `Touch` and `Linked` read by `fill`. `r`
/// carries what a bar folds in across bars (a stop-limit's trigger, a
/// trailing stop's extreme), each only ever moving toward a fill, so
/// judging a forming minute again as it grows answers as the first
/// judgement did or fills. The caller admits the bar (its session, after
/// placement) and owns a group's mechanics.
#[must_use]
// Inlined into the per-bar loop: 4.07 → 3.75 s on a 4-thread bench.
#[inline(always)]
pub fn judge_by(fill: Intrabar, model: Model, r: &mut Resting, bar: &Bar) -> Verdict {
    if r.expires_at.is_some_and(|end| bar.open_at >= end) {
        return Verdict::Expire;
    }
    let buy = r.side == Side::Buy;
    let px = match model {
        Model::AuctionClose => match (r.exec, bar.phase) {
            (Exec::Moc, Phase::SessionClose) => Some(bar.c),
            (Exec::Loc(limit), Phase::SessionClose) => {
                return admitted(buy, limit, bar.c, r.tick);
            }
            _ => None,
        },
        Model::AuctionOpen => match (r.exec, bar.phase) {
            (Exec::Moo, Phase::SessionOpen) => Some(bar.o),
            (Exec::Loo(limit), Phase::SessionOpen) => {
                return admitted(buy, limit, bar.o, r.tick);
            }
            _ => None,
        },
        Model::Touch | Model::Linked => touch(fill, r, buy, bar),
        Model::NetMid => match r.exec {
            Exec::Limit(net) => (bar.c <= net).then_some(net),
            _ => None,
        },
        Model::SpreadStop => {
            let net = if buy { -bar.c } else { bar.c };
            let flat = Bar {
                o: net,
                h: net,
                l: net,
                c: net,
                ..*bar
            };
            touch(Intrabar::Touch, r, buy, &flat)
        }
    };
    match px {
        Some(px) => Verdict::Fill {
            price: on_tick(px, r.tick).unwrap_or(px),
        },
        None if matches!(r.tif, TifWord::Ioc | TifWord::Fok) => Verdict::Expire,
        None => Verdict::Working,
    }
}

#[inline(always)]
fn touch(fill: Intrabar, r: &mut Resting, buy: bool, bar: &Bar) -> Option<Decimal> {
    // A buy's favourable extreme is the low, its adverse the high.
    let (good, bad) = if buy { (bar.l, bar.h) } else { (bar.h, bar.l) };
    let limit = |p| {
        if fill != Intrabar::Worst {
            reach(!buy, p, bar)
        } else if (buy && bar.o < p) || (!buy && bar.o > p) {
            Some(bar.o)
        } else {
            ((buy && bar.l < p) || (!buy && bar.h > p)).then_some(p)
        }
    };
    let stop = |p| {
        let px = reach(buy, p, bar)?;
        Some(if fill == Intrabar::Worst { bad } else { px })
    };
    match r.exec {
        Exec::Market => Some(match fill {
            Intrabar::Best => good,
            Intrabar::Worst => bad,
            Intrabar::Touch | Intrabar::Path => bar.o,
        }),
        Exec::Limit(p) => limit(p),
        Exec::Stop(p) => stop(p),
        Exec::StopLimit { limit: p, .. } if r.triggered => limit(p),
        Exec::StopLimit { stop, limit: p } => {
            reach(buy, stop, bar)?;
            r.triggered = true;
            let opened = if buy { bar.o >= stop } else { bar.o <= stop };
            if opened { limit(p) } else { None }
        }
        Exec::Trailing { by, percent } => {
            let extreme = match (buy, r.extreme) {
                (false, Some(held)) => held.max(bar.h),
                (true, Some(held)) => held.min(bar.l),
                (false, None) => bar.h,
                (true, None) => bar.l,
            };
            r.extreme = Some(extreme);
            // Past `Decimal`'s range the stop is never reached: it rests.
            let offset = if percent {
                extreme.checked_mul(by)?.checked_div(Decimal::ONE_HUNDRED)?
            } else {
                by
            };
            let at = if buy {
                extreme.checked_add(offset)?
            } else {
                extreme.checked_sub(offset)?
            };
            stop(on_tick(at, r.tick)?)
        }
        Exec::Moc | Exec::Moo | Exec::Loc(_) | Exec::Loo(_) => None,
    }
}

/// An auction limit at `limit` against the cross `px`: filled there, else expired.
#[inline]
fn admitted(buy: bool, limit: Decimal, px: Decimal, tick: Decimal) -> Verdict {
    if (buy && px <= limit) || (!buy && px >= limit) {
        Verdict::Fill {
            price: on_tick(px, tick).unwrap_or(px),
        }
    } else {
        Verdict::Expire
    }
}

/// `p` reached from below (`up`: a buy's stop, a sell's limit) or from above
/// (a buy's limit, a sell's stop): at the open when the bar opens through it,
/// else at `p` on a touch.
#[inline(always)]
fn reach(up: bool, p: Decimal, bar: &Bar) -> Option<Decimal> {
    let (through, touched) = if up {
        (bar.o >= p, bar.h >= p)
    } else {
        (bar.o <= p, bar.l <= p)
    };
    if through {
        Some(bar.o)
    } else {
        touched.then_some(p)
    }
}

/// `px` on the `tick` grid, a half tick away from zero; a price already on
/// it as it is; `None` where its ticks pass `Decimal`'s range.
#[inline]
fn on_tick(px: Decimal, tick: Decimal) -> Option<Decimal> {
    if tick <= Decimal::ZERO || px.checked_rem(tick)?.is_zero() {
        return Some(px);
    }
    px.checked_div(tick)?
        .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
        .checked_mul(tick)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_704_205_800;

    fn d(x: &str) -> Decimal {
        x.parse().unwrap()
    }

    /// Exact by `px`'s round trip: each literal has under 15 digits.
    fn bar(k: i64, b: [f64; 4]) -> Bar {
        let [o, h, l, c] = b.map(|x| taji_types::px::from_f64(x).unwrap());
        Bar {
            open_at: T0 + 60 * k,
            o,
            h,
            l,
            c,
            phase: Phase::Intra,
        }
    }

    fn resting(exec: Exec, side: Side, tif: TifWord) -> Resting {
        Resting {
            exec,
            side,
            qty: Decimal::ONE,
            placed_at: T0,
            tif,
            expires_at: None,
            tick: d("0.01"),
            triggered: false,
            extreme: None,
        }
    }

    /// `exec` bought (or sold) by `(word, tif)`'s model over `bars`: the
    /// first verdict that is not `Working`, with its bar.
    fn first(
        word: OrderWord,
        tif: TifWord,
        exec: Exec,
        side: Side,
        bars: &[Bar],
    ) -> Option<(i64, Verdict)> {
        let model = model(word, tif, InstrumentClass::Equity).expect("a row");
        let mut r = resting(exec, side, tif);
        bars.iter()
            .map(|b| (b.open_at, judge(model, &mut r, b)))
            .find(|(_, v)| *v != Verdict::Working)
    }

    const BARS: [[f64; 4]; 3] = [
        [100.0, 101.0, 99.0, 100.0],
        [100.0, 102.0, 99.5, 101.0],
        [101.0, 101.5, 100.5, 101.2],
    ];

    fn bars() -> Vec<Bar> {
        (0..).zip(BARS).map(|(k, b)| bar(k, b)).collect()
    }

    fn fill(price: &str) -> Verdict {
        Verdict::Fill { price: d(price) }
    }

    #[test]
    fn row_market() {
        for tif in [TifWord::Day, TifWord::Gtc] {
            let got = first(OrderWord::Market, tif, Exec::Market, Side::Buy, &bars());
            assert_eq!(got, Some((T0, fill("100.0"))));
        }
    }

    #[test]
    fn row_limit() {
        for tif in [TifWord::Day, TifWord::Gtc] {
            let got = first(
                OrderWord::Limit,
                tif,
                Exec::Limit(d("99.6")),
                Side::Buy,
                &bars()[1..],
            );
            assert_eq!(got, Some((T0 + 60, fill("99.6"))), "a touch");
            let got = first(
                OrderWord::Limit,
                tif,
                Exec::Limit(d("100.5")),
                Side::Buy,
                &bars(),
            );
            assert_eq!(got, Some((T0, fill("100.0"))), "opened through: the open");
            let got = first(
                OrderWord::Limit,
                tif,
                Exec::Limit(d("90.0")),
                Side::Buy,
                &bars(),
            );
            assert_eq!(got, None);
        }
    }

    #[test]
    fn row_stop() {
        for tif in [TifWord::Day, TifWord::Gtc] {
            let got = first(
                OrderWord::Stop,
                tif,
                Exec::Stop(d("101.8")),
                Side::Buy,
                &bars(),
            );
            assert_eq!(got, Some((T0 + 60, fill("101.8"))));
            let got = first(
                OrderWord::Stop,
                tif,
                Exec::Stop(d("99.5")),
                Side::Buy,
                &bars(),
            );
            assert_eq!(got, Some((T0, fill("100.0"))), "opened through: the open");
            let got = first(
                OrderWord::Stop,
                tif,
                Exec::Stop(d("99.2")),
                Side::Sell,
                &bars(),
            );
            assert_eq!(got, Some((T0, fill("99.2"))));
        }
    }

    /// The stop trades inside bar 1, so the limit rests from bar 2, which
    /// opens at it; a bar that opens through the stop works the limit itself
    /// (the SDK's trigger-bar case).
    #[test]
    fn row_stop_limit() {
        for tif in [TifWord::Day, TifWord::Gtc] {
            let sl = Exec::StopLimit {
                stop: d("101.8"),
                limit: d("101.0"),
            };
            let got = first(OrderWord::StopLimit, tif, sl, Side::Buy, &bars());
            assert_eq!(got, Some((T0 + 120, fill("101.0"))));
            let gap = [bar(0, [103.0, 104.0, 102.5, 103.5])];
            let sl = Exec::StopLimit {
                stop: d("102.5"),
                limit: d("103.0"),
            };
            let got = first(OrderWord::StopLimit, tif, sl, Side::Buy, &gap);
            assert_eq!(got, Some((T0, fill("103.0"))), "opened through");
            let sl = Exec::StopLimit {
                stop: d("101.0"),
                limit: d("102.0"),
            };
            let gap = [
                bar(0, [105.0, 106.0, 101.0, 104.0]),
                bar(1, [104.0, 104.0, 101.0, 102.0]),
            ];
            let got = first(OrderWord::StopLimit, tif, sl, Side::Buy, &gap);
            assert_eq!(
                got,
                Some((T0, fill("102.0"))),
                "gapped past the limit, back to it"
            );
        }
    }

    #[test]
    fn row_moc() {
        let mut last = bar(2, BARS[2]);
        assert_eq!(
            first(OrderWord::Moc, TifWord::Day, Exec::Moc, Side::Buy, &bars()),
            None
        );
        last.phase = Phase::SessionClose;
        let got = first(OrderWord::Moc, TifWord::Day, Exec::Moc, Side::Buy, &[last]);
        assert_eq!(got, Some((T0 + 120, fill("101.2"))));
    }

    #[test]
    fn row_moo() {
        let mut open = bar(0, [103.0, 104.0, 102.5, 103.5]);
        assert_eq!(
            first(OrderWord::Moo, TifWord::Day, Exec::Moo, Side::Buy, &[open]),
            None
        );
        open.phase = Phase::SessionOpen;
        let got = first(OrderWord::Moo, TifWord::Day, Exec::Moo, Side::Buy, &[open]);
        assert_eq!(got, Some((T0, fill("103.0"))));
    }

    /// A group's every leg is judged as its word is: the entry, then the
    /// exits, one at a time.
    #[test]
    fn rows_linked() {
        for word in [
            OrderWord::Bracket,
            OrderWord::Oto,
            OrderWord::Oco,
            OrderWord::MultiBracket,
        ] {
            for tif in [TifWord::Day, TifWord::Gtc] {
                assert_eq!(
                    model(word, tif, InstrumentClass::Equity),
                    Some(Model::Linked)
                );
                let take = first(word, tif, Exec::Limit(d("101.3")), Side::Sell, &bars()[1..]);
                assert_eq!(take, Some((T0 + 60, fill("101.3"))), "{word:?}");
                let stop = first(word, tif, Exec::Stop(d("99.6")), Side::Sell, &bars()[1..]);
                assert_eq!(stop, Some((T0 + 60, fill("99.6"))), "{word:?}");
            }
        }
    }

    /// Every registry row is modelled by its own model, and the sim's words
    /// beyond it.
    #[test]
    fn the_registry_and_the_sims_rows() {
        for (word, tif, m) in REGISTRY {
            assert_eq!(model(word, tif, InstrumentClass::Equity), Some(m));
        }
        let c = InstrumentClass::Equity;
        assert_eq!(
            model(OrderWord::Loc, TifWord::Day, c),
            Some(Model::AuctionClose)
        );
        assert_eq!(
            model(OrderWord::Loo, TifWord::Day, c),
            Some(Model::AuctionOpen)
        );
        assert_eq!(
            model(OrderWord::TrailingStop, TifWord::Day, c),
            Some(Model::Touch)
        );
        assert_eq!(model(OrderWord::Limit, TifWord::Ioc, c), Some(Model::Touch));
        assert_eq!(model(OrderWord::Moc, TifWord::Gtc, c), None);
    }

    /// A futures venue runs no auction: MOC and MOO on a future are unmodeled.
    #[test]
    fn a_future_has_no_auction() {
        let f = InstrumentClass::Future;
        assert_eq!(model(OrderWord::Moc, TifWord::Day, f), None);
        assert_eq!(model(OrderWord::Moo, TifWord::Day, f), None);
        assert_eq!(
            model(OrderWord::Market, TifWord::Day, f),
            Some(Model::Touch)
        );
    }

    /// A spread fills at its net once the net mid costs no more: a debit at
    /// 1.00 rests on a 1.05 mid and fills on 0.95; a credit of 1.20 (signed
    /// -1.20) rests on a 1.10 credit and fills on 1.30, both at the net.
    #[test]
    fn row_net_mid() {
        assert_eq!(
            model(OrderWord::MultiLeg, TifWord::Day, InstrumentClass::Option),
            Some(Model::NetMid)
        );
        let at = |mid: i64| {
            net_bar(
                &NetQuote {
                    bid: Decimal::new(mid - 5, 2),
                    ask: Decimal::new(mid + 5, 2),
                    mid: Decimal::new(mid, 2),
                    ts: jiff::Timestamp::from_second(T0).unwrap(),
                },
                T0,
            )
        };
        for (net, side, rests, fills, price) in [
            (NetPrice::Debit(Decimal::ONE), Side::Buy, 105, 95, "1.0"),
            (
                NetPrice::Credit(Decimal::new(120, 2)),
                Side::Sell,
                -110,
                -130,
                "-1.2",
            ),
        ] {
            let mut r = spread_resting(&net, Decimal::ONE, T0, TifWord::Day, None);
            assert_eq!(r.side, side);
            assert_eq!(judge(Model::NetMid, &mut r, &at(rests)), Verdict::Working);
            assert_eq!(judge(Model::NetMid, &mut r, &at(fills)), fill(price));
        }
    }

    /// A credit of 1.20 stopped at 2.40 and taken at 0.60: the stop fills on
    /// a 2.50 credit net (signed -2.50) at 2.50, the take on 0.55; a debit of
    /// 1.00's stop at 0.50 on a 0.45 net. Between them each works.
    #[test]
    fn row_spread_stop() {
        assert_eq!(
            model(OrderWord::SpreadStop, TifWord::Gtc, InstrumentClass::Option),
            Some(Model::SpreadStop)
        );
        let at = |mid: i64| {
            net_bar(
                &NetQuote {
                    bid: Decimal::new(mid - 5, 2),
                    ask: Decimal::new(mid + 5, 2),
                    mid: Decimal::new(mid, 2),
                    ts: jiff::Timestamp::from_second(T0).unwrap(),
                },
                T0,
            )
        };
        let credit = NetPrice::Credit(Decimal::new(120, 2));
        let debit = NetPrice::Debit(Decimal::ONE);
        for (net, exec, works, fills, price) in [
            (&credit, Exec::Stop(d("2.4")), -200, -250, "2.5"),
            (&credit, Exec::Limit(d("0.6")), -100, -55, "0.55"),
            (&debit, Exec::Stop(d("0.5")), 80, 45, "0.45"),
            (&debit, Exec::Limit(d("2.0")), 150, 210, "2.1"),
        ] {
            let mut r = spread_exit(net, exec, Decimal::ONE, T0, None);
            let m = Model::SpreadStop;
            assert_eq!(judge(m, &mut r, &at(works)), Verdict::Working, "{exec:?}");
            assert_eq!(judge(m, &mut r, &at(fills)), fill(price), "{exec:?}");
        }
    }

    #[test]
    fn loc_and_loo_fill_at_the_cross_inside_their_limit_else_expire() {
        let mut close = bar(0, [100.0, 100.0, 100.0, 100.0]);
        close.phase = Phase::SessionClose;
        let mut open = close;
        open.phase = Phase::SessionOpen;
        let at = |exec, side, b: Bar, m| judge(m, &mut resting(exec, side, TifWord::Day), &b);
        let m = Model::AuctionClose;
        assert_eq!(
            at(Exec::Loc(d("101.0")), Side::Buy, close, m),
            fill("100.0")
        );
        assert_eq!(
            at(Exec::Loc(d("101.0")), Side::Sell, close, m),
            Verdict::Expire
        );
        assert_eq!(
            at(Exec::Loc(d("101.0")), Side::Buy, open, m),
            Verdict::Working
        );
        let m = Model::AuctionOpen;
        assert_eq!(at(Exec::Loo(d("99.0")), Side::Sell, open, m), fill("100.0"));
        assert_eq!(
            at(Exec::Loo(d("99.0")), Side::Buy, open, m),
            Verdict::Expire
        );
    }

    /// A trailing stop follows the extreme and trades when a bar reaches the
    /// stop that sets: by dollars on a sell, by percent on a buy, where a gap
    /// past it fills at the open. A re-judge of a bar answers as the first.
    #[test]
    fn a_trailing_stop_follows_the_extreme_then_fills() {
        for (side, by, percent, bars, price) in [
            (
                Side::Sell,
                "2.0",
                false,
                [
                    [100.0, 101.0, 100.0, 101.0],
                    [104.0, 105.0, 104.0, 105.0],
                    [104.0, 104.0, 102.0, 102.0],
                ],
                "103.0",
            ),
            (
                Side::Buy,
                "10.0",
                true,
                [
                    [100.0, 101.0, 100.0, 100.0],
                    [95.0, 95.0, 90.0, 91.0],
                    [100.0, 101.0, 100.0, 101.0],
                ],
                "100.0",
            ),
        ] {
            let by = d(by);
            let mut r = resting(Exec::Trailing { by, percent }, side, TifWord::Day);
            for (k, b) in (0..).zip(bars) {
                let b = bar(k, b);
                let v = judge(Model::Touch, &mut r, &b);
                assert_eq!(judge(Model::Touch, &mut r.clone(), &b), v, "bar {k}");
                if k < 2 {
                    assert_eq!(v, Verdict::Working, "{side:?} bar {k}");
                } else {
                    assert_eq!(v, fill(price), "{side:?}");
                }
            }
        }
    }

    #[test]
    fn ioc_and_fok_expire_on_the_first_bar_they_do_not_fill_on() {
        for tif in [TifWord::Ioc, TifWord::Fok] {
            let mut r = resting(Exec::Limit(d("99.0")), Side::Buy, tif);
            let miss = bar(0, [100.0, 101.0, 100.0, 100.0]);
            assert_eq!(judge(Model::Touch, &mut r, &miss), Verdict::Expire);
            let hit = bar(0, [100.0, 101.0, 98.0, 99.0]);
            assert_eq!(judge(Model::Touch, &mut r, &hit), fill("99.0"));
        }
    }

    #[test]
    fn a_bar_at_or_past_the_expiry_expires_it() {
        let mut r = resting(Exec::Limit(d("99.0")), Side::Buy, TifWord::Day);
        r.expires_at = Some(T0 + 60);
        let through = [100.0, 101.0, 90.0, 95.0];
        assert_eq!(
            judge(Model::Touch, &mut r, &bar(1, through)),
            Verdict::Expire
        );
        assert_eq!(judge(Model::Touch, &mut r, &bar(0, through)), fill("99.0"));
    }

    /// A price off the grid rounds to it; one on it keeps its digits.
    #[test]
    fn prices_round_to_the_tick() {
        let mut r = resting(
            Exec::Trailing {
                by: d("1.0"),
                percent: true,
            },
            Side::Sell,
            TifWord::Day,
        );
        // High 99.99: the stop 98.9901 rounds to 98.99, which the low reaches.
        let v = judge(Model::Touch, &mut r, &bar(0, [99.5, 99.99, 98.0, 98.5]));
        assert_eq!(v, fill("98.99"));
        assert_eq!(on_tick(d("0.30"), d("0.1")).unwrap().to_string(), "0.30");
    }

    #[test]
    fn a_day_order_expires_at_its_classes_close() {
        let placed: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let at = |class| expires_at(class, Tif::Day, placed).map(|t| t.to_string());
        assert_eq!(
            at(InstrumentClass::Equity).as_deref(),
            Some("2026-07-06T20:00:00Z")
        );
        assert_eq!(
            at(InstrumentClass::Future).as_deref(),
            Some("2026-07-06T21:00:00Z")
        );
        assert_eq!(at(InstrumentClass::Crypto), None);
        assert_eq!(expires_at(InstrumentClass::Equity, Tif::Gtc, placed), None);
    }

    #[test]
    fn the_intents_exec_converts() {
        let e = intent::Exec::TrailingStop(Trail::Percent(Decimal::new(15, 1)));
        assert_eq!(
            Exec::try_from(&e),
            Ok(Exec::Trailing {
                by: d("1.5"),
                percent: true
            })
        );
        assert_eq!(Exec::try_from(&intent::Exec::Mtl), Err(OrderWord::Mtl));
    }

    /// Each mode's price for `exec` on `side` on one bar (100 / 102 / 98 / 101).
    fn by(fill: Intrabar, exec: Exec, side: Side) -> Verdict {
        let mut r = resting(exec, side, TifWord::Day);
        judge_by(
            fill,
            Model::Touch,
            &mut r,
            &bar(0, [100.0, 102.0, 98.0, 101.0]),
        )
    }

    const MODES: [Intrabar; 4] = [
        Intrabar::Touch,
        Intrabar::Best,
        Intrabar::Path,
        Intrabar::Worst,
    ];

    #[test]
    fn each_mode_prices_a_market_limit_and_stop() {
        let at = |exec, side| MODES.map(|m| by(m, exec, side));
        let w = Verdict::Working;
        let f = fill;
        assert_eq!(
            at(Exec::Market, Side::Buy),
            [f("100"), f("98"), f("100"), f("102")]
        );
        assert_eq!(
            at(Exec::Market, Side::Sell),
            [f("100"), f("102"), f("100"), f("98")]
        );
        assert_eq!(at(Exec::Limit(d("99")), Side::Buy), [f("99"); 4]);
        assert_eq!(at(Exec::Limit(d("101")), Side::Sell), [f("101"); 4]);
        // Touched at its price: `worst` waits for a trade through it.
        assert_eq!(
            at(Exec::Limit(d("98")), Side::Buy),
            [f("98"), f("98"), f("98"), w]
        );
        assert_eq!(
            at(Exec::Limit(d("102")), Side::Sell),
            [f("102"), f("102"), f("102"), w]
        );
        // Opened through: the open.
        assert_eq!(at(Exec::Limit(d("101")), Side::Buy), [f("100"); 4]);
        assert_eq!(at(Exec::Limit(d("99")), Side::Sell), [f("100"); 4]);
        assert_eq!(
            at(Exec::Stop(d("101")), Side::Buy),
            [f("101"), f("101"), f("101"), f("102")]
        );
        assert_eq!(
            at(Exec::Stop(d("99")), Side::Sell),
            [f("99"), f("99"), f("99"), f("98")]
        );
        assert_eq!(
            at(Exec::Stop(d("99")), Side::Buy),
            [f("100"), f("100"), f("100"), f("102")]
        );
    }

    #[test]
    fn a_mode_parses_its_word() {
        for m in MODES {
            assert_eq!(m.word().parse::<Intrabar>(), Ok(m));
        }
        assert_eq!(
            "close".parse::<Intrabar>(),
            Err("fill close: one of touch best path worst".to_owned())
        );
        assert_eq!(Intrabar::default(), Intrabar::Touch);
    }

    #[test]
    fn stop_first_orders_a_brackets_exits() {
        let near_high = bar(0, [100.0, 101.0, 96.0, 100.0]);
        let near_low = bar(0, [100.0, 104.0, 99.0, 100.0]);
        let tie = bar(0, [100.0, 102.0, 98.0, 100.0]);
        // A long's exits sell: stop 95 below, take 105 above.
        let sell = |fill, b: &Bar| stop_first(fill, false, d("95"), d("105"), b);
        // A short's exits buy: stop 105 above, take 95 below.
        let buy = |fill, b: &Bar| stop_first(fill, true, d("105"), d("95"), b);
        for b in [&near_high, &near_low] {
            assert!(sell(Intrabar::Touch, b) && sell(Intrabar::Worst, b));
            assert!(!sell(Intrabar::Best, b));
            assert!(buy(Intrabar::Touch, b) && buy(Intrabar::Worst, b));
            assert!(!buy(Intrabar::Best, b));
        }
        assert!(!sell(Intrabar::Path, &near_high));
        assert!(sell(Intrabar::Path, &near_low));
        assert!(buy(Intrabar::Path, &near_high));
        assert!(!buy(Intrabar::Path, &near_low));
        assert!(sell(Intrabar::Path, &tie), "a tie: the low first");
        assert!(!buy(Intrabar::Path, &tie), "a tie: the low first");
        // Opened through the stop: the stop, wherever the extremes sit.
        assert!(stop_first(
            Intrabar::Path,
            false,
            d("101"),
            d("105"),
            &near_high
        ));
        assert!(stop_first(
            Intrabar::Path,
            true,
            d("99"),
            d("95"),
            &near_low
        ));
        // Opened through the take: the take.
        assert!(!stop_first(
            Intrabar::Path,
            false,
            d("95"),
            d("99"),
            &near_low
        ));
        assert!(!stop_first(
            Intrabar::Path,
            true,
            d("105"),
            d("101"),
            &near_high
        ));
    }

    fn resting_at(exec: Exec, side: Side, tick: &str) -> Resting {
        Resting {
            tick: d(tick),
            ..resting(exec, side, TifWord::Day)
        }
    }

    fn flat(o: &str, h: &str, l: &str, c: &str) -> Bar {
        Bar {
            open_at: T0,
            o: d(o),
            h: d(h),
            l: d(l),
            c: d(c),
            phase: Phase::Intra,
        }
    }

    /// A spread's limit fills on a net mid at its price, never one past it.
    #[test]
    fn a_net_limit_fills_at_its_price_exactly() {
        let at = |c: &str| {
            let mut r = resting_at(Exec::Limit(d("1.20")), Side::Buy, "0");
            judge(Model::NetMid, &mut r, &flat(c, c, c, c))
        };
        // f64: Fill { price: 1.2 }
        assert_eq!(at("1.20"), fill("1.20"));
        // f64: Fill { price: 1.2 }
        assert_eq!(at("1.200000001"), Verdict::Working);
    }

    #[test]
    fn on_tick_is_exact() {
        // f64: 98.99 100.05 100.1 7.0
        assert_eq!(
            [
                on_tick(d("98.99"), d("0.01")),
                on_tick(d("100.051"), d("0.05")),
                on_tick(d("100.075"), d("0.05")),
                on_tick(d("7"), Decimal::ZERO),
            ],
            [d("98.99"), d("100.05"), d("100.10"), d("7")].map(Some)
        );
    }

    /// The trailing stop is the exact decimal off its extreme, on no tick.
    #[test]
    fn a_trail_has_no_float_noise() {
        let by =
            |by: &str, percent| resting_at(Exec::Trailing { by: d(by), percent }, Side::Sell, "0");
        // f64: Fill { price: 123.07965 }
        assert_eq!(
            judge(
                Model::Touch,
                &mut by("0.3", true),
                &flat("123.45", "123.45", "100", "110")
            ),
            fill("123.07965")
        );
        // f64: Fill { price: 0.22999999999999998 }
        assert_eq!(
            judge(
                Model::Touch,
                &mut by("0.07", false),
                &flat("0.30", "0.30", "0.1", "0.2")
            ),
            fill("0.23")
        );
    }

    /// A trail whose offset passes `Decimal`'s range never reaches: it rests.
    #[test]
    fn an_absurd_trail_rests() {
        let mut r = resting_at(
            Exec::Trailing {
                by: d("1000000000000000000000000000"),
                percent: true,
            },
            Side::Sell,
            "0",
        );
        // f64: Working
        assert_eq!(
            judge(Model::Touch, &mut r, &flat("100000", "100000", "1", "2")),
            Verdict::Working
        );
    }

    /// A trail amount whose stop's ticks pass `Decimal`'s range rests, no
    /// panic. Only a stop off a tick that does not divide 1 can get there.
    #[test]
    fn an_absurd_trail_amount_rests() {
        let mut r = resting_at(
            Exec::Trailing {
                by: d("70000000000000000000000000001"),
                percent: false,
            },
            Side::Sell,
            "0.03",
        );
        // f64: Working
        assert_eq!(
            judge(Model::Touch, &mut r, &flat("100000", "100000", "1", "2")),
            Verdict::Working
        );
    }
}
