//! `taji-gex`: dealer exposure from the hub's `chains`, as four feature products
//! (`levels`, `strikes`, `curve`, `expiries`), and per desk ([`Desks`]): a watch
//! list kept in the desk's folder, its symbols' levels pulled from held chains read by
//! `scan`, and a backfill buying the chain days the store lacks. [`model`] holds every
//! figure; this module turns a batch of chain rows into [`model::Contract`]s and a
//! [`model::Snapshot`] into each product's row.

pub mod model;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, Once, PoisonError};

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ToSpan};
use serde_json::json;
use taji_sdk::hub::{Bars, Batch, Chain, Chains};
use taji_sdk::{
    Buy, Call, Cx, Decimal, DeskMove, Event, History, Map, Missing, Pull, Refusal, Scanned, Value,
};

taji_sdk::products!();

/// The time zone a chain day is.
pub const NY: &str = "America/New_York";
/// `levels` and `expiries` take no `window_pct`; the model's default.
pub const WINDOW_PCT: f64 = 15.0;

/// One priced chain snapshot.
pub struct Priced {
    pub ts_utc: i64,
    pub spot: Decimal,
    pub snapshot: model::Snapshot,
    /// The close of the newest daily session ended by the snapshot, where one is known.
    pub reference: Option<Decimal>,
    /// How late the batch priced runs, where its feed is delayed; never set off held days.
    pub delay_s: Option<i64>,
}

/// A `levels`, `strikes`, `curve` or `expiries` word set as the model's options.
#[must_use]
pub fn opts(
    lens: &str,
    expiries: &str,
    units: &str,
    rate_pct: f64,
    window_pct: f64,
    black76: bool,
) -> model::Opts {
    use model::{Expiries as E, Lens as L};
    // Words::parse holds each string to its manifest `values`.
    let lens = match lens {
        "gamma" => L::Gamma,
        "delta" => L::Delta,
        "vanna" => L::Vanna,
        "charm" => L::Charm,
        "vega" => L::Vega,
        "iv_oi" => L::IvOi,
        "oi" => L::Oi,
        other => unreachable!("lens `{other}`"),
    };
    let expiries = match expiries {
        "all" => E::All,
        "0dte" => E::ZeroDte,
        "week" => E::Week,
        "month" => E::Month,
        "front" => E::Front,
        "to_friday" => E::ToFriday,
        "to_next_friday" => E::ToNextFriday,
        "to_opex" => E::ToOpex,
        "to_next_opex" => E::ToNextOpex,
        "to_q_opex" => E::ToQOpex,
        other => unreachable!("expiries `{other}`"),
    };
    let units = match units {
        "usd" => model::Units::Usd,
        "underlying" => model::Units::Underlying,
        other => unreachable!("units `{other}`"),
    };
    model::Opts {
        lens,
        expiries,
        units,
        rate: rate_pct / 100.0,
        black76,
        window_pct,
    }
}

/// `c` as the model's, one that states no open interest at 0.
fn contract(c: &Chain) -> Option<model::Contract> {
    let right = match c.right.to_ascii_lowercase().as_str() {
        "call" => model::Right::Call,
        "put" => model::Right::Put,
        _ => return None,
    };
    let expiry: Date = c.expiry.parse().ok()?;
    let am = (c.settlement.as_deref()).is_some_and(|s| s.eq_ignore_ascii_case("am"));
    // Chain timestamps are epoch microseconds.
    let last_trade_at = c.last_trade_at.map(|us| us.div_euclid(1_000_000));
    Some(model::Contract {
        strike: f64::try_from(c.strike).ok()?,
        right,
        expiry,
        expires_utc: model::expires_at(expiry, last_trade_at, am),
        iv: c.iv.and_then(|v| f64::try_from(v).ok()),
        oi: f64::try_from(c.open_interest.unwrap_or_default()).ok()?,
        multiplier: c
            .multiplier
            .map_or(Some(100.0), |m| f64::try_from(m).ok())?,
    })
}

/// One New York day's chain as its snapshots come: the newest row of each contract, so a snapshot
/// of one expiry, or of fewer strikes, leaves the rest as it last stood. Every row of GEX is
/// priced off one.
#[derive(Default)]
pub struct Day {
    rows: Vec<Chain>,
    /// Each contract's place in `rows`, by root, expiry, strike and right.
    places: HashMap<(String, String, Decimal, String), usize>,
    /// The New York day the whole chain was read on ([`price_batch`]).
    whole: Option<Date>,
    /// The newest snapshot taken, in epoch microseconds, and the spot its rows state.
    snapshot_dt: i64,
    spot: Option<Decimal>,
}

impl Day {
    pub fn take(&mut self, row: Chain) {
        if row.snapshot_dt > self.snapshot_dt {
            (self.snapshot_dt, self.spot) = (row.snapshot_dt, None);
        }
        if row.snapshot_dt == self.snapshot_dt {
            self.spot = self.spot.or(row.spot);
        }
        let contract = (
            row.root.clone(),
            row.expiry.clone(),
            row.strike,
            row.right.clone(),
        );
        match self.places.entry(contract) {
            Entry::Occupied(at) => {
                let held = &mut self.rows[*at.get()];
                if held.snapshot_dt <= row.snapshot_dt {
                    *held = row;
                }
            }
            Entry::Vacant(at) => {
                at.insert(self.rows.len());
                self.rows.push(row);
            }
        }
    }

    /// The contracts not expired at `ts_utc`, or what the chart says where the exposure of those priced
    /// is not the chain's: less than half of them state an open interest, or less than half of what is
    /// stated is priced, as overnight, when a few far contracts alone may be quoted.
    fn live(&self, ts_utc: i64) -> Result<Vec<model::Contract>, &'static str> {
        let (mut stated, mut live) = (0, Vec::new());
        for row in &self.rows {
            if let Some(c) = contract(row).filter(|c| c.expires_utc > ts_utc) {
                stated += usize::from(row.open_interest.is_some());
                live.push(c);
            }
        }
        if stated < live.len().div_ceil(2) {
            return Err(UNSTATED);
        }
        let held: f64 = live.iter().map(|c| c.oi).sum();
        let priced: f64 = (live.iter().filter(|c| c.iv.is_some())).map(|c| c.oi).sum();
        if live.is_empty() || priced < held / 2.0 {
            return Err(UNQUOTED);
        }
        Ok(live)
    }

    /// What the chart says of a day that prices nothing.
    #[must_use]
    pub fn unpriced(&self) -> &'static str {
        let newest = self.snapshot_dt.div_euclid(1_000_000);
        self.live(newest).err().unwrap_or(UNQUOTED)
    }

    /// The day so far at `ts_utc`, at its newest snapshot's spot, `spot` where its rows state
    /// none; `None` with no spot, or of too little of its chain ([`Self::live`]).
    fn price(&self, spot: Option<Decimal>, ts_utc: i64, opts: &model::Opts) -> Option<Priced> {
        let spot = self.spot.or(spot)?;
        let contracts = self.live(ts_utc).ok()?;
        let snapshot = model::snapshot(&contracts, f64::try_from(spot).ok()?, ts_utc, opts)?;
        Some(Priced {
            ts_utc,
            spot,
            snapshot,
            reference: None,
            delay_s: None,
        })
    }

    /// The day as of its newest snapshot's second, at `spot_at` that second where the snapshot's
    /// rows state no spot; `None` for a day of no rows.
    ///
    /// # Errors
    /// The refusal `spot_at` answers.
    pub fn close(
        &self,
        spot_at: impl Fn(i64) -> Result<Option<Decimal>, Refusal>,
        opts: &model::Opts,
    ) -> Result<Option<Priced>, Refusal> {
        if self.rows.is_empty() {
            return Ok(None);
        }
        let ts_utc = self.snapshot_dt.div_euclid(1_000_000);
        let spot = match self.spot {
            Some(spot) => Some(spot),
            None => spot_at(ts_utc)?,
        };
        Ok(self.price(spot, ts_utc, opts))
    }
}

/// The daily closes one bars read answered, each with the epoch microsecond its session ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Closes(
    /// `(knowable, close)`, ascending.
    Vec<(i64, Decimal)>,
);

impl Closes {
    /// The close of the newest bar whose session ended by `t`; a bar still forming at `t` is not it.
    #[must_use]
    pub fn at(&self, t: i64) -> Option<Decimal> {
        let us = t.saturating_mul(1_000_000);
        self.0.iter().rev().find(|(k, _)| *k <= us).map(|(_, c)| *c)
    }
}

/// The daily closes `get(at, from)` answers for instants in `[from, at]`, asked from ten days
/// before `from` (a holiday run is shorter). The move is the one figure that needs one, so a read
/// no source serves ([`Refusal::is_unserved`]) is `None`, leaving it null and the rest of the row
/// whole.
///
/// # Errors
/// Any other refusal.
pub fn prior_close(
    from: i64,
    at: i64,
    get: impl FnOnce(i64, i64) -> Result<Batch<Bars>, Refusal>,
) -> Result<Option<Closes>, Refusal> {
    match get(at, from - 10 * 86_400) {
        Ok(bars) => {
            let mut closes: Vec<_> = bars.rows.iter().map(|b| (b.knowable, b.close)).collect();
            closes.sort_by_key(|(k, _)| *k);
            Ok(Some(Closes(closes)))
        }
        Err(r) if r.is_unserved() => Ok(None),
        Err(r) => Err(r),
    }
}

/// A live snapshot's prior close at `t`, read afresh: a refusal is handed to `say` and leaves the
/// close `None`, so the next batch asks again.
pub fn live_close(
    t: i64,
    get: impl FnOnce(i64, i64) -> Result<Batch<Bars>, Refusal>,
    say: impl FnOnce(&Refusal),
) -> Option<Decimal> {
    match prior_close(t, t, get) {
        Ok(closes) => closes?.at(t),
        Err(r) => {
            say(&r);
            None
        }
    }
}

/// `item`'s chain now at every strike: a read of no `strikes` word is the 20 nearest the spot in each
/// expiry, whose exposure alone can have the other sign and no flip. A chain over the 16 MiB one answer
/// may be is read in two windows of expiries, the 60 days a read of none keeps; each is held as a
/// snapshot of its own. `at` reads it as of then: in a replay, now is the batch in hand, and a read
/// naming no `at` is the recording's last.
///
/// # Errors
/// The first refusal a read answers, but that `413`.
pub fn read_whole(cx: &Cx, item: &str, at: Option<i64>) -> Result<Batch<Chains>, Refusal> {
    let chain = || {
        let all = Chains::of(item).word("strikes", "all");
        match at {
            Some(at) => all.at(at),
            None => all,
        }
    };
    match cx.get(&chain()) {
        Err(r) if r.status == 413 => {}
        read => return read,
    }
    let window = |from: &str, to: &str| cx.get(&chain().word("dte_from", from).word("dte_to", to));
    let mut near = window("0", "14")?;
    let far = window("15", "60")?;
    near.rows.extend(far.rows);
    Ok(Batch {
        rows: near.rows,
        ..far
    })
}

/// A live batch, as late as its `delay_s`, over its New York `day` so far, which begins with `whole()`,
/// the chain at every strike: a stream may bring only the strikes near the spot. It is read once those
/// are quoted, and by each batch until most of it is. A chain only a stream serves begins with the batch.
///
/// # Errors
/// Any other refusal `whole` answers; the next batch asks again.
pub fn price_batch(
    day: &mut Day,
    batch: Batch<Chains>,
    whole: impl FnOnce() -> Result<Batch<Chains>, Refusal>,
    opts: &model::Opts,
) -> Result<Option<Priced>, Refusal> {
    let date = ny_date(batch.knowable_utc)?;
    let begun = day.whole == Some(date);
    if !begun {
        *day = Day::default();
    }
    batch.rows.into_iter().for_each(|c| day.take(c));
    if !begun && day.live(batch.knowable_utc).is_ok() {
        match whole() {
            Err(r) if fetch_first(&r) || r.is_unserved() => {}
            read => read?.rows.into_iter().for_each(|c| day.take(c)),
        }
        let unquoted = day.live(batch.knowable_utc) == Err(UNQUOTED);
        day.whole = (!unquoted).then_some(date);
    }
    let ts_utc = batch
        .knowable_utc
        .max(day.snapshot_dt.div_euclid(1_000_000));
    Ok(day.price(batch.spot, ts_utc, opts).map(|priced| Priced {
        delay_s: batch.delay_s,
        ..priced
    }))
}

/// One symbol's scanned day: one [`Priced`] per `snapshot_dt` microsecond, ascending, the day as it
/// stood once that snapshot was taken ([`Day::close`]). Two held in one second are two, stamped alike.
///
/// # Errors
/// The refusal of a day the store does not hold, a row off the `chains` shape, or `spot_at`'s first.
pub fn price_day(
    scanned: impl Iterator<Item = Scanned>,
    spot_at: impl Fn(i64) -> Result<Option<Decimal>, Refusal>,
    opts: &model::Opts,
) -> Result<Vec<Priced>, Refusal> {
    let (mut day, mut priced) = (Day::default(), Vec::new());
    for s in scanned {
        match s {
            Scanned::Rows(frame) => {
                for row in frame.rows {
                    let c = chain(row)?;
                    if c.snapshot_dt != day.snapshot_dt {
                        priced.extend(day.close(&spot_at, opts)?);
                    }
                    day.take(c);
                }
            }
            Scanned::Missing(missing) => {
                if let Some(m) = missing.first() {
                    let word = |k: &str| m.error.get(k).and_then(Value::as_str).unwrap_or_default();
                    return Err(Refusal::new(m.status, word("error"), word("reason")));
                }
            }
        }
    }
    priced.extend(day.close(spot_at, opts)?);
    Ok(priced)
}

/// `item`'s New York day of `at` as Taji held it by then, each snapshot priced ([`price_day`]) at the
/// spot a read at its own second states where its rows state none.
///
/// # Errors
/// [`price_day`]'s, or the scan's.
pub fn read_day(cx: &Cx, item: &str, at: i64, opts: &model::Opts) -> Result<Vec<Priced>, Refusal> {
    let from = midnight(ny_date(at)?)?;
    let mut scan = cx.scan(&held_chain(vec![item.to_owned()], from, at))?;
    let priced = price_day(&mut scan, |second| spot_at(cx, item, second), opts)?;
    match scan.ended() {
        Some(r) => Err(r.clone()),
        None => Ok(priced),
    }
}

/// Each held snapshot in `[from, to)`, at most `limit`, priced with its prior close: `day(at)` reads
/// each New York day's snapshots up to `at`, its end or `to`; two held in one second keep the
/// later. A day no file holds (`409 fetch_first`) has none, as a shut one has. Where no day of the span
/// prices, nor any the store holds of the item (`holds()`, [`holds_priced`]), the span is `now()`'s
/// snapshot ([`read_now`], told whether the store holds a day), which lands after `to`. The daily bars are read once, at `to`, on
/// the first snapshot.
///
/// # Errors
/// The first refusal `day`, `bars`, `holds` or `now` answers.
pub fn history(
    from: i64,
    to: i64,
    limit: usize,
    mut day: impl FnMut(i64) -> Result<Vec<Priced>, Refusal>,
    bars: impl FnOnce(i64, i64) -> Result<Batch<Bars>, Refusal>,
    holds: impl FnOnce() -> Result<Option<bool>, Refusal>,
    now: impl FnOnce(bool) -> Result<Option<Priced>, Refusal>,
) -> Result<Vec<Priced>, Refusal> {
    let (first, last) = (ny_date(from)?, ny_date(to - 1)?);
    let mut rows = BTreeMap::new();
    let (mut date, mut held) = (first, false);
    while date <= last && rows.len() < limit {
        let snapshots = match day(cut(date, to)?) {
            Err(r) if fetch_first(&r) => Vec::new(),
            answered => answered?,
        };
        held |= !snapshots.is_empty();
        for priced in snapshots {
            if (from..to).contains(&priced.ts_utc) {
                rows.insert(priced.ts_utc, priced);
            }
        }
        date = date.checked_add(1.day()).map_err(bad)?;
    }
    if !held && limit > 0 {
        let holds = holds()?;
        if holds != Some(true)
            && let Some(priced) = now(holds.is_some())?
        {
            rows.insert(priced.ts_utc, priced);
        }
    }
    if !rows.is_empty() {
        let closes = prior_close(from, to, bars)?;
        for priced in rows.values_mut() {
            priced.reference = closes.as_ref().and_then(|c| c.at(priced.ts_utc));
        }
    }
    Ok(rows.into_values().take(limit).collect())
}

/// The chain `get` reads now, priced at its snapshot's second, for a span up to `to` that reaches the
/// New York day of `now`: a source's free answer, never a purchase. `None` where no contract of it is
/// priced: a refusal would end the stream that draws once one is.
///
/// # Errors
/// Where the store has `held` no chain day of the item, [`unheld`] for a span of past days, which
/// asks nothing, and where only a priced source serves the chain (`409 fetch_first`); any other
/// refusal `get` answers.
pub fn read_now(
    (to, now): (i64, i64),
    held: bool,
    get: impl FnOnce() -> Result<Batch<Chains>, Refusal>,
    opts: &model::Opts,
) -> Result<Option<Priced>, Refusal> {
    let unread = || if held { Ok(None) } else { Err(unheld()) };
    if ny_date(to - 1)? < ny_date(now)? {
        return unread();
    }
    let batch = match get() {
        Err(r) if fetch_first(&r) => return unread(),
        answered => answered?,
    };
    let mut day = Day::default();
    batch.rows.into_iter().for_each(|c| day.take(c));
    Ok(day.close(|_| Ok(batch.spot), opts)?.map(|priced| Priced {
        delay_s: batch.delay_s,
        ..priced
    }))
}

/// The kernel's clock at `real`, UTC seconds: `pin` is the `TAJI_CLOCK` a debug kernel hands its
/// plugins, `<instant>` frozen or `<instant>@<unix seconds>` flowing from then.
///
/// # Panics
/// On a pin of neither form.
#[must_use]
pub fn clock(pin: Option<&str>, real: i64) -> i64 {
    let Some(pin) = pin else { return real };
    let (instant, anchor) = match pin.split_once('@') {
        Some((instant, anchor)) => (instant, Some(anchor)),
        None => (pin, None),
    };
    let instant: Timestamp = instant.parse().expect("TAJI_CLOCK's instant");
    // The anchor holds a fraction of a second; a New York day needs none.
    let passed = anchor.map_or(0, |a| {
        real - a.parse::<f64>().expect("TAJI_CLOCK's anchor") as i64
    });
    instant.as_second() + passed
}

/// Whether the store lacks what was asked and no free source fills it.
fn fetch_first(r: &Refusal) -> bool {
    r.status == 409 && r.error == "fetch_first"
}

/// What a symbol of no held chain day is missing.
#[must_use]
pub fn unheld() -> Refusal {
    Refusal::new(
        409,
        "not_held",
        "Taji has read no option chain of this symbol yet. GEX starts from the first one it reads: no source sells an earlier day.",
    )
}

/// What the chart says of a chain whose source gives most of it no open interest, as TradeStation's over
/// 500 contracts.
pub const UNSTATED: &str = "The source of this symbol's option chain gives most of it no open interest, so GEX has no levels to draw. In an Options pane, click the source's name and use another for chains everywhere.";

/// What the chart says of a live chain with too few quotes to price.
pub const UNQUOTED: &str = "Most of this symbol's options have no quotes right now, so GEX has no levels to draw. They draw once its options are quoted.";

/// The `at` a read of `day` before `to` stops at.
fn cut(day: Date, to: i64) -> Result<i64, Refusal> {
    let end = midnight(day.checked_add(1.day()).map_err(bad)?)?;
    // `at` cuts at its whole second: `to` itself reaches a snapshot inside `to - 1`'s.
    Ok(read_end(end).min(to))
}

/// The second `day` begins at in New York.
fn midnight(day: Date) -> Result<i64, Refusal> {
    let start = day.at(0, 0, 0, 0).in_tz(NY).map_err(bad)?;
    Ok(start.timestamp().as_second())
}

fn dec(price: f64) -> Decimal {
    Decimal::try_from(price).expect("a price is finite")
}

fn dec_opt(price: Option<f64>) -> Option<Decimal> {
    price.map(dec)
}

#[must_use]
pub fn levels(p: &Priced) -> Levels {
    let l = &p.snapshot.levels;
    let reference = p.reference.and_then(|r| f64::try_from(r).ok());
    let spot = f64::try_from(p.spot).ok();
    let mv = spot.and_then(|s| model::expected_move(p.snapshot.front_iv, reference, s));
    Levels {
        ts_utc: p.ts_utc,
        spot: p.spot,
        net: l.net,
        calls: l.calls,
        puts: l.puts,
        same_day: l.same_day,
        above_spot: l.above_spot,
        below_spot: l.below_spot,
        flip: dec_opt(l.flip),
        call_wall: dec_opt(l.call_wall),
        put_wall: dec_opt(l.put_wall),
        magnet: dec_opt(l.magnet),
        max_pain: dec_opt(l.max_pain),
        oi_date: None,
        move_low: mv.map(|m| dec(m.low)),
        move_high: mv.map(|m| dec(m.high)),
        r#move: mv.map(|m| dec(m.half)),
        move_used: mv.map(|m| m.used),
        delayed: p.delay_s.map(|_| true),
        delay_s: p.delay_s,
    }
}

#[must_use]
pub fn strikes(p: &Priced) -> Strikes {
    let rows = &p.snapshot.strikes;
    let col = |f: fn(&model::StrikeRow) -> f64| rows.iter().map(f).collect();
    Strikes {
        ts_utc: p.ts_utc,
        price: rows.iter().map(|r| dec(r.price)).collect(),
        value: col(|r| r.value),
        calls: col(|r| r.calls),
        puts: col(|r| r.puts),
        d0: col(|r| r.d0),
        d1_7: col(|r| r.d1_7),
        d8_30: col(|r| r.d8_30),
        d31_60: col(|r| r.d31_60),
        d61_120: col(|r| r.d61_120),
        d121: col(|r| r.d121),
        delayed: p.delay_s.map(|_| true),
        delay_s: p.delay_s,
    }
}

#[must_use]
pub fn curve(p: &Priced) -> Curve {
    Curve {
        ts_utc: p.ts_utc,
        price: p.snapshot.curve.iter().map(|(s, _)| dec(*s)).collect(),
        value: p.snapshot.curve.iter().map(|(_, v)| *v).collect(),
        delayed: p.delay_s.map(|_| true),
        delay_s: p.delay_s,
    }
}

#[must_use]
pub fn expiries(p: &Priced) -> Expiries {
    let rows = &p.snapshot.expiries;
    Expiries {
        ts_utc: p.ts_utc,
        expiry: rows.iter().map(|r| r.expiry_utc).collect(),
        net: rows.iter().map(|r| r.net).collect(),
        calls: rows.iter().map(|r| r.calls).collect(),
        puts: rows.iter().map(|r| r.puts).collect(),
        delayed: p.delay_s.map(|_| true),
        delay_s: p.delay_s,
    }
}

/// `ts`'s New York date.
///
/// # Errors
/// `400 bad_ask` for an instant off the calendar.
pub fn ny_date(ts: i64) -> Result<Date, Refusal> {
    Ok(Timestamp::from_second(ts)
        .map_err(bad)?
        .in_tz(NY)
        .map_err(bad)?
        .date())
}

/// `day`'s first second in New York.
///
/// # Errors
/// `400 bad_ask` for a day off the calendar.
pub fn ny_start(day: Date) -> Result<i64, Refusal> {
    Ok(day
        .at(0, 0, 0, 0)
        .in_tz(NY)
        .map_err(bad)?
        .timestamp()
        .as_second())
}

/// A calendar error as the ask's refusal.
#[must_use]
pub fn bad(e: jiff::Error) -> Refusal {
    Refusal::new(400, "bad_ask", format!("the span is off the calendar: {e}"))
}

/// The most symbols one desk watches.
const WATCHED: usize = 8;
/// The most days one backfill buys, so its quotes and buys end inside the
/// kernel's 30 minutes for a call answered 202.
const BACKFILL_DAYS: usize = 20;
/// The `[[kernel.fields]]` key of a desk's summary.
const KEY: &str = "taji-gex";
/// The symbols named to the recorder at most, as the kernel takes them.
const RECORDED: usize = 64;

/// A desk's levels node, bound.
fn levels_path(desk: &str) -> String {
    format!("desk/{desk}/taji-gex/levels")
}

/// The desk's records folder the kernel keeps, `$HOME/desks/<desk id>/`; `None`
/// where it keeps none on this boot (a stateless or snapshot one, whose folder an
/// earlier boot made is not its records) or `desk` is no desk id.
fn folder(cx: &Cx, desk: &str) -> Option<PathBuf> {
    let id = cx.records()
        && !desk.is_empty()
        && desk
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let dir = PathBuf::from(std::env::var_os("HOME")?)
        .join("desks")
        .join(desk);
    (id && dir.is_dir()).then_some(dir)
}

/// [`folder`], refused `409 no_records` where Taji keeps none.
fn kept(cx: &Cx, desk: &str) -> Result<PathBuf, Refusal> {
    folder(cx, desk).ok_or_else(|| {
        Refusal::new(
            409,
            "no_records",
            format!("Taji keeps no folder of desk {desk} for taji-gex's records on this boot: none on a stateless or snapshot boot"),
        )
    })
}

fn record(cx: &Cx, desk: &str, name: &str) -> Result<Option<Value>, Refusal> {
    let Some(dir) = folder(cx, desk) else {
        return Ok(None);
    };
    let broken = |why: String| Refusal::new(500, "records", format!("desks/{desk}/{name}: {why}"));
    match std::fs::read(dir.join(name)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| broken(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(broken(e.to_string())),
    }
}

/// Writes `value` as `name` in `dir` whole: a reader never sees half of it.
fn keep(dir: &std::path::Path, name: &str, value: &Value) -> Result<(), Refusal> {
    let part = dir.join(format!(".{name}.part"));
    std::fs::write(&part, value.to_string())
        .and_then(|()| std::fs::rename(&part, dir.join(name)))
        .map_err(|e| Refusal::new(500, "records", format!("{}: {e}", dir.join(name).display())))
}

/// The symbols `desk` watches; none where it keeps no list.
fn watched(cx: &Cx, desk: &str) -> Result<Vec<String>, Refusal> {
    Ok(record(cx, desk, "watch.json")?
        .and_then(|w| {
            (w["symbols"].as_array()).map(|s| {
                s.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default())
}

fn bad_args(reason: impl Into<String>) -> Refusal {
    Refusal::new(400, "bad_args", reason)
}

fn desk_of(bindings: &Map<String, Value>) -> Result<String, Refusal> {
    match bindings.get("desk").and_then(Value::as_str) {
        Some(desk) => Ok(desk.to_owned()),
        None => Err(bad_args("the call is bound to no desk")),
    }
}

/// `v` as a chain's underlying, `index:`, `equity:` or `future:` and its symbol.
fn symbol(v: &Value) -> Result<String, Refusal> {
    let s = v.as_str().unwrap_or_default();
    let ok = s.split_once(':').is_some_and(|(class, rest)| {
        matches!(class, "index" | "equity" | "future")
            && (1..=24).contains(&rest.len())
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"$._-/".contains(&b))
    });
    if ok {
        Ok(s.to_owned())
    } else {
        Err(bad_args(format!(
            "`{v}` is not an index, equity or future item (`index:$SPX`, `equity:SPY`)"
        )))
    }
}

/// `index:$SPX` as `SPX`.
fn ticker(item: &str) -> &str {
    let symbol = item.split_once(':').map_or(item, |(_, s)| s);
    symbol.strip_prefix('$').unwrap_or(symbol)
}

/// A desk's levels are priced at these words: gamma, every expiry, in dollars at 4%.
fn desk_opts(item: &str) -> model::Opts {
    opts(
        "gamma",
        "all",
        "usd",
        4.0,
        WINDOW_PCT,
        item.starts_with("future:"),
    )
}

/// Sets `desk`'s summary key and search texts to what it watches; clears both where it watches none.
fn tell(cx: &Cx, desk: &str, symbols: &[String]) {
    let node = format!("desk/{desk}");
    if symbols.is_empty() {
        cx.field(&node, KEY, Value::Null);
        cx.search(desk, Vec::<String>::new(), None);
        return;
    }
    cx.field(&node, KEY, json!({ "watching": symbols }));
    let mut texts = vec!["gex".to_owned(), "gamma".to_owned()];
    for s in symbols {
        texts.extend([s.clone(), ticker(s).to_owned()]);
    }
    let tickers: Vec<&str> = symbols.iter().map(|s| ticker(s)).collect();
    cx.search(desk, texts, Some(&format!("GEX of {}", tickers.join(", "))));
}

/// The held `day` of `item` priced at a desk's words ([`Day::close`]).
fn price_held(cx: &Cx, item: &str, day: &Day) -> Result<Option<Priced>, Refusal> {
    day.close(|second| spot_at(cx, item, second), &desk_opts(item))
}

/// The `at` a store-only read of the New York day ending at `to` stops at. A
/// read runs through its `at`'s second, so one at the day's last second reaches
/// the next day's first instant, and the store must then hold that day too.
fn read_end(to: i64) -> i64 {
    to - 2
}

/// `days` (held New York days, `[from, to)` each, ascending) as runs of
/// consecutive days, each one span.
fn runs(days: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for (from, to) in days {
        match runs.last_mut() {
            Some(run) if run.1 == from => run.1 = to,
            _ => runs.push((from, to)),
        }
    }
    runs
}

/// The New York days Taji holds a chain of, `[from, to)` each, by symbol of `symbols`.
fn held_days(
    cx: &Cx,
    symbols: &[String],
) -> Result<BTreeMap<String, BTreeSet<(i64, i64)>>, Refusal> {
    let mut held: BTreeMap<String, BTreeSet<(i64, i64)>> = BTreeMap::new();
    for row in cx.held("chains", symbols.iter().cloned())? {
        if symbols.contains(&row.symbol) {
            (held.entry(row.symbol).or_default()).extend(row.spans.iter().map(|s| (s.from, s.to)));
        }
    }
    Ok(held)
}

/// Whether any chain day the store holds of `symbol` prices, the newest asked first: one read while
/// its options carried no quote holds a chain and draws nothing. `None` where it holds no day.
///
/// # Errors
/// The kernel's refusal of the `held` ask or of a day's scan.
pub fn holds_priced(cx: &Cx, symbol: &str) -> Result<Option<bool>, Refusal> {
    let mut priced = None;
    let days = held_days(cx, &[symbol.to_owned()])?;
    for (from, to) in days.into_values().flatten().rev() {
        priced = Some(false);
        scan_closes(cx, vec![symbol.to_owned()], (from, read_end(to)), |_, _| {
            priced = Some(true);
            Ok(())
        })?;
        if priced == Some(true) {
            break;
        }
    }
    Ok(priced)
}

/// Every strike Taji holds of `symbols` in `[from, at]`.
fn held_chain(symbols: Vec<String>, from: i64, at: i64) -> History {
    History::of("chains", symbols, at)
        .from(from)
        .word("strikes", "all")
}

/// The spot a read of `item` at `second` states.
fn spot_at(cx: &Cx, item: &str, second: i64) -> Result<Option<Decimal>, Refusal> {
    Ok(cx.get(&Chains::of(item).at(second))?.spot)
}

/// Each held day of `symbols` in `[from, at]` as of its newest snapshot, priced
/// at a desk's words, handed to `each` in the scan's order; answers the scan's
/// `missing`. The kernel's store-only read of a symbol over a span holding a
/// day it lacks answers none of its rows, so the span is one the store holds.
fn scan_closes(
    cx: &Cx,
    symbols: Vec<String>,
    (from, at): (i64, i64),
    mut each: impl FnMut(&str, Priced) -> Result<(), Refusal>,
) -> Result<Vec<Missing>, Refusal> {
    let mut scan = cx.scan(&held_chain(symbols, from, at))?;
    let missing = day_closes(&mut scan, |item, day| match price_held(cx, item, &day)? {
        Some(p) => each(item, p),
        None => Ok(()),
    })?;
    match scan.ended() {
        Some(r) => Err(r.clone()),
        None => Ok(missing),
    }
}

/// A scan's `missing` entry as the refusal its read met.
fn unread(m: &Missing) -> Value {
    let mut body = m.error.clone();
    body.insert("status".to_owned(), json!(m.status));
    Value::Object(body)
}

fn chain(row: Map<String, Value>) -> Result<Chain, Refusal> {
    serde_json::from_value(Value::Object(row)).map_err(|e| {
        Refusal::new(
            502,
            "bad_answer",
            format!("a scanned chain row is off its shape: {e}"),
        )
    })
}

/// Hands `each` every New York [`Day`] of each symbol a scan yields, once its
/// rows have all come, in the scan's order; answers the scan's `missing`.
///
/// # Errors
/// A row off the `chains` shape, or `each`'s first refusal.
pub fn day_closes(
    scanned: impl Iterator<Item = Scanned>,
    mut each: impl FnMut(&str, Day) -> Result<(), Refusal>,
) -> Result<Vec<Missing>, Refusal> {
    let mut open: Option<(String, Date, Day)> = None;
    for s in scanned {
        let frame = match s {
            Scanned::Rows(frame) => frame,
            Scanned::Missing(missing) => {
                if let Some((symbol, _, day)) = open.take() {
                    each(&symbol, day)?;
                }
                return Ok(missing);
            }
        };
        let symbol = frame.symbol.unwrap_or_default();
        for row in frame.rows {
            let c = chain(row)?;
            let date = ny_date(c.snapshot_dt.div_euclid(1_000_000))?;
            match &mut open {
                Some((s, d, day)) if *s == symbol && *d == date => day.take(c),
                _ => {
                    if let Some((s, _, day)) = open.take() {
                        each(&s, day)?;
                    }
                    let mut day = Day::default();
                    day.take(c);
                    open = Some((symbol.clone(), date, day));
                }
            }
        }
    }
    if let Some((symbol, _, day)) = open {
        each(&symbol, day)?;
    }
    Ok(Vec::new())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The desk half: the verbs `desk/{desk}/taji-gex/watch` and `…/backfill`, the
/// pulled node `desk/{desk}/taji-gex/levels`, and what the process tells Taji of
/// each desk (its summary's `taji-gex` key, search texts, busy items, flips).
/// Its records live in the folders the kernel keeps for each desk (`desk_records`).
#[derive(Default)]
pub struct Desks {
    /// Each kept desk's key and texts are told once, on the process's first call.
    told_desks: Once,
    /// Each open backfill's busy item, by its call.
    busy: Mutex<BTreeMap<u64, String>>,
    /// Each flip told, by symbol and the snapshot it was seen at.
    flips: Mutex<HashSet<(String, i64)>>,
    /// The symbols last named to the recorder.
    recorded: Mutex<BTreeSet<String>>,
}

/// A backfill's item in the plugin's busy list, gone when dropped.
struct Busy<'a> {
    desks: &'a Desks,
    cx: &'a Cx,
    call: u64,
}

impl Busy<'_> {
    fn say(&self, item: String) {
        let mut busy = lock(&self.desks.busy);
        busy.insert(self.call, item);
        self.cx.busy(busy.values().cloned().collect::<Vec<_>>());
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut busy = lock(&self.desks.busy);
        busy.remove(&self.call);
        self.cx.busy(busy.values().cloned().collect::<Vec<_>>());
    }
}

impl Desks {
    /// Tells Taji each desk's key and search texts, once a run: pushed state ends with the process.
    pub fn announce(&self, cx: &Cx) {
        self.told_desks.call_once(|| {
            for desk in cx.desks() {
                Self::tell_kept(cx, &desk);
            }
            self.record(cx);
        });
    }

    /// Names every symbol any desk watches to the recorder, which holds their
    /// chains as a watchlist's, where that set moved.
    fn record(&self, cx: &Cx) {
        let mut symbols = BTreeSet::new();
        for desk in cx.desks() {
            match watched(cx, &desk) {
                Ok(watched) => symbols.extend(watched),
                Err(r) => eprintln!("taji-gex: {}", r.reason),
            }
        }
        let mut recorded = lock(&self.recorded);
        if *recorded != symbols {
            if let Some(past) = symbols.iter().nth(RECORDED) {
                eprintln!(
                    "taji-gex: the recorder holds the chains of {RECORDED} watched symbols at most; from {past} on, {} are not recorded",
                    symbols.len() - RECORDED
                );
            }
            cx.record(symbols.iter().take(RECORDED));
            *recorded = symbols;
        }
    }

    fn tell_kept(cx: &Cx, desk: &str) {
        match watched(cx, desk) {
            Ok(symbols) if !symbols.is_empty() => tell(cx, desk, &symbols),
            Ok(_) => {}
            Err(r) => eprintln!("taji-gex: {}", r.reason),
        }
    }

    /// A desk made or restored may already hold a watch list (a folder outlives
    /// a snapshot boot); a deleted one's key and texts go with it in Taji.
    pub fn moved(&self, cx: &Cx, mv: &DeskMove) {
        self.announce(cx);
        if let DeskMove::Made(desk) | DeskMove::Restored(desk) = mv {
            Self::tell_kept(cx, desk);
        }
        self.record(cx);
    }

    /// `watch {symbols}`: keeps the desk's list in its folder, at most 8, and
    /// names its levels changed.
    ///
    /// # Errors
    /// `409 no_records` where Taji keeps no folder of the desk on this boot; `400 bad_args` for a list off its shape.
    pub fn watch(&self, cx: &Cx, call: &Call) -> Result<Value, Refusal> {
        self.announce(cx);
        let desk = desk_of(&call.bindings)?;
        let dir = kept(cx, &desk)?;
        let asked = (call.args.get("symbols").and_then(Value::as_array))
            .ok_or_else(|| bad_args("`symbols` is a list of items"))?;
        let mut symbols: Vec<String> = Vec::new();
        for v in asked {
            let s = symbol(v)?;
            if !symbols.contains(&s) {
                symbols.push(s);
            }
        }
        if symbols.len() > WATCHED {
            return Err(bad_args(format!(
                "a desk watches at most {WATCHED} symbols"
            )));
        }
        keep(&dir, "watch.json", &json!({ "symbols": symbols }))?;
        cx.changed(&levels_path(&desk));
        tell(cx, &desk, &symbols);
        self.record(cx);
        Ok(json!({ "symbols": symbols }))
    }

    /// A read of `desk/<id>/taji-gex/levels`: each watched symbol's levels at
    /// its newest held chain day, read by `scan` over its two newest held days
    /// alone, with the refusal a held day's read met, and the desk's last
    /// backfill. A symbol whose sign of net gamma moved from its held day
    /// before is told once as a notice.
    ///
    /// # Errors
    /// The kernel's refusal of a `held`, `scan` or `get`; `500 records` for a record it cannot read.
    pub fn levels(&self, cx: &Cx, pull: &Pull) -> Result<Value, Refusal> {
        self.announce(cx);
        let desk = desk_of(&pull.bindings)?;
        let symbols = watched(cx, &desk)?;
        let levels = self.read_levels(cx, &desk, &symbols)?;
        Ok(json!({ "symbols": levels, "backfill": record(cx, &desk, "backfill.json")? }))
    }

    fn read_levels(&self, cx: &Cx, desk: &str, symbols: &[String]) -> Result<Vec<Value>, Refusal> {
        if symbols.is_empty() {
            return Ok(Vec::new());
        }
        // Each symbol's two newest held days, so its newest close has the one
        // before it: one scan a span, of the symbols holding it.
        let mut spans: BTreeMap<(i64, i64), Vec<String>> = BTreeMap::new();
        let mut missing: BTreeMap<String, Value> = BTreeMap::new();
        let held = held_days(cx, symbols)?;
        for s in symbols.iter().filter(|s| !held.contains_key(*s)) {
            let r = unheld();
            missing.insert(
                s.clone(),
                json!({ "status": r.status, "error": r.error, "reason": r.reason }),
            );
        }
        for (symbol, days) in held {
            for span in runs(days.into_iter().rev().take(2).rev()) {
                spans.entry(span).or_default().push(symbol.clone());
            }
        }
        let mut closes: BTreeMap<String, Vec<Priced>> = BTreeMap::new();
        for ((from, to), held) in spans {
            let unheld = scan_closes(cx, held, (from, read_end(to)), |item, p| {
                closes.entry(item.to_owned()).or_default().push(p);
                Ok(())
            })?;
            missing.extend(unheld.iter().map(|m| (m.symbol.clone(), unread(m))));
        }
        Ok(symbols
            .iter()
            .map(|s| {
                let kept = closes.get(s).map_or(&[][..], Vec::as_slice);
                if let [before, newest] = kept {
                    self.flipped(cx, desk, s, before, newest);
                }
                json!({ "symbol": s, "levels": kept.last().map(levels), "missing": missing.get(s) })
            })
            .collect())
    }

    /// Tells a sign change of net gamma between two held days as a notice, once.
    fn flipped(&self, cx: &Cx, desk: &str, item: &str, before: &Priced, newest: &Priced) {
        let (was, is) = (before.snapshot.levels.net, newest.snapshot.levels.net);
        if was * is >= 0.0 || !lock(&self.flips).insert((item.to_owned(), newest.ts_utc)) {
            return;
        }
        let regime = if is > 0.0 { "positive" } else { "negative" };
        let date = |ts: i64| ny_date(ts).map_or_else(|_| ts.to_string(), |d| d.to_string());
        let flip = newest
            .snapshot
            .levels
            .flip
            .map_or_else(|| "none".to_owned(), |f| format!("{f:.2}"));
        cx.notice(
            &Event::new(format!("{}: dealer gamma turned {regime}", ticker(item)))
                .words(format!(
                    "Net dealer gamma at spot went from {was:.0} to {is:.0} USD per 1% move between the held chains of {} and {}; flip {flip}.",
                    date(before.ts_utc),
                    date(newest.ts_utc)
                ))
                .node(levels_path(desk)),
        );
    }

    /// `backfill {symbol, from}`, an `answers = "changes"` verb held open by the
    /// kernel: quotes, then buys, each weekday from `from`'s New York day up to
    /// the newest chain day Taji holds of `symbol` that it does not hold, inside
    /// this call, at most [`BACKFILL_DAYS`], stopping at the first refusal or
    /// at a buy that leaves Taji holding no chain of its day, which every buy
    /// of a past day does on today's `/fetch`; reads
    /// back by `scan` each day Taji then holds; keeps the outcome as the desk's
    /// `backfill.json`, which its levels serve (a 202's caller sees no answer),
    /// and names them changed. Its busy item shows until it ends.
    ///
    /// # Errors
    /// `409 no_records` where Taji keeps no folder of the desk on this boot; then, once the outcome is
    /// kept, `400 bad_args` (past [`BACKFILL_DAYS`] too), `409 fetch_first`
    /// where Taji holds no chain of the symbol, the first refusal of a quote,
    /// a buy or the read back, or `502 not_landed` for a buy after which
    /// Taji holds no chain of its day.
    pub fn backfill(&self, cx: &Cx, call: &Call) -> Result<Value, Refusal> {
        self.announce(cx);
        let desk = desk_of(&call.bindings)?;
        let dir = kept(cx, &desk)?;
        let busy = Busy {
            desks: self,
            cx,
            call: call.id,
        };
        let mut outcome = json!({
            "symbol": call.args.get("symbol"),
            "from": call.args.get("from"),
            "at": null,
            "held": [],
            "quote_usd": Decimal::ZERO,
            "bought": [],
            "refused": null,
            "days": [],
            "missing": [],
        });
        let refused = Self::fill(cx, call, &busy, &mut outcome).err();
        outcome["refused"] = json!(refused);
        keep(&dir, "backfill.json", &outcome)?;
        cx.changed(&levels_path(&desk));
        drop(busy);
        match refused {
            Some(r) => Err(r),
            None => Ok(outcome),
        }
    }

    /// [`Self::backfill`]'s work, each step's result in `outcome`.
    fn fill(cx: &Cx, call: &Call, busy: &Busy, outcome: &mut Value) -> Result<(), Refusal> {
        let item = symbol(call.args.get("symbol").unwrap_or(&Value::Null))?;
        let from = (call.args.get("from").and_then(Value::as_i64))
            .ok_or_else(|| bad_args("`from` is UTC seconds"))?;
        let name = ticker(&item);
        let one = std::slice::from_ref(&item);
        busy.say(format!("backfill {name}: reading what Taji holds"));
        let held = held_days(cx, one)?.remove(&item).unwrap_or_default();
        // The plugin reads no clock: the newest day Taji holds is the backfill's end.
        let Some(&(newest_from, to)) = held.last() else {
            return Err(Refusal::new(
                409,
                "fetch_first",
                format!("Taji holds no chain of {item} to backfill up to: read its chain first"),
            ));
        };
        let newest = ny_date(newest_from)?;
        let at = read_end(to);
        outcome["at"] = json!(at);
        if from > at {
            return Err(bad_args(format!(
                "`from` {from} is past the newest chain day Taji holds of {item}, {newest}"
            )));
        }
        let held_dates = (held.iter())
            .map(|&(f, _)| ny_date(f))
            .collect::<Result<BTreeSet<Date>, _>>()?;
        let first = ny_date(from)?;
        let (mut kept_days, mut lacking) = (Vec::new(), Vec::new());
        let mut day = first;
        while day <= newest {
            if held_dates.contains(&day) {
                kept_days.push(day);
            } else if !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday) {
                lacking.push(day);
            }
            day = day.checked_add(1.day()).map_err(bad)?;
        }
        let dates = |d: &[Date]| d.iter().map(ToString::to_string).collect::<Vec<_>>();
        outcome["held"] = json!(dates(&kept_days));
        if let Some(fits) = lacking.len().checked_sub(BACKFILL_DAYS).map(|n| lacking[n]) {
            return Err(bad_args(format!(
                "a backfill buys at most {BACKFILL_DAYS} days a call, and {item} lacks {} from {first}: backfill from {fits} first, then again from earlier",
                lacking.len()
            )));
        }

        let bought = Self::buy_days(cx, call, busy, &item, &lacking, outcome);
        busy.say(format!("backfill {name}: reading the days back"));
        // Only the days held once the buys are done: a bought day may land no chain.
        let after = held_days(cx, one)?.remove(&item).unwrap_or_default();
        let mut span = Vec::new();
        for (f, t) in after {
            if (first..=newest).contains(&ny_date(f)?) {
                span.push((f, t));
            }
        }
        let (mut days, mut missing) = (Vec::new(), Vec::new());
        for (f, t) in runs(span) {
            let unheld = scan_closes(
                cx,
                vec![item.clone()],
                (f.max(from), read_end(t)),
                |_, p| {
                    days.push(json!({
                        "date": ny_date(p.ts_utc)?.to_string(),
                        "ts_utc": p.ts_utc,
                        "spot": p.spot,
                        "net": p.snapshot.levels.net,
                        "flip": dec_opt(p.snapshot.levels.flip),
                    }));
                    Ok(())
                },
            )?;
            for m in &unheld {
                missing.push(json!({
                    "from": ny_date(f)?.to_string(),
                    "to": ny_date(t - 1)?.to_string(),
                    "refusal": unread(m),
                }));
            }
        }
        outcome["days"] = json!(days);
        outcome["missing"] = json!(missing);
        bought
    }

    /// Quotes every day of `lacking`, then buys each, inside `call`; a day is
    /// bought once Taji holds a chain of it after its buy. Stops at the first
    /// refusal, and at a buy after which Taji holds no chain of its day:
    /// `/fetch` buys a chain as of now, so no buy lands a past day yet.
    fn buy_days(
        cx: &Cx,
        call: &Call,
        busy: &Busy,
        item: &str,
        lacking: &[Date],
        outcome: &mut Value,
    ) -> Result<(), Refusal> {
        let (name, n) = (ticker(item), lacking.len());
        let mut quote = Decimal::ZERO;
        for (i, day) in lacking.iter().enumerate() {
            busy.say(format!("backfill {name}: quoting {day}, {} of {n}", i + 1));
            let q = cx.buy(&day_buy(call, item, *day)?.quote())?;
            quote += (q["cost_usd"].as_str())
                .and_then(|c| c.parse::<Decimal>().ok())
                .unwrap_or_default();
            outcome["quote_usd"] = json!(quote);
        }
        let (mut bought, one) = (Vec::new(), [item.to_owned()]);
        for (i, day) in lacking.iter().enumerate() {
            busy.say(format!("backfill {name}: buying {day}, {} of {n}", i + 1));
            cx.buy(&day_buy(call, item, *day)?)?;
            let held = held_days(cx, &one)?;
            let landed = (held.get(item).into_iter().flatten())
                .any(|&(from, _)| ny_date(from).is_ok_and(|d| d == *day));
            if !landed {
                return Err(Refusal::new(
                    502,
                    "not_landed",
                    format!(
                        "a buy of {item}'s chain of {day} was answered, but Taji holds no chain of that day after it"
                    ),
                ));
            }
            bought.push(day.to_string());
            outcome["bought"] = json!(bought);
        }
        Ok(())
    }
}

/// A buy of `item`'s chain over New York `day` alone, inside `call`.
fn day_buy(call: &Call, item: &str, day: Date) -> Result<Buy, Refusal> {
    let next = day.checked_add(1.day()).map_err(bad)?;
    Ok(Buy::of(call, "chains")
        .word("symbols", item)
        .word("from", ny_start(day)?)
        .word("at", read_end(ny_start(next)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: i64 = 1_796_168_618;

    fn ny_ts(day: Date, h: i8, m: i8, s: i8) -> i64 {
        day.at(h, m, s, 0)
            .in_tz(NY)
            .unwrap()
            .timestamp()
            .as_second()
    }

    #[test]
    fn cut_caps_at_to_or_day_end() {
        let day = Date::constant(2026, 6, 15);
        let to_21 = ny_ts(day, 21, 0, 0);
        assert_eq!(cut(day, to_21).unwrap(), to_21);

        let next_day_noon = ny_ts(day.checked_add(1.day()).unwrap(), 12, 0, 0);
        // The day's last second would read the next day too ([`read_end`]), which the store may lack.
        assert_eq!(cut(day, next_day_noon).unwrap(), ny_ts(day, 23, 59, 58));
    }

    #[test]
    fn the_cut_reaches_a_snapshot_inside_the_spans_last_second() {
        let day = Date::constant(2026, 6, 15);
        let to = ny_ts(day, 21, 0, 0);
        let snapshot_us = (to - 1) * 1_000_000 + 500_000;
        assert!(snapshot_us <= cut(day, to).unwrap() * 1_000_000);
    }

    fn page(second: i64) -> Batch<Chains> {
        let row = serde_json::json!({
            "underlying": "$SPX", "snapshot_dt": second * 1_000_000 + 5, "contract": "SPX",
            "root": "SPX", "expiry": "2026-12-01", "strike": "5000", "right": "call", "listed": true,
            "computed": [],
        });
        Batch {
            rows: vec![serde_json::from_value(row).unwrap()],
            knowable_utc: AT,
            knowable_ms: AT * 1000,
            symbol: None,
            shut: None,
            gap: None,
            spot: None,
            scope: None,
            cursor: None,
            provider: None,
            sampled: false,
            delay_s: None,
        }
    }

    fn priced_row(second: i64, spot: Option<&str>) -> Chain {
        serde_json::from_value(serde_json::json!({
            "underlying": "$SPX", "snapshot_dt": second * 1_000_000, "contract": "SPX",
            "root": "SPX", "expiry": "2026-12-18", "strike": "6050", "right": "call", "listed": true,
            "spot": spot, "open_interest": "1000", "iv": "0.2", "computed": [],
        }))
        .unwrap()
    }

    #[test]
    fn the_prior_close_asks_ten_days_before_from_and_a_bar_ending_after_t_is_none() {
        let bar = serde_json::from_value(serde_json::json!({
            "symbol": "$SPX", "start_dt": (AT - 3_600) * 1_000_000, "knowable": AT * 1_000_000,
            "open": "1", "high": "1", "low": "1", "close": "1", "volume": "0",
        }))
        .unwrap();
        let get = |at: i64, from: i64| {
            assert_eq!((at, from), (AT, AT - 3_600 - 10 * 86_400));
            Ok(Batch {
                rows: vec![bar],
                knowable_utc: AT,
                knowable_ms: AT * 1000,
                symbol: None,
                shut: None,
                gap: None,
                spot: None,
                scope: None,
                cursor: None,
                provider: None,
                sampled: false,
                delay_s: None,
            })
        };
        let closes = prior_close(AT - 3_600, AT, get).unwrap().unwrap();
        assert_eq!(closes.at(AT - 1), None);
        assert_eq!(closes.at(AT + 1), Some(Decimal::ONE));
    }

    #[test]
    fn a_future_option_batch_priced_black76_puts_the_call_wall_at_the_heaped_strike() {
        let contract = |strike: &str, oi: &str| -> Chain {
            serde_json::from_value(serde_json::json!({
                "underlying": "NQZ26", "snapshot_dt": AT * 1_000_000, "contract": "NQZ26",
                "root": "NQ", "expiry": "2026-12-18", "strike": strike, "right": "call",
                "listed": true, "multiplier": "20", "open_interest": oi, "iv": "0.2", "computed": [],
            }))
            .unwrap()
        };
        let mut batch = page(AT);
        batch.rows = vec![
            contract("21400", "100"),
            contract("21480", "5000"),
            contract("21560", "100"),
        ];
        batch.spot = Some("21450".parse().unwrap());
        let o = opts("gamma", "all", "usd", 4.0, 15.0, true);
        let unserved = || Err(Refusal::new(501, "not_served", "no source reads it"));
        let priced = price_batch(&mut Day::default(), batch, unserved, &o).unwrap();
        let row = levels(&priced.unwrap());
        assert_eq!(row.call_wall, Some("21480".parse().unwrap()));
    }

    #[test]
    fn a_snapshot_stating_no_spot_is_priced_at_the_spot_a_read_at_its_second_states() {
        let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
        let (older, newer) = (AT - 120, AT - 60);
        let spot = |s: &str| Some(s.parse::<Decimal>().unwrap());
        let rows = [priced_row(older, None), priced_row(newer, Some("6020"))].map(|c| {
            let row = serde_json::to_value(c).unwrap();
            row.as_object().unwrap().clone()
        });
        let frame = taji_sdk::ScanFrame {
            seq: 1,
            symbol: None,
            knowable_utc: AT,
            rows: rows.into(),
        };
        let at = |second| {
            assert_eq!(second, older);
            Ok(spot("6000"))
        };
        let priced = price_day([Scanned::Rows(frame)].into_iter(), at, &o).unwrap();
        let spots: Vec<_> = priced.iter().map(|p| (p.ts_utc, Some(p.spot))).collect();
        assert_eq!(spots, [(older, spot("6000")), (newer, spot("6020"))]);
    }
}
