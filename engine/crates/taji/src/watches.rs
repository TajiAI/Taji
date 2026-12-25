//! The desk watch, an alert: a level, a move over bars or a
//! drawing on a symbol (and a second condition, both holding), or an instant
//! on a session calendar, that fires once or every time (at most once a
//! minute; an instant's repeating forms fire each step of one day's window),
//! each fire a desk note, until it is paused, triggered or expired.
//!
//! A level's feed is the hub's one live quote upstream per symbol and session, shared with
//! the wire's `hold=<ms>` reads, drained without blocking on the app's
//! poll pass. A move's bars are a [`Window`] per symbol and interval, read off
//! the app thread through `get/bars`. A drawing's level is computed each poll
//! from the annotation as it now stands, a line's in the bar-index space of
//! the span its chart loads ([`relevel`]); a drawing gone for good takes its
//! watches with it ([`drop_orphans`]). An indicator's plot is read off the
//! instance store's instance for its slot ([`watched`], [`replot`]), which is
//! the chart's own where the chart shows that indicator on that series. A
//! product's column rides the same store's slot, a one-column pick recipe
//! ([`crate::indicators::Reads::Product`]). A stored table's value is judged
//! once per compute of its table ([`tool_trip`]), off the table
//! [`crate::reach`] holds.

use serde_json::Value;
use taji_brokerage::EquitySession;
use taji_brokerage::alerts::{self, AlertDecl, AlertFire};
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::{DataProduct, Interval, Lane, StreamAsk, Subject, Update};
use taji_chart_objects::{
    Anchor, Annotation, AnnotationPrimitive, AnnotationSet, Bar, DeskId, DrawingTool,
};
use taji_indicators::defs;
use taji_indicators_host::{Found, IndicatorHost};
use taji_pane_layout::desk::{BarSession, Level, Shape};
use taji_pane_layout::{
    Alert, Condition, Day, Fired, Hours, Notify, Operand, Plot, Repeat, Schedule, Spot, State,
    ToolColumn, ToolJudged, Trigger, Watch, When,
};
use taji_trading::hub::{Feed, HistoryPlane};
use taji_types::{Timeframe, px};

use crate::table::Table;

/// What `watches/add` answers: the watch made, and what its feed and level say now.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct NewWatch {
    /// The new watch's id, a UUID.
    pub id: String,
    /// The path of the watch.
    pub node: String,
    /// The provider word streaming its symbol, `null` while none does.
    pub source: Option<String>,
    /// Why no provider streams it, `null` while one does.
    pub refused: Option<String>,
    /// A drawing or indicator condition's level at the bar now, `null` before one is read.
    pub level: Option<Level>,
    /// Why a move, a drawing or an indicator cannot be judged yet, `null` when it can.
    pub waiting: Option<String>,
}

/// What `watches/clone` answers: the copies made.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ClonedWatches {
    /// The copies' ids, in the order of the ids asked.
    pub ids: Vec<String>,
    /// The path of the Desk's watches.
    pub node: String,
}

/// What `watches/remove` answers: the id of the watch removed.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Unwatched {
    /// The removed watch's id.
    pub removed: String,
}

/// The ask every watch on `item` in `session` shares.
#[must_use]
pub fn ask(item: &Subject, session: EquitySession) -> StreamAsk {
    StreamAsk {
        product: DataProduct::Quotes,
        symbols: vec![item.clone()],
        timeframe: None,
        since_utc: None,
        session: Some(session),
        words: std::collections::BTreeMap::new(),
    }
}

/// The feed a level watch drains: its symbol's, in its session for an
/// equity, else every session the instrument trades, so one feed serves
/// every watch on it.
#[must_use]
pub fn feed_of(trigger: &Trigger) -> Option<(Subject, EquitySession)> {
    let Trigger::Level {
        symbol, session, ..
    } = trigger
    else {
        return None;
    };
    let equity = symbol.class() == Some(taji_brokerage::InstrumentClass::Equity);
    let session = if equity {
        hours(*session)
    } else {
        EquitySession::H24
    };
    Some((symbol.clone(), session))
}

/// A price off one update: a trade's price, a quote's mid when both sides are
/// positive.
#[must_use]
pub fn spot_from(update: &Update) -> Option<rust_decimal::Decimal> {
    let positive =
        |px: rust_decimal::Decimal| Some(px).filter(|p| p.is_sign_positive() && !p.is_zero());
    match update {
        Update::Trade(trade) => positive(trade.price),
        Update::Quote(quote) => Some(
            ((positive(quote.bid_price?)? + positive(quote.ask_price?)?)
                / rust_decimal::Decimal::TWO)
                .normalize(),
        ),
        _ => None,
    }
}

/// Everything since the last drain, reduced to its newest trade's price, else
/// its newest quote's mid while no trade has been taken from this feed: a mid
/// never replaces a last, or a level between the two would fire on every
/// frame. `newest` is the latest trade time (ns, `ts_event` else `ts_init`)
/// any drain took, `i64::MIN` before the first: an older trade is skipped, so
/// a vendor re-sending the regular close never pins an extended spot; a tie
/// goes to the later arrival. `Err` is the upstream's lapse words: the hold
/// is dead and must be reopened.
///
/// # Errors
/// The lapse words.
pub fn latest_spot(
    feed: &mut Feed,
    newest: &mut i64,
) -> Result<Option<rust_decimal::Decimal>, String> {
    let (mut last, mut mid, mut spot) = (None, None, None);
    for update in feed.drain() {
        spot = take_spot(&update, newest, &mut last, &mut mid)?;
    }
    Ok(spot)
}

/// Takes one `update` into `latest_spot`'s running state (`newest`, the last
/// trade price, the last quote mid) and gives the spot the state holds.
///
/// # Errors
/// The lapse or refusal words.
pub(crate) fn take_spot(
    update: &Update,
    newest: &mut i64,
    last: &mut Option<rust_decimal::Decimal>,
    mid: &mut Option<rust_decimal::Decimal>,
) -> Result<Option<rust_decimal::Decimal>, String> {
    match update {
        Update::Trade(trade) => {
            let at = trade.ts_event.unwrap_or(trade.ts_init);
            if at >= *newest
                && let Some(price) = spot_from(update)
            {
                (*newest, *last) = (at, Some(price));
            }
        }
        Update::Quote(_) => *mid = spot_from(update).or(*mid),
        Update::Lapsed { reason, .. } => return Err(reason.clone()),
        Update::Refused(missing) => {
            return Err(taji_trading::hub::reason(&missing.error).to_string());
        }
        _ => {}
    }
    Ok(last.or(mid.filter(|_| *newest == i64::MIN)))
}

/// The fires a watch keeps; the notes keep every one.
const FIRES_KEPT: usize = 100;

/// An every-time alert's floor between fires, once a minute.
pub const EVERY_SECS: i64 = 60;

/// The most bars a move counts back.
pub const BARS_MAX: u32 = 300;

/// Whether `spot` trips an active level `watch`, and the record if it does.
/// `closes` are its interval's closed bars, oldest first: a move compares the
/// spot (the forming bar's close) with the close `bars` back, and holds no
/// fire until that many are read. Every condition must hold on this poll.
///
/// Each crossing, entering or exiting needs two polls — the first seeds the
/// side — so a relaunch never fires one off a side this process did not observe.
/// `zone` is the display timezone its schedule's hours are read in.
pub fn trip(
    watch: &mut Watch,
    spot: f64,
    closes: &[f64],
    now_utc: i64,
    zone: &jiff::tz::TimeZone,
) -> Option<Fired> {
    // A reload this poll ([`slots`]) seeds the sides below and fires nothing.
    let rebased = std::mem::take(&mut watch.rebased);
    let Trigger::Level { condition, and, .. } = &watch.trigger else {
        return None;
    };
    if watch.state != State::Active {
        return None;
    }
    let mut tripped = !rebased;
    // Every condition is asked, so each side is seeded on the same poll.
    for (condition, side) in std::iter::once(condition)
        .chain(and)
        .zip(&mut watch.last_side)
    {
        tripped &= holds(condition, spot, closes, watch.level, watch.of_value, side);
    }
    let cooling = watch.alert.repeat == Repeat::Every
        && watch
            .fires
            .last()
            .is_some_and(|last| now_utc - last.at_utc < EVERY_SECS);
    if !tripped || cooling {
        return None;
    }
    let fired = Fired {
        at_utc: now_utc,
        price: Some(spot),
        read: false,
        muted: false,
        logged_utc: None,
    };
    Some(record(watch, fired, zone))
}

/// Whether `condition` reads a stored table's value, which has no series and
/// so no interval.
fn tabled(condition: &Condition) -> bool {
    matches!(
        condition,
        Condition::Indicator {
            of: Operand::Tool { .. },
            ..
        }
    )
}

/// The stored table's value a watch's condition reads, its `of`.
#[must_use]
pub fn tool_of(trigger: &Trigger) -> Option<&ToolColumn> {
    match trigger {
        Trigger::Level {
            condition:
                Condition::Indicator {
                    of: Operand::Tool { tool },
                    ..
                },
            ..
        } => Some(tool),
        _ => None,
    }
}

/// A watch's table value labelled off `table`, the stored table it names
/// ([`crate::reach::label`]), and judged on it as it stands, which fires
/// nothing: an add or an edit fires only at a later compute. A table never
/// computed (`computed_utc` 0) seeds nothing, nor does any other watch.
///
/// # Errors
/// No such table or column, in the wire's words.
pub fn tooled(watch: &mut Watch, table: Option<&Table>) -> Result<(), String> {
    if let Trigger::Level {
        condition:
            Condition::Indicator {
                of: Operand::Tool { tool },
                ..
            },
        ..
    } = &mut watch.trigger
    {
        tool.label = Some(crate::reach::label(tool, table)?);
    }
    watch.tool = table
        .filter(|table| table.computed_utc > 0)
        .and_then(|table| tool_judgement(&watch.trigger, table));
    Ok(())
}

/// A table value's condition on `table`: whether its symbol's value holds
/// against its bounds. `None` for another condition.
fn tool_judgement(trigger: &Trigger, table: &Table) -> Option<ToolJudged> {
    let Trigger::Level {
        symbol,
        condition:
            Condition::Indicator {
                when,
                of: Operand::Tool { tool },
                price,
                upper,
                ..
            },
        ..
    } = trigger
    else {
        return None;
    };
    let number = |one: &Option<Operand>| match one {
        Some(Operand::Value(value)) => Some(*value),
        _ => None,
    };
    let (a, b) = (number(price)?, number(upper));
    let (lo, hi) = b.map_or((a, a), |b| (a.min(b), a.max(b)));
    let value = crate::reach::cell(table, &tool.column, &symbol.to_string()).map(|cell| cell.value);
    Some(ToolJudged {
        computed_utc: table.computed_utc,
        held: value.is_some_and(|value| against(*when, value, lo, hi, &mut None)),
    })
}

/// Whether an active table value's `watch` fires on `table`, the stored
/// table it reads, and the record if it does. It is judged once per compute
/// that passes its last (`Watch.tool`), and fires when its condition holds
/// now and did not at the last; the first compute after none seeds it
/// without judging, and a table never computed is not judged.
pub fn tool_trip(
    watch: &mut Watch,
    table: Option<&Table>,
    spot: Option<f64>,
    now_utc: i64,
    zone: &jiff::tz::TimeZone,
) -> Option<Fired> {
    if watch.state != State::Active {
        return None;
    }
    let table = table.filter(|table| {
        table.computed_utc > 0
            && (watch.tool).is_none_or(|was| table.computed_utc > was.computed_utc)
    })?;
    let now = tool_judgement(&watch.trigger, table)?;
    let was = watch.tool.replace(now);
    if !(now.held && was.is_some_and(|was| !was.held)) {
        return None;
    }
    let fired = Fired {
        at_utc: now_utc,
        price: spot,
        read: false,
        muted: false,
        logged_utc: None,
    };
    Some(record(watch, fired, zone))
}

/// Whether `condition` holds at `spot`, `last` its side at the last poll;
/// `level` a drawing's or an indicator's bounds at this poll, `None` while it
/// has none; `of` an indicator condition's source value, judged in place of
/// the spot, `closes` then its plot's.
fn holds(
    condition: &Condition,
    spot: f64,
    closes: &[f64],
    level: Option<Level>,
    of: Option<f64>,
    last: &mut Option<bool>,
) -> bool {
    match *condition {
        // Nothing to judge this poll keeps the side, as a drawing's does.
        Condition::Indicator {
            when, value, bars, ..
        } => match (of, level) {
            (None, _) => false,
            (Some(at), _) if when.moving() => moved(
                when,
                value.unwrap_or_default(),
                bars.unwrap_or(1),
                at,
                closes,
            ),
            (Some(at), Some(Level::Price(price))) => against(when, at, price, price, last),
            (Some(at), Some(Level::Band { upper, lower })) => against(when, at, lower, upper, last),
            _ => false,
        },
        Condition::Price { when, price, upper } => {
            let upper = upper.unwrap_or(price);
            against(when, spot, price.min(upper), price.max(upper), last)
        }
        // No level this poll judges nothing and keeps the side: only a drag or
        // a lasting refusal clears it ([`relevel`]).
        Condition::Drawing { when, .. } => match level {
            None => false,
            Some(Level::Price(price)) => against(when, spot, price, price, last),
            Some(Level::Band { upper, lower }) => against(when, spot, lower, upper, last),
            Some(Level::Time { time, opened }) => {
                let side = opened >= time;
                last.replace(side) == Some(false) && side
            }
        },
        Condition::Move { when, value, bars } => moved(when, value, bars, spot, closes),
    }
}

/// Whether `at` has moved `value` (a percent for a `_pct` word) from the
/// close `bars` back in `closes`.
fn moved(when: When, value: f64, bars: u32, at: f64, closes: &[f64]) -> bool {
    let Some(back) = closes
        .len()
        .checked_sub(bars as usize)
        .and_then(|at| closes.get(at))
    else {
        return false;
    };
    let moved = if matches!(when, When::MovingUp | When::MovingUpPct) {
        at - back
    } else {
        back - at
    };
    if when.percent() {
        *back > 0.0 && moved >= value / 100.0 * back
    } else {
        moved >= value
    }
}

/// Whether `when` holds at `spot` against the level `lo` (`hi` a band's top):
/// a side is `spot >= lo`, inside the band for a channel word; above is over
/// the top, below under the bottom.
fn against(when: When, spot: f64, lo: f64, hi: f64, last: &mut Option<bool>) -> bool {
    let side = if when.channel() {
        spot > lo && spot < hi
    } else {
        spot >= lo
    };
    let was = last.replace(side);
    match when {
        When::Above => spot > hi,
        When::Below => spot < lo,
        When::Crosses => was.is_some_and(|was| was != side),
        When::CrossesUp | When::EnteringChannel => was == Some(false) && side,
        When::CrossesDown | When::ExitingChannel => was == Some(true) && !side,
        When::InsideChannel => side,
        When::OutsideChannel => !side,
        When::MovingUp | When::MovingDown | When::MovingUpPct | When::MovingDownPct => false,
    }
}

/// The sound lengths the dialog offers: once, 3 to 30 seconds, a minute.
const SOUND_SECS: [u32; 6] = [0, 3, 5, 10, 30, 60];

/// `HH:MM` as minutes into the day.
fn clock(text: &str) -> Option<u32> {
    let (h, m) = text.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && text.len() == 5).then_some(h * 60 + m)
}

/// The display timezone `name` (`ui/display_tz`, an IANA name) a schedule is
/// read in; UTC, said, for a name the zone database lacks.
#[must_use]
pub fn zone(name: &str) -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get(name).unwrap_or_else(|err| {
        log::warn!("watches: display zone {name}: {err}; schedules read in UTC");
        jiff::tz::TimeZone::UTC
    })
}

/// Whether `schedule` lets a fire at `at_utc` be told, its hours read in `zone`.
#[must_use]
pub fn open(schedule: &Schedule, at_utc: i64, zone: &jiff::tz::TimeZone) -> bool {
    const WEEKDAYS: [Day; 5] = [Day::Mo, Day::Tu, Day::We, Day::Th, Day::Fr];
    let (days, from, to): (&[Day], u32, u32) = match schedule {
        Schedule::Named(Hours::Always) => return true,
        Schedule::Named(Hours::Weekdays) => (&WEEKDAYS, 0, 0),
        Schedule::Named(Hours::Working) => (&WEEKDAYS, 9 * 60, 18 * 60),
        Schedule::Custom { days, from, to } => match (clock(from), clock(to)) {
            (Some(from), Some(to)) => (days, from, to),
            _ => return true,
        },
    };
    let Ok(at) = jiff::Timestamp::from_second(at_utc) else {
        return true;
    };
    let wall = at.to_zoned_datetime(zone.clone());
    let minute =
        u32::from(wall.hour().unsigned_abs()) * 60 + u32::from(wall.minute().unsigned_abs());
    let monday_first = |back: i64| {
        let day = (i64::from(wall.weekday().to_monday_zero_offset()) - back).rem_euclid(7);
        days.contains(
            &[
                Day::Mo,
                Day::Tu,
                Day::We,
                Day::Th,
                Day::Fr,
                Day::Sa,
                Day::Su,
            ][day as usize],
        )
    };
    match from.cmp(&to) {
        std::cmp::Ordering::Equal => monday_first(0),
        std::cmp::Ordering::Less => monday_first(0) && (from..to).contains(&minute),
        // A span past midnight belongs to the day it starts on.
        std::cmp::Ordering::Greater => {
            (monday_first(0) && minute >= from) || (monday_first(1) && minute < to)
        }
    }
}

/// Where an instant's next fire is asked from: the last one, else when the watch was added.
fn since(watch: &Watch) -> Option<jiff::Timestamp> {
    let at = watch.fires.last().map_or(watch.added_utc, |f| f.at_utc);
    jiff::Timestamp::from_second(at).ok()
}

/// Whether `watch` is an instant of a repeating form with a later step in the
/// ET day of the one at `at_utc`.
fn steps_on(watch: &Watch, at_utc: i64) -> bool {
    let Trigger::Instant { fire, calendar } = watch.trigger else {
        return false;
    };
    if !matches!(
        fire,
        AlertFire::EtWallRepeating { .. } | AlertFire::BeforeSessionEndRepeating { .. }
    ) {
        return false;
    }
    let Ok(at) = jiff::Timestamp::from_second(at_utc) else {
        return false;
    };
    let Ok(next) = alerts::next_fire(at, fire, calendar, "watch") else {
        return false;
    };
    let Ok(zone) = jiff::tz::TimeZone::get("America/New_York") else {
        return false;
    };
    next.to_zoned_datetime(zone.clone()).date() == at.to_zoned_datetime(zone).date()
}

/// A fire kept, muted outside its schedule, and a once-only watch stopped by it
/// unless its instant has more steps today.
fn record(watch: &mut Watch, mut fired: Fired, zone: &jiff::tz::TimeZone) -> Fired {
    fired.muted = !open(&watch.alert.notify.schedule, fired.at_utc, zone);
    watch.fires.push(fired.clone());
    if watch.fires.len() > FIRES_KEPT {
        watch.fires.remove(0);
    }
    if watch.alert.repeat == Repeat::Once && !steps_on(watch, fired.at_utc) {
        watch.state = State::Triggered;
    }
    fired
}

/// Whether an active or paused `watch` is past its expiry at `now_utc`: it is
/// then `Expired`, and the caller says so.
pub fn expire(watch: &mut Watch, now_utc: i64) -> bool {
    let due = matches!(watch.state, State::Active | State::Paused)
        && watch.alert.expires_utc.is_some_and(|at| at <= now_utc);
    if due {
        watch.state = State::Expired;
    }
    due
}

/// Sets what `watch`'s feed reads; whether its row is framed for it: a first price or its last one gone, a source or a
/// refusal that changed. A tick alone frames nothing.
pub fn fed(
    watch: &mut Watch,
    spot: Option<f64>,
    source: &Option<String>,
    refused: Option<String>,
) -> bool {
    let moved = watch.spot.is_some() != spot.is_some()
        || watch.source != *source
        || watch.refused != refused;
    watch.spot = spot;
    watch.source.clone_from(source);
    watch.refused = refused;
    moved
}

/// The note a fired level writes: its message and the spot, where the feed
/// holds one.
#[must_use]
pub fn note_text(watch: &Watch, spot: Option<f64>) -> String {
    match spot {
        Some(spot) => format!(
            "{}: {}",
            watch.message(),
            taji_pane_layout::price_words(spot)
        ),
        None => watch.message(),
    }
}

/// [`note_text`], then for each operand read off a plot, a product or a table
/// ` · <its words>: <its badge>`, and `, written on this desk` after a Desk
/// custom's, or a stored table's column a Desk custom computed. A product a
/// written plugin serves (`written`, [`crate::plugin::Registry::written`]),
/// or a stored table's column one computed, wears its `Sourced`: its
/// `<id>@N` before the badge ([`crate::badge::Sourced::tested`]), the hosts
/// it reaches after; a table's column wears the badge its table row does
/// ([`crate::table::Table::folds`]), a count none. The badge is the one of a
/// study testing this watch's own condition, else the operand's own.
#[must_use]
pub fn fire_text(
    watch: &Watch,
    spot: Option<f64>,
    host: &IndicatorHost,
    desk: DeskId,
    dir: Option<&std::path::Path>,
    written: crate::wire::data::WrittenOf<'_>,
) -> String {
    let mut text = note_text(watch, spot);
    let signals: Vec<_> = (watch.trigger.operands())
        .filter_map(|operand| Some((operand, crate::badge::operand_signal(operand, host, desk)?)))
        .collect();
    if signals.is_empty() {
        return text;
    }
    let studies = dir.map(crate::study::runs::studies).unwrap_or_default();
    let badge =
        |signal: &crate::badge::Signal| crate::badge::badge_on(&studies, signal, &watch.trigger);
    for (operand, signal) in signals {
        let (yours, sourced) = match operand {
            Operand::Tool { tool } => {
                let table = dir.and_then(|dir| crate::reach::stored(dir, &tool.table));
                let table = table.as_ref();
                (
                    table.is_some_and(|table| table.custom(&tool.column).is_some()),
                    table.and_then(|table| {
                        let mut sourced = table.written(&tool.column)?.clone();
                        if let Some(folded) = table.folds(&tool.column) {
                            sourced.tested(badge(&folded));
                        }
                        Some(sourced)
                    }),
                )
            }
            Operand::Product { product } => (
                false,
                written(&product.name).map(|(name, hosts, added)| {
                    let reach = crate::badge::reach(&name, &hosts, &added);
                    let mut sourced = crate::badge::Sourced::written(name, reach);
                    sourced.tested(badge(&signal));
                    sourced
                }),
            ),
            _ => (matches!(signal, crate::badge::Signal::Custom(_)), None),
        };
        let Some(sourced) = sourced else {
            text += &format!(" · {}: {}", operand.words(), badge(&signal).text);
            if yours {
                text += &format!(", {}", crate::badge::WRITTEN_HERE);
            }
            continue;
        };
        text += &format!(
            " · {}: {}",
            operand.words(),
            sourced.said.unwrap_or_default()
        );
        // Without a badge, `said` already ends on the hosts.
        if let (Some(_), Some(reach)) = (&sourced.badge, &sourced.reach) {
            text += &format!(". {}", reach.trim_end_matches('.'));
        }
    }
    text
}

/// The note an expired watch writes.
#[must_use]
pub fn expired_text(watch: &Watch) -> String {
    format!("{}: expired", watch.message())
}

/// The next instant an active instant `watch` lands on after its last fire, or
/// after it was added; `None` for a level, a stopped watch, or a fire no session day ever reaches.
#[must_use]
pub fn next_utc(watch: &Watch) -> Option<i64> {
    let Trigger::Instant { fire, calendar } = watch.trigger else {
        return None;
    };
    if watch.state != State::Active {
        return None;
    }
    alerts::next_fire(since(watch)?, fire, calendar, "watch")
        .ok()
        .map(|at| at.as_second())
}

/// Whether an active instant `watch` is due at `now_utc`: the note when it is,
/// the fire recorded. It fires at the instant itself, however late the
/// poll that finds it (a late one keeps when it was logged), one step a poll. `zone` as [`trip`]'s.
pub fn ring(watch: &mut Watch, now_utc: i64, zone: &jiff::tz::TimeZone) -> Option<String> {
    let Trigger::Instant { fire, calendar } = watch.trigger else {
        return None;
    };
    if watch.state != State::Active {
        return None;
    }
    let decl = [AlertDecl {
        name: String::new(),
        fire,
        calendar,
    }];
    let now = jiff::Timestamp::from_second(now_utc).ok()?;
    let (at, _) = *alerts::due(&decl, since(watch)?, now).first()?;
    record(
        watch,
        Fired {
            at_utc: at.as_second(),
            price: None,
            read: false,
            muted: false,
            logged_utc: (now_utc != at.as_second()).then_some(now_utc),
        },
        zone,
    );
    let et = at.to_zoned_datetime(jiff::tz::TimeZone::get("America/New_York").ok()?);
    Some(format!(
        "{}: {:02}:{:02} ET",
        watch.message(),
        et.hour(),
        et.minute()
    ))
}

/// A wire `fire` and its optional `calendar`, refused when no session day
/// ever reaches the fire.
///
/// # Errors
/// What is wrong with it, in the wire's words.
pub fn instant(fire: AlertFire, calendar: Option<SessionCalendar>) -> Result<Trigger, String> {
    let calendar = calendar.unwrap_or(SessionCalendar::UsEquities);
    alerts::next_fire(taji_types::clock::now(), fire, calendar, "watch")
        .map_err(|e| format!("fire: {e}"))?;
    Ok(Trigger::Instant { fire, calendar })
}

/// Whether a live (active or paused) watch on `held` already says this. A
/// stopped one does not count — the same trigger is watchable again.
#[must_use]
pub fn duplicate(held: &[Watch], trigger: &Trigger) -> bool {
    held.iter().any(|watch| {
        matches!(watch.state, State::Active | State::Paused) && watch.trigger == *trigger
    })
}

/// The members of a watch's row that `add` takes ([`said`]); the row's own
/// (`id`, `state`, `fires`, a drawing's `shape`) are not.
const FIELDS: [&str; 18] = [
    "symbol",
    "session",
    "when",
    "of",
    "drawing",
    "price",
    "upper",
    "value",
    "bars",
    "interval",
    "and",
    "fire",
    "calendar",
    "trigger",
    "expires_utc",
    "message",
    "name",
    "notify",
];

/// A member an alert body may state: absent, `null` or a value. `add` reads
/// `null` as absent; `edit` as clearing the watch's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Said<T> {
    #[default]
    Absent,
    Null,
    Is(T),
}

impl<T> Said<T> {
    #[must_use]
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    /// The value, `None` for absent and `null` alike.
    #[must_use]
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Is(value) => Some(value),
            _ => None,
        }
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Said<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Option::<T>::deserialize(deserializer)?.map_or(Self::Null, Self::Is))
    }
}

impl<T: serde::Serialize> serde::Serialize for Said<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Is(value) => value.serialize(serializer),
            _ => serializer.serialize_none(),
        }
    }
}

impl<T: schemars::JsonSchema> schemars::JsonSchema for Said<T> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        <Option<T> as schemars::JsonSchema>::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <Option<T> as schemars::JsonSchema>::json_schema(generator)
    }
}

/// One condition of an alert: a price level, a move, a drawing's level or an
/// indicator's, by the members it states.
#[derive(
    Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct AlertCondition {
    /// `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
    /// An annotation's id on the Desk: the level is the drawing's, computed each poll.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub drawing: Option<uuid::Uuid>,
    /// An indicator's plot the condition reads in place of the price; absent, `"price"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<Operand>,
    /// A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<Operand>,
    /// A channel's upper edge, as `price` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper: Option<Operand>,
    /// A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// A move's closed bars back, 1-300.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<u32>,
}

/// The members of an alert's notification a body names; an `add` takes the
/// default for the rest, an `edit` the watch's own.
#[derive(
    Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct NotifyKeys {
    /// Show the window's toast; default `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toast: Option<bool>,
    /// Play the sound; default `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<bool>,
    /// How long the sound plays: `0` once (the default), else `3`, `5`, `10`, `30` or `60`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_secs: Option<u32>,
    /// `24/7` (the default), `weekdays`, `working` (Mo-Fr 09:00-18:00) or `{days, from, to}`: `days` some of `mo`..`su`, `from` and `to` `HH:MM` in the display timezone. A fire outside it still fires, notes and logs, `muted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// Start a turn of your agent on a fire; default `false`. On the agent's token it waits for your approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
}

/// An alert's members: what `watches/add` takes, and what `watches/edit` changes over the watch's own (`null` clears one).
/// A level states `symbol`, `when` and `price` (a channel's `upper` too); a move `when`, `value`, `bars` and `interval`; a
/// drawing `drawing` and `when`; an indicator's condition `of` or a plot for a bound; an instant `fire` and `calendar`.
#[derive(
    Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct AlertSpec {
    /// The item watched, `kind:key`; a drawing's absent is the symbol holding it.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub symbol: Said<String>,
    /// The session its spot drains in and a drawing's or an indicator's bars are read in: `regular`, `extended` or `24h`; absent, the chart's.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub session: Said<BarSession>,
    /// `crosses`, `crosses_up`, `crosses_down`, `above`, `below`, `entering_channel`, `exiting_channel`, `inside_channel`, `outside_channel`, `moving_up`, `moving_down`, `moving_up_pct` or `moving_down_pct`.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub when: Said<When>,
    /// An annotation's id on the Desk: the level is the drawing's, computed each poll.
    #[serde(skip_serializing_if = "Said::is_absent")]
    #[schemars(with = "Said<String>")]
    pub drawing: Said<uuid::Uuid>,
    /// An indicator's plot the condition reads in place of the price; absent, `"price"`.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub of: Said<Operand>,
    /// A level, or a channel's lower edge: a positive number, `"price"` or an indicator's plot.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub price: Said<Operand>,
    /// A channel's upper edge, as `price` is.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub upper: Said<Operand>,
    /// A move's size, in price or for `_pct` words in percent of the close `bars` back (at least 0.01).
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub value: Said<f64>,
    /// A move's closed bars back, 1-300.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub bars: Said<u32>,
    /// The interval word a move, a drawing, an indicator or a product's column is counted in; absent, the chart pane's, which a product's column does not take.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub interval: Said<String>,
    /// One more condition, a price's or a move's, both holding on one poll.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub and: Said<Vec<AlertCondition>>,
    /// An instant on a session calendar in place of a level: `{"kind": "et_wall", "hour", "minute"}`, `et_wall_repeating`, `before_session_end` or `before_session_end_repeating`.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub fire: Said<AlertFire>,
    /// The instant's calendar: `us-equities` (the default), `cme-equity-index-futures`, `cme-globex`, `cme-grains`, `cme-livestock` or `cme-crypto`.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub calendar: Said<SessionCalendar>,
    /// `once` (the default: one fire, then `triggered`) or `every` (a level's alone: at most once a minute while the condition holds).
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub trigger: Said<Repeat>,
    /// A UTC second after now; `null` Open-ended. Past it the alert is `expired`.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub expires_utc: Said<i64>,
    /// What a fire says; empty, the default.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub message: Said<String>,
    /// The alert's name.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub name: Said<String>,
    /// How the window tells the user.
    #[serde(skip_serializing_if = "Said::is_absent")]
    pub notify: Said<NotifyKeys>,
}

impl AlertSpec {
    /// The first condition's members.
    fn head(&self) -> AlertCondition {
        AlertCondition {
            when: self.when.value().copied(),
            drawing: self.drawing.value().copied(),
            of: self.of.value().cloned(),
            price: self.price.value().cloned(),
            upper: self.upper.value().cloned(),
            value: self.value.value().copied(),
            bars: self.bars.value().copied(),
        }
    }
}

/// An edit of one watch: the members to change over its own.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AlertEdit {
    /// The watch's id, a UUID.
    #[schemars(with = "String")]
    pub id: uuid::Uuid,
    #[serde(flatten)]
    pub changes: AlertSpec,
}

/// An `add` body: a level `{symbol, when, price, upper?}`, a move's `{symbol,
/// when, value, bars, interval?}` or a drawing's `{drawing, when, symbol,
/// interval?}` (`symbol` named by [`holder`] where absent), each with `and: [condition]` (at most one, a price's or a
/// move's keys), or `{fire, calendar?}`; and the [`Alert`] options. An
/// indicator condition's source `of` and its `price` and `upper` are
/// operands ([`Operand`]); its `interval` too is the chart's when absent, but
/// a product's column names one. The symbol
/// is one item, as a pane binds it. A move or a drawing with no `interval`
/// takes the chart's, [`chart_interval`]; a drawing's shape is its
/// annotation's, [`bind`]. A level's `session`, `regular` or `extended`, is
/// its chart's when absent ([`bind`]).
///
/// # Errors
/// What is wrong with it, in the wire's words.
pub fn adding(spec: &AlertSpec, now_utc: i64) -> Result<(Trigger, Alert), String> {
    let repeat = spec.trigger.value().copied().unwrap_or_default();
    let expires_utc = match spec.expires_utc.value() {
        None => None,
        Some(&at) if at > now_utc => Some(at),
        Some(_) => return Err("expires_utc is a UTC second after now".into()),
    };
    let message = spec
        .message
        .value()
        .map_or_else(String::new, |text| text.trim().to_string());
    let name = (spec.name.value().map(|text| text.trim()))
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let alert = Alert {
        repeat,
        expires_utc,
        message,
        name,
        notify: notify_of(spec.notify.value())?,
    };
    if let Some(&fire) = spec.fire.value() {
        if repeat == Repeat::Every {
            return Err("an instant fires once".into());
        }
        return instant(fire, spec.calendar.value().copied()).map(|trigger| (trigger, alert));
    }
    let condition = condition_of(&spec.head())?;
    let drawn = matches!(condition, Condition::Drawing { .. });
    let symbol = match spec.symbol.value().map(|symbol| symbol.trim()) {
        Some(symbol) if !symbol.is_empty() => {
            taji_brokerage::parse_item(symbol).map_err(|why| format!("symbol {why}"))?
        }
        _ if drawn => {
            return Err(format!(
                "no drawing {}",
                spec.drawing
                    .value()
                    .map(ToString::to_string)
                    .unwrap_or_default()
            ));
        }
        _ => return Err("symbol".into()),
    };
    let tooled = |one: &AlertCondition| {
        [&one.of, &one.price, &one.upper]
            .into_iter()
            .any(|one| matches!(one, Some(Operand::Tool { .. })))
    };
    let more = spec.and.value().map_or(&[][..], Vec::as_slice);
    if !more.is_empty() && (tooled(&spec.head()) || more.iter().any(tooled)) {
        return Err(TOOL_ALONE.into());
    }
    let and: Vec<Condition> = match spec.and.value() {
        None => Vec::new(),
        Some(more) if more.len() <= 1 => more
            .iter()
            .map(|one| condition_of(one).map_err(|why| format!("and: {why}")))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("and is at most one condition".into()),
    };
    beside(&and)?;
    let plotted = matches!(condition, Condition::Indicator { .. }) && !tabled(&condition);
    if drawn && and.iter().any(|one| one.when().moving()) {
        return Err("and: a drawing's alert takes a price condition beside it, not a move".into());
    }
    if plotted && and.iter().any(|one| one.when().moving()) {
        return Err(
            "and: an indicator's alert takes a price condition beside it, not a move".into(),
        );
    }
    let moving = drawn
        || plotted
        || std::iter::once(&condition)
            .chain(&and)
            .any(|one| one.when().moving());
    let interval = (spec.interval.value())
        .map(|word| {
            Timeframe::from_word(word)
                .map(|tf| tf.to_string())
                .ok_or_else(|| format!("interval {word}: {}", taji_types::INTERVAL_WORDS))
        })
        .transpose()?;
    if interval.is_none()
        && (condition.operands().into_iter().flatten())
            .any(|one| matches!(one, Operand::Product { .. }))
    {
        return Err("interval: a product's column is read per bar".into());
    }
    let session = spec.session.value().copied().unwrap_or(BarSession::Regular);
    Ok((
        Trigger::Level {
            symbol,
            condition,
            interval: interval.filter(|_| moving),
            and,
            session,
        },
        alert,
    ))
}

/// Whether `and` may stand beside a trigger's first condition: a drawing or
/// an indicator condition is the first, since the operands an alert computes
/// and a replay judges are the first condition's alone.
///
/// # Errors
/// The sentence naming which.
pub fn beside(and: &[Condition]) -> Result<(), String> {
    if and
        .iter()
        .any(|one| matches!(one, Condition::Drawing { .. }))
    {
        return Err("and: a drawing is the first condition".into());
    }
    if and
        .iter()
        .any(|one| matches!(one, Condition::Indicator { .. }))
    {
        return Err("and: an indicator condition is the first condition".into());
    }
    Ok(())
}

/// `keys` over the default notification.
fn notify_of(keys: Option<&NotifyKeys>) -> Result<Notify, String> {
    let mut notify = Notify::default();
    if let Some(keys) = keys {
        notify.toast = keys.toast.unwrap_or(notify.toast);
        notify.sound = keys.sound.unwrap_or(notify.sound);
        notify.sound_secs = keys.sound_secs.unwrap_or(notify.sound_secs);
        notify.schedule = keys.schedule.clone().unwrap_or(notify.schedule);
        notify.agent = keys.agent.unwrap_or(notify.agent);
    }
    if !SOUND_SECS.contains(&notify.sound_secs) {
        return Err("sound_secs is 0, 3, 5, 10, 30 or 60".into());
    }
    if let Schedule::Custom { days, from, to } = &notify.schedule
        && (days.is_empty() || clock(from).is_none() || clock(to).is_none())
    {
        return Err("schedule is 24/7, weekdays, working or {days, from, to} (HH:MM)".into());
    }
    Ok(notify)
}

/// An indicator condition: `of` or a bound a plot. A move takes `value` and
/// `bars` as a price's does; a level any finite value against a plot, a
/// price above 0; a channel two bounds, not one value twice.
fn indicator_condition(
    when: When,
    of: Operand,
    price: Option<Operand>,
    upper: Option<Operand>,
    body: &AlertCondition,
) -> Result<Condition, String> {
    let (value, bars) = if when.moving() {
        let Condition::Move { value, bars, .. } = move_of(when, body)? else {
            unreachable!("a move's keys make a move")
        };
        (Some(value), Some(bars))
    } else {
        (None, None)
    };
    let bound = |one: Option<Operand>, key: &str| -> Result<Option<Operand>, String> {
        let one = one.ok_or_else(|| format!("{key}, a number, \"price\" or an indicator"))?;
        match (&of, &one) {
            (Operand::Price(_), Operand::Price(_)) => {
                Err(format!("{key}: the price against itself is no condition"))
            }
            (Operand::Price(_), Operand::Value(v)) if *v <= 0.0 => {
                Err(format!("{key}, a price above 0"))
            }
            _ => Ok(Some(one)),
        }
    };
    let (price, upper) = match (when.moving(), when.channel()) {
        (true, _) => (None, None),
        (false, false) => (bound(price, "price")?, None),
        (false, true) => {
            let (price, upper) = (bound(price, "price")?, bound(upper, "upper")?);
            if price == upper {
                return Err("upper, a channel's other bound".into());
            }
            (price, upper)
        }
    };
    Ok(Condition::Indicator {
        when,
        of,
        price,
        upper,
        value,
        bars,
    })
}

/// A table's value read on a `when` that compares with an earlier value.
const TOOL_WHEN: &str = "a table's value is judged once per compute of its table, against no earlier value: when is above, below, inside_channel or outside_channel";
/// A table's value as a bound, or against one that is no number.
const TOOL_BOUND: &str =
    "a table's value is judged against a number: of is the table's value, price and upper numbers";
/// A table's value in `and`, or `and` beside one.
const TOOL_ALONE: &str = "and: a table's value is judged alone, with no condition beside it";

/// Whether a condition reading a table's value can be judged once per
/// compute of its table: on `of`, against numbers, on a `when` that reads
/// no earlier value.
fn tool_judged(
    when: When,
    of: &Operand,
    price: Option<&Operand>,
    upper: Option<&Operand>,
) -> Result<(), String> {
    let tool = |one: Option<&Operand>| matches!(one, Some(Operand::Tool { .. }));
    if !(tool(Some(of)) || tool(price) || tool(upper)) {
        return Ok(());
    }
    if !matches!(
        when,
        When::Above | When::Below | When::InsideChannel | When::OutsideChannel
    ) {
        return Err(TOOL_WHEN.into());
    }
    let number = |one: Option<&Operand>| matches!(one, None | Some(Operand::Value(_)));
    if !tool(Some(of)) || !number(price) || !number(upper) {
        return Err(TOOL_BOUND.into());
    }
    Ok(())
}

/// A move's `value` (a percent at least 0.01) and `bars` (1..300).
fn move_of(when: When, body: &AlertCondition) -> Result<Condition, String> {
    let positive = body.value.filter(|value| value.is_finite() && *value > 0.0);
    let value = if when.percent() {
        positive
            .filter(|value| *value >= 0.01)
            .ok_or("value, a percent of at least 0.01")?
    } else {
        positive.ok_or("value, a move above 0")?
    };
    let bars = (body.bars)
        .filter(|bars| (1..=BARS_MAX).contains(bars))
        .ok_or("bars is a whole number 1-300")?;
    Ok(Condition::Move { when, value, bars })
}

/// One condition's keys: `when` and `price` (a channel's `upper` too), a
/// move's `value` (a percent at least 0.01) and `bars` (1..300), or a
/// drawing's id, its shape [`bind`]'s; with a plot for `of` or a bound,
/// [`indicator_condition`].
fn condition_of(body: &AlertCondition) -> Result<Condition, String> {
    let when = body
        .when
        .ok_or_else(|| format!("when is {}", When::ALL.map(When::word).join(", ")))?;
    if let Some(drawing) = body.drawing {
        return Ok(Condition::Drawing {
            when,
            drawing,
            shape: Shape::TrendLine,
        });
    }
    let of = body.of.clone().unwrap_or(Operand::Price(Spot::Price));
    if matches!(of, Operand::Value(_)) {
        return Err("of is \"price\" or {indicator: {name, params, plot}}".into());
    }
    let (price, upper) = (body.price.clone(), body.upper.clone());
    tool_judged(when, &of, price.as_ref(), upper.as_ref())?;
    let plot = |one: &Option<Operand>| one.as_ref().is_some_and(Operand::read);
    let plotted = of.read() || (!when.moving() && plot(&price)) || (when.channel() && plot(&upper));
    if plotted {
        return indicator_condition(when, of, price, upper, body);
    }
    if when.moving() {
        return move_of(when, body);
    }
    if [&price, &upper]
        .iter()
        .any(|one| matches!(one, Some(Operand::Price(_))))
    {
        return Err("price: the price against itself is no condition".into());
    }
    let positive = |one: &Option<Operand>| match one {
        Some(Operand::Value(price)) if price.is_finite() && *price > 0.0 => Some(*price),
        _ => None,
    };
    let price = positive(&price).ok_or("price is missing: send the level as a number above 0")?;
    let upper = if when.channel() {
        Some(
            positive(&upper)
                .filter(|upper| *upper != price)
                .ok_or("upper, a channel's other price")?,
        )
    } else {
        None
    };
    Ok(Condition::Price { when, price, upper })
}

/// A move's or a drawing's interval when its body named none: the chart's,
/// `chart`.
pub fn chart_interval(trigger: &mut Trigger, chart: Timeframe) {
    if let Trigger::Level {
        condition,
        interval,
        and,
        ..
    } = trigger
        && interval.is_none()
        && std::iter::once(&*condition).chain(&*and).any(|one| {
            one.when().moving()
                || matches!(one, Condition::Drawing { .. })
                || matches!(one, Condition::Indicator { .. }) && !tabled(one)
        })
    {
        *interval = Some(chart.to_string());
    }
}

/// `symbol`'s chart session at `tf`: the pane's `pick` (its default when it
/// has none) on an intraday equity or future, as its bars view it
/// ([`EquitySession::for_bars`]), `24h` kept and extended for any other
/// session past the regular one; every other chart reads regular.
#[must_use]
pub fn chart_session(
    symbol: &Subject,
    tf: Timeframe,
    pick: Option<EquitySession>,
    settings: Option<&crate::wire::settings::Settings>,
) -> BarSession {
    let Some(class) = symbol
        .class()
        .filter(|_| crate::data::chart_named(symbol, tf))
    else {
        return BarSession::Regular;
    };
    let pick = pick.map(|pick| pick.for_bars(class, tf));
    match pick.unwrap_or_else(|| crate::data::chart_default_session(symbol, tf, settings)) {
        EquitySession::Regular => BarSession::Regular,
        EquitySession::H24 => BarSession::H24,
        EquitySession::Extended | EquitySession::Pre | EquitySession::Post => BarSession::Extended,
    }
}

/// The annotation `id` on `symbol` (on any symbol when it is empty) and the
/// symbol it is on.
fn find<'a>(
    annotations: &'a std::collections::HashMap<Subject, AnnotationSet>,
    item: &Subject,
    id: uuid::Uuid,
) -> Option<&'a Annotation> {
    let set = annotations.get(item)?;
    set.state
        .objects
        .get(&taji_chart_objects::ObjectId(id))?
        .as_any()
        .downcast_ref::<Annotation>()
}

/// The shape an alert reads `annotation` as, `None` for one it takes no alert on.
#[must_use]
pub fn shape_of(annotation: &Annotation) -> Option<Shape> {
    Some(match &annotation.primitive {
        AnnotationPrimitive::Horizontal(_) => Shape::HorizontalLine,
        AnnotationPrimitive::Vertical(_) => Shape::VerticalLine,
        AnnotationPrimitive::Rectangle(_) => Shape::Rectangle,
        AnnotationPrimitive::Trendline(line) => match (line.extend_left, line.extend_right) {
            (false, false) => Shape::TrendLine,
            (true, true) => Shape::ExtendedLine,
            _ => Shape::Ray,
        },
        AnnotationPrimitive::Drawing(one) if one.tool == DrawingTool::HorizontalRay => {
            Shape::HorizontalRay
        }
        AnnotationPrimitive::Drawing(one) if one.tool == DrawingTool::ParallelChannel => {
            Shape::ParallelChannel
        }
        _ => return None,
    })
}

/// The annotations of a Desk, by symbol.
pub type Sets = std::collections::HashMap<Subject, AnnotationSet>;

/// `spec` with a drawing's `symbol` named where it names none: the item whose
/// annotations hold the drawing.
#[must_use]
pub fn holder(mut spec: AlertSpec, annotations: &Sets) -> AlertSpec {
    if spec.symbol.value().is_none()
        && let Some(&id) = spec.drawing.value()
        && let Some(set) = annotations.values().find(|set| {
            set.state
                .objects
                .contains_key(&taji_chart_objects::ObjectId(id))
        })
    {
        spec.symbol = Said::Is(set.symbol.to_string());
    }
    spec
}

/// A level's session: `chart`'s, the chart's of its interval, unless the
/// body `named` one; a drawing's named session is its chart's or refused. A
/// drawing condition bound to its
/// annotation in `annotations`: the watch's symbol and the condition's shape
/// are the annotation's, its `when` one the shape takes, its session its
/// chart's; a vertical line fires once, on a bar that has not opened yet.
/// `time_based` is whether the Desk's chart is drawn over time (not bricks,
/// whose indices are no bars). An indicator condition's plots resolve
/// against `host`'s catalog, then `desk`'s customs ([`pin`]).
///
/// # Errors
/// What is wrong with it, in the wire's words.
#[allow(clippy::too_many_arguments)]
pub fn bind(
    trigger: &mut Trigger,
    alert: &Alert,
    annotations: &Sets,
    time_based: bool,
    now: i64,
    host: &IndicatorHost,
    desk: DeskId,
    chart: BarSession,
    named: bool,
) -> Result<(), String> {
    let Trigger::Level {
        symbol,
        condition,
        interval,
        session,
        ..
    } = trigger
    else {
        return Ok(());
    };
    let tf = interval.as_deref().and_then(Timeframe::from_word);
    if !named {
        *session = chart;
    } else if matches!(condition, Condition::Drawing { .. }) && *session != chart {
        return Err("an alert on a drawing reads its chart's session".into());
    }
    let Condition::Drawing {
        when,
        drawing,
        shape,
    } = condition
    else {
        return bind_plots(condition, host, desk);
    };
    if !time_based {
        return Err("an alert on a drawing needs a time-based chart".into());
    }
    let annotation = find(annotations, symbol, *drawing)
        .ok_or_else(|| format!("no drawing {drawing} on {symbol}"))?;
    *shape = shape_of(annotation).ok_or_else(|| {
        format!(
            "drawing {drawing}, {}, takes no alert: an alert takes a trend line, ray, extended line, horizontal line or ray, parallel channel, rectangle or vertical line",
            match &annotation.primitive {
                AnnotationPrimitive::Drawing(one) => one.tool.name(),
                _ => annotation.kind(),
            }
        )
    })?;
    if !shape.whens().contains(when) {
        return Err(format!(
            "a {} takes {}",
            shape.name().to_lowercase(),
            shape
                .whens()
                .iter()
                .map(|one| one.word())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if *shape == Shape::VerticalLine {
        if alert.repeat == Repeat::Every {
            return Err("a vertical line fires once".into());
        }
        let (Some(time), Some(tf)) = (point(&annotation.primitive, 0).map(|(time, _)| time), tf)
        else {
            return Err(format!("drawing {drawing} has no time"));
        };
        if crate::data::chart_bar_start(symbol, hours(*session), now, tf) as f64 >= time {
            return Err("the vertical line's bar has opened".into());
        }
    }
    Ok(())
}

/// What a watch is checked against on its Desk: the add and edit paths
/// fill it off a seated Desk, a recipe off itself.
pub struct Ground<'a> {
    pub host: &'a IndicatorHost,
    pub desk: DeskId,
    /// The Desk's chart's interval, a move's or a drawing's when it names none.
    pub chart: Timeframe,
    /// The session a trigger's chart reads ([`chart_session`]).
    pub session: &'a dyn Fn(&Trigger) -> BarSession,
    /// Whether the Desk's chart is drawn over time.
    pub time_based: bool,
    pub annotations: &'a Sets,
    /// The table a `{tool}` operand names, by its `table`.
    pub table: &'a dyn Fn(&str) -> Option<std::sync::Arc<Table>>,
    pub now: i64,
}

/// `watch` as `watches/add` and `watches/edit` hold it: its interval the
/// chart's where it names none ([`chart_interval`]), bound ([`bind`]) on its
/// chart's session unless the body `named` one, and its table value labelled
/// and seeded ([`tooled`]).
///
/// # Errors
/// What is wrong with it, in the wire's words.
pub fn checked(watch: &mut Watch, named: bool, ground: &Ground) -> Result<(), String> {
    chart_interval(&mut watch.trigger, ground.chart);
    let chart = (ground.session)(&watch.trigger);
    bind(
        &mut watch.trigger,
        &watch.alert,
        ground.annotations,
        ground.time_based,
        ground.now,
        ground.host,
        ground.desk,
        chart,
        named,
    )?;
    let table = tool_of(&watch.trigger).and_then(|tool| (ground.table)(&tool.table));
    tooled(watch, table.as_deref())
}

/// An indicator condition's plots pinned ([`pin`]) and its product columns
/// checked ([`crate::indicators::checked_column`]); any other condition's
/// none.
///
/// # Errors
/// What is wrong with a plot or a product column, in the wire's words.
fn bind_plots(condition: &mut Condition, host: &IndicatorHost, desk: DeskId) -> Result<(), String> {
    for one in condition.operands_mut().into_iter().flatten() {
        match one {
            Operand::Indicator { indicator } => pin(indicator, host, desk)?,
            Operand::Product { product } => {
                crate::indicators::checked_column(product, false)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// `plot` pinned to what its name resolves to now: `desk`'s custom
/// (`name@<its seated version>`), else a registered native (`rsi` → `rsi@1`)
/// or a plugin's script (`name@<its plugin's version>`), its parameters
/// valid; and a plot it draws, which a layer never does.
///
/// # Errors
/// No such indicator, its plugin disabled, its parameters refused, or no
/// such plot.
pub(crate) fn pin(plot: &mut Plot, host: &IndicatorHost, desk: DeskId) -> Result<(), String> {
    let (pinned, plots) = plotted(&plot.name, &plot.params, host, desk)?;
    if !plots.contains(&plot.plot) {
        return Err(format!("plot is one of {}", plots.join(", ")));
    }
    plot.name = pinned;
    Ok(())
}

/// What `name` resolves to on `desk` now, its parameters `params` valid
/// ([`pin`]'s), and the plots it draws, one or more.
///
/// # Errors
/// No such indicator, its plugin disabled, its parameters refused, or a
/// definition that draws no plot.
pub(crate) fn plotted(
    name: &str,
    params: &Value,
    host: &IndicatorHost,
    desk: DeskId,
) -> Result<(String, Vec<String>), String> {
    let refused = |e: String| format!("{name} params: {e}");
    let (pinned, plots): (String, Vec<String>) = match host.resolve(Some(desk), name) {
        Ok(Found::Def(def)) => {
            taji_indicators_host::validate(def, params).map_err(refused)?;
            let plots = def.plots.iter().map(|p| p.name.to_string()).collect();
            (def.id(), plots)
        }
        Ok(Found::Script(desk, version)) => {
            let Some(manifest) = &version.manifest else {
                let fault = crate::indicators::uncompiled(&version);
                return Err(format!("{name}: {fault}"));
            };
            let (inputs, _) =
                taji_indicators_host::settings::split(None, params).map_err(refused)?;
            manifest.bindable(&inputs).map_err(refused)?;
            let plots = manifest.outputs().map(|(name, _)| name.to_string());
            let pinned = (host.pinned(desk, &version))
                .ok_or_else(|| format!("no indicator {name} on this desk"))?;
            (pinned, plots.collect())
        }
        Ok(Found::Layer(_)) => (name.to_owned(), Vec::new()),
        Err(taji_indicators_host::Missing::Unknown) => {
            return Err(format!("no indicator {name} on this desk"));
        }
        Err(missing) => return Err(missing.why(name)),
    };
    if plots.is_empty() {
        return Err(format!("{name} draws no plot"));
    }
    Ok((pinned, plots))
}

/// Whether `watch` is an indicator condition's.
#[must_use]
pub fn plots(watch: &Watch) -> bool {
    matches!(
        watch.trigger,
        Trigger::Level {
            condition: Condition::Indicator { .. },
            ..
        }
    )
}

/// An indicator condition's plots by slot, its source then its bounds; `None`
/// for a slot that is no plot, every slot on any other watch.
#[must_use]
pub fn operands(watch: &Watch) -> [Option<&Plot>; 3] {
    let Trigger::Level { condition, .. } = &watch.trigger else {
        return [None; 3];
    };
    condition.operands().map(|one| match one {
        Some(Operand::Indicator { indicator }) => Some(indicator),
        _ => None,
    })
}

/// The store's alert operands ([`crate::indicators::Watched`]) of `desk`'s
/// active indicator watches: one a plot, on the series its interval and
/// session name.
#[must_use]
pub fn watched(desk: DeskId, watches: &[Watch]) -> Vec<crate::indicators::Watched> {
    let mut out = Vec::new();
    for watch in watches.iter().filter(|watch| watch.state == State::Active) {
        let Trigger::Level {
            symbol,
            interval: Some(interval),
            condition: condition @ Condition::Indicator { .. },
            session,
            ..
        } = &watch.trigger
        else {
            continue;
        };
        let Some(tf) = Timeframe::from_word(interval) else {
            continue;
        };
        let series = crate::data::SubscriptionKey::new(symbol.clone(), tf).session(hours(*session));
        for (one, slot) in condition.operands().into_iter().zip(0u8..) {
            let reads = match one {
                Some(Operand::Indicator { indicator }) => crate::indicators::Reads::Plot {
                    definition: indicator.name.clone(),
                    params: indicator.params.clone(),
                },
                Some(Operand::Product { product }) => {
                    crate::indicators::Reads::Product(product.clone())
                }
                _ => continue,
            };
            out.push(crate::indicators::Watched {
                watch: watch.id,
                slot,
                desk,
                series: series.clone(),
                reads,
            });
        }
    }
    out
}

/// One plot's last value and whether it is closed, or why it is none.
type Slot<'a> = Option<Result<(&'a [f64], bool), String>>;

/// Each of `watch`'s slots off `store`, [`replot`]'s `plots`. A series that
/// reloaded since the last poll (a mended hole, a reach, a load) and rewrote
/// an operand's rows re-seeds the side and [`trip`] fires nothing that poll:
/// a cross or a move only re-read history made never fires.
#[must_use]
pub fn slots<'a>(store: &'a crate::indicators::Store, watch: &mut Watch) -> [Slot<'a>; 3] {
    let reloads = store.reloads(watch.id);
    if watch
        .reloads
        .replace(reloads)
        .is_some_and(|was| was != reloads)
    {
        watch.last_side = [None; 2];
        watch.rebased = true;
    }
    let Trigger::Level { condition, .. } = &watch.trigger else {
        return [None, None, None];
    };
    let columns = condition.operands().map(|one| match one {
        Some(Operand::Indicator { indicator }) => Some(indicator.plot.as_str()),
        Some(Operand::Product { product }) => Some(product.column.as_str()),
        _ => None,
    });
    std::array::from_fn(|slot| {
        columns[slot].and_then(|column| store.watched(watch.id, slot as u8, column))
    })
}

/// The bars an operand's rows draw after the bar each was computed on
/// (before, negative), live and in a replay: a plot's as its chart draws it,
/// a native's own offset plus the binding's `offset` setting; a product's
/// none, its row cut at the bar's close. `None` for an operand with no rows.
fn offset(one: &Operand, host: &IndicatorHost, desk: DeskId) -> Option<i32> {
    let plot = match one {
        Operand::Indicator { indicator } => indicator,
        Operand::Product { .. } => return Some(0),
        _ => return None,
    };
    let def = match host.resolve(Some(desk), &plot.name) {
        Ok(Found::Def(def)) => Some(def),
        _ => None,
    };
    let Ok((params, chosen)) = taji_indicators_host::settings::split(def, &plot.params) else {
        return Some(0);
    };
    let own = def.and_then(|def| {
        let at = def.plots.iter().position(|p| p.name == plot.plot)?;
        (def.offsets)(&params).ok()?.get(at).copied()
    });
    Some(own.unwrap_or(0) + chosen.offset.unwrap_or(0))
}

/// An indicator watch's operands at this poll: `plots` each slot's rows off
/// the store ([`crate::indicators::Store::watched`]: the plot's column,
/// oldest first, and whether its last row forms; `None` before it has rows,
/// `Err` why it computes nothing), drawn at the plot's offset, and the
/// `spot`. Sets the source's value (`of_value`) and its bounds' (`level`),
/// each its last row's. Answers why it cannot be judged, the row's words, and
/// the source's closed values a move reads back. A plot with no value at the
/// bar now, or none a move's `bars` back, waits.
pub fn replot(
    watch: &mut Watch,
    plots: [Slot<'_>; 3],
    spot: Option<f64>,
    host: &IndicatorHost,
    desk: DeskId,
) -> (Option<Unready>, Vec<f64>) {
    let Trigger::Level { condition, .. } = &watch.trigger else {
        return (None, Vec::new());
    };
    if !matches!(condition, Condition::Indicator { .. }) {
        return (None, Vec::new());
    }
    watch.of_value = None;
    let mut series: [Vec<f64>; 3] = Default::default();
    let mut forming = false;
    for (slot, (one, rows)) in condition.operands().into_iter().zip(plots).enumerate() {
        let Some(offset) = one.and_then(|one| offset(one, host, desk)) else {
            continue;
        };
        match rows {
            Some(Ok((rows, last_forming))) => {
                series[slot] = defs::drawn(rows, offset);
                forming |= slot == 0 && last_forming;
            }
            Some(Err(why)) if crate::indicators::waiting(&why) => {
                return (Some(Unready::Waiting(why)), Vec::new());
            }
            Some(Err(why)) => return (Some(Unready::Refused(why)), Vec::new()),
            None => return (Some(Unready::Waiting("reading bars".into())), Vec::new()),
        }
    }
    let [of, price, upper] = &series;
    let Some((at, level, closes)) = judged(condition, [of, price, upper], forming, spot) else {
        return (None, Vec::new());
    };
    watch.of_value = at.as_ref().ok().copied();
    watch.level = level.as_ref().ok().copied().flatten();
    match (at, level) {
        (Ok(_), Ok(_)) => (None, closes.to_vec()),
        (Err(why), _) | (_, Err(why)) => (Some(why), Vec::new()),
    }
}

/// An indicator condition's source value and bounds at the last row of
/// `series` (each slot's rows, drawn at its plot's offset), whose source row
/// forms when `forming`, at `spot`; each why it cannot be judged, and the
/// source's closed rows a move reads back. `None` for another condition.
#[allow(clippy::type_complexity)]
fn judged<'s>(
    condition: &Condition,
    series: [&'s [f64]; 3],
    forming: bool,
    spot: Option<f64>,
) -> Option<(
    Result<f64, Unready>,
    Result<Option<Level>, Unready>,
    &'s [f64],
)> {
    let Condition::Indicator {
        when,
        of,
        price,
        upper,
        bars: back,
        ..
    } = condition
    else {
        return None;
    };
    let [of_series, price_series, upper_series] = series;
    let now = |one: &Operand, series: &[f64]| -> Result<f64, Unready> {
        let value = match one {
            Operand::Value(value) => Some(*value),
            Operand::Price(_) => spot,
            Operand::Indicator { .. } | Operand::Product { .. } => series.last().copied(),
            Operand::Tool { .. } => None,
        };
        value.filter(|value| value.is_finite()).ok_or_else(|| {
            Unready::Waiting(match one {
                Operand::Indicator { .. } | Operand::Product { .. } => {
                    format!("{} has no value at the bar now", one.words())
                }
                _ => "no price yet".into(),
            })
        })
    };
    let closes = match (of, forming) {
        (Operand::Indicator { .. } | Operand::Product { .. }, true) => {
            &of_series[..of_series.len().saturating_sub(1)]
        }
        (Operand::Indicator { .. } | Operand::Product { .. }, false) => of_series,
        _ => &[],
    };
    // Each side is set when it can be had, so a row shows a plot's level while the spot is awaited.
    let at = now(of, of_series);
    let level = (|| {
        Ok(match (price, upper) {
            _ if when.moving() => {
                let bars = back.unwrap_or(1) as usize;
                let base = closes.len().checked_sub(bars).map(|at| closes[at]);
                if !base.is_some_and(f64::is_finite) {
                    return Err(Unready::Waiting(format!(
                        "{} has no value {bars} bars back",
                        of.words()
                    )));
                }
                None
            }
            (Some(price), Some(upper)) => {
                let (a, b) = (now(price, price_series)?, now(upper, upper_series)?);
                Some(Level::Band {
                    upper: a.max(b),
                    lower: a.min(b),
                })
            }
            (Some(price), None) => Some(Level::Price(now(price, price_series)?)),
            _ => None,
        })
    })();
    Some((at, level, closes))
}

/// The bars of `bars` at whose close `trigger` holds, each judged as the
/// watch pass judges it on that bar's last poll: the spot its close, a move
/// against the closes before it, an indicator's operands each its rows in
/// `operands` (a row per bar: a plot's, [`crate::indicators::series`]'s,
/// drawn at its offset; a product column's, its row knowable by the bar's
/// close), cut at the bar. A cross needs a bar before it to seed its side.
/// A plot drawn onto earlier bars would judge a bar on later ones (C4) and
/// is refused, as is a table's value, one instant with no rows to replay; a
/// drawing's condition and an instant are not yet replayed. That
/// negative-offset check is what refuses repainting: a built-in repaints by
/// drawing back (ichimoku's lagging span, a centred DPO). A written script is held not to look ahead when it is written:
/// `indicators/write` refuses one failing the `prefix` invariant of
/// `Lane::check` (`taji-script/src/check.rs`), its first half's rows,
/// computed alone, equal to the whole run's.
pub fn replay(
    trigger: &Trigger,
    operands: &[(&Operand, &[f64])],
    bars: &[taji_indicators::stream::Bar],
    host: &IndicatorHost,
    desk: DeskId,
) -> Result<Vec<usize>, String> {
    let Trigger::Level { condition, and, .. } = trigger else {
        return Err("an instant in a study: not yet".into());
    };
    beside(and)?;
    let conditions = || std::iter::once(condition).chain(and);
    if conditions().any(|one| matches!(one, Condition::Drawing { .. })) {
        return Err("a drawing's condition in a study: not yet".into());
    }
    if (condition.operands().into_iter().flatten()).any(|one| matches!(one, Operand::Tool { .. })) {
        return Err(
            "a table's value is one instant: a study, a split or a table's where cannot replay it"
                .into(),
        );
    }
    let mut drawn: [Vec<f64>; 3] = Default::default();
    for (slot, one) in condition.operands().into_iter().enumerate() {
        let Some(one) = one else { continue };
        let Some(offset) = offset(one, host, desk) else {
            continue;
        };
        if offset < 0 {
            return Err(format!(
                "C4: {} draws {} bars back, onto bars that had not seen it",
                one.words(),
                -offset
            ));
        }
        let (_, rows) = (operands.iter().find(|(of, _)| *of == one))
            .ok_or_else(|| format!("no rows for {}", one.words()))?;
        drawn[slot] = defs::drawn(rows, offset);
    }
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let mut sides = [None; 2];
    let mut fired = Vec::new();
    for (i, &spot) in closes.iter().enumerate() {
        let slots = drawn.each_ref().map(|rows| &rows[..rows.len().min(i + 1)]);
        let (of, level, back) = match judged(condition, slots, true, Some(spot)) {
            Some((of, level, back)) => (of.ok(), level.ok().flatten(), back),
            None => (None, None, &closes[..i]),
        };
        let mut all = true;
        for (one, side) in conditions().zip(&mut sides) {
            all &= holds(one, spot, back, level, of, side);
        }
        if all {
            fired.push(i);
        }
    }
    Ok(fired)
}

/// The drawing a watch's condition is on.
#[must_use]
pub fn drawing_of(watch: &Watch) -> Option<(uuid::Uuid, Shape)> {
    match watch.trigger {
        Trigger::Level {
            condition: Condition::Drawing { drawing, shape, .. },
            ..
        } => Some((drawing, shape)),
        _ => None,
    }
}

/// How long a watch outlives its drawing once no request can bring that back
/// ([`crate::requests::Requests::restorable`]): an undo brings a deleted
/// drawing back under its own id, and its watch with it.
pub const ORPHAN_SECS: i64 = 300;

/// Every watch whose drawing neither `annotations` nor `restorable` has held
/// for [`ORPHAN_SECS`] dropped (the clock starts at the first poll that
/// misses it, a relaunch's included); a drawing back in time clears it.
/// Whether any was dropped.
pub fn drop_orphans(
    watches: &mut Vec<Watch>,
    annotations: &Sets,
    restorable: &std::collections::BTreeSet<uuid::Uuid>,
    now: i64,
) -> bool {
    let before = watches.len();
    watches.retain_mut(|watch| {
        let (Trigger::Level { symbol, .. }, Some((id, _))) = (&watch.trigger, drawing_of(watch))
        else {
            return true;
        };
        if find(annotations, symbol, id).is_some() || restorable.contains(&id) {
            watch.missing_since = None;
            return true;
        }
        now - *watch.missing_since.get_or_insert(now) < ORPHAN_SECS
    });
    watches.len() != before
}

/// The equity session an alert reads.
pub(crate) fn hours(session: BarSession) -> EquitySession {
    match session {
        BarSession::Regular => EquitySession::Regular,
        BarSession::Extended => EquitySession::Extended,
        BarSession::H24 => EquitySession::H24,
    }
}

/// A primitive's earliest anchor time.
fn earliest(primitive: &AnnotationPrimitive) -> Option<f64> {
    (0..3)
        .filter_map(|n| point(primitive, n).map(|(time, _)| time))
        .filter(|time| time.is_finite())
        .reduce(f64::min)
}

/// Whether a shape's level is read in its interval's bar-index space.
fn indexed(shape: Shape) -> bool {
    matches!(
        shape,
        Shape::TrendLine | Shape::Ray | Shape::ExtendedLine | Shape::ParallelChannel
    )
}

/// The `n`th anchor of a primitive as (time, price); a price-only anchor at no time.
fn point(primitive: &AnnotationPrimitive, n: usize) -> Option<(f64, f64)> {
    let anchor = match primitive {
        AnnotationPrimitive::Horizontal(one) => (n == 0).then_some(&one.anchor)?,
        AnnotationPrimitive::Vertical(one) => (n == 0).then_some(&one.anchor)?,
        AnnotationPrimitive::Trendline(one) => [&one.a, &one.b].get(n).copied()?,
        AnnotationPrimitive::Rectangle(one) => [&one.a, &one.b].get(n).copied()?,
        AnnotationPrimitive::Drawing(one) => one.points.get(n)?,
        _ => return None,
    };
    match *anchor {
        Anchor::TimePrice { time, price } => Some((time, price)),
        Anchor::PriceOnly { price } => Some((f64::NAN, price)),
        Anchor::TimeOnly { time } => Some((time, f64::NAN)),
        _ => None,
    }
}

/// Where a UTC second sits on the index axis of bars opening at `opens`:
/// between its neighbours by linear interpolation, off either end on the
/// spacing of the two bars there. The window's own rule, the one the chart
/// draws by.
fn index_at(opens: &[i64], time: f64) -> f64 {
    let at = |i: usize| opens[i] as f64;
    let n = opens.len();
    if n < 2 {
        return 0.0;
    }
    if time <= at(0) {
        return (time - at(0)) / (at(1) - at(0)).max(1.0);
    }
    if time >= at(n - 1) {
        return (n - 1) as f64 + (time - at(n - 1)) / (at(n - 1) - at(n - 2)).max(1.0);
    }
    let hi = opens.partition_point(|open| (*open as f64) <= time);
    let lo = hi - 1;
    lo as f64 + (time - at(lo)) / (at(hi) - at(lo)).max(1.0)
}

/// `annotation`'s level as `shape` at the bar now, at its open: index `at`
/// over `opens` (oldest first) for an indexed shape, else the bar opening at
/// `forming`.
///
/// # Errors
/// Why there is none at this bar: off a line's or a channel's span (an
/// unextended end), before a ray's start, outside a rectangle's span.
fn level_at(
    annotation: &Annotation,
    shape: Shape,
    opens: &[i64],
    at: f64,
    forming: i64,
) -> Result<Level, String> {
    let name = shape.name().to_lowercase();
    let p =
        |n: usize| point(&annotation.primitive, n).ok_or(format!("the {name} has no point {n}"));
    let forming_f = forming as f64;
    match shape {
        Shape::HorizontalLine => Ok(Level::Price(p(0)?.1)),
        Shape::HorizontalRay => {
            let (time, price) = p(0)?;
            if forming_f < time {
                return Err(format!("the forming bar is before the {name}'s start"));
            }
            Ok(Level::Price(price))
        }
        Shape::VerticalLine => Ok(Level::Time {
            time: p(0)?.0 as i64,
            opened: forming,
        }),
        Shape::Rectangle => {
            let ((t0, p0), (t1, p1)) = (p(0)?, p(1)?);
            if forming_f < t0.min(t1) || forming_f > t0.max(t1) {
                return Err(format!("the forming bar is outside the {name}'s span"));
            }
            Ok(Level::Band {
                upper: p0.max(p1),
                lower: p0.min(p1),
            })
        }
        Shape::TrendLine | Shape::Ray | Shape::ExtendedLine | Shape::ParallelChannel => {
            let ((t0, p0), (t1, p1)) = (p(0)?, p(1)?);
            let (i0, i1) = (index_at(opens, t0), index_at(opens, t1));
            if (i1 - i0).abs() < 1e-9 {
                return Err(format!("the {name} has no slope in bars"));
            }
            let along = |i: f64| p0 + (p1 - p0) * (i - i0) / (i1 - i0);
            let i = at;
            let (left, right) = match &annotation.primitive {
                AnnotationPrimitive::Trendline(line) => (line.extend_left, line.extend_right),
                _ => (false, false),
            };
            if i > i0.max(i1) && !right {
                return Err(format!("the forming bar is past the {name}'s end"));
            }
            if i < i0.min(i1) && !left {
                return Err(format!("the forming bar is before the {name}'s start"));
            }
            if shape != Shape::ParallelChannel {
                return Ok(Level::Price(along(i)));
            }
            let (t2, p2) = p(2)?;
            let offset = p2 - along(index_at(opens, t2));
            let (a, b) = (along(i), along(i) + offset);
            Ok(Level::Band {
                upper: a.max(b),
                lower: a.min(b),
            })
        }
    }
}

/// A drawing's anchors and kind, hashed: what a drag changes.
fn fingerprint(annotation: &Annotation) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&annotation.primitive)
        .unwrap_or_default()
        .hash(&mut hasher);
    hasher.finish()
}

/// When this process first judged a drawing, its start near enough: a
/// vertical line whose time came before it passed while Taji was closed.
static STARTED: std::sync::OnceLock<i64> = std::sync::OnceLock::new();

/// A drawing watch's level at this poll, off its annotation in `annotations`
/// and, for a line or a channel, `space` (its window's bar opens and the
/// index of the bar now, [`Window::space`], or why there are none): set on
/// the watch, `None` with the reason the row shows when it cannot be had.
/// The shape follows the drawing's extend flags; a drawing whose anchors
/// changed since the last poll (a drag) re-seeds the side, so a drag never
/// fires, and so does a refusal; a wait keeps it. A vertical line past its
/// time with no side to cross from stops the watch, `Expired`. While the
/// Desk's chart is a brick style (not `time_based`) it is refused. `None`
/// for a watch on no drawing.
pub fn relevel(
    watch: &mut Watch,
    annotations: &Sets,
    space: Option<Result<(&[i64], f64), &Unready>>,
    time_based: bool,
    now: i64,
) -> Option<Unready> {
    let started = *STARTED.get_or_init(|| {
        chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp()
    });
    watch.level = None;
    let why = if time_based || drawing_of(watch).is_none() {
        level_of(watch, annotations, space, now, started)
    } else {
        Some(Unready::Refused(
            "an alert on a drawing needs a time-based chart".into(),
        ))
    };
    if matches!(why, Some(Unready::Refused(_))) {
        watch.last_side[0] = None;
    }
    why
}

/// [`relevel`] but the side a refusal clears.
fn level_of(
    watch: &mut Watch,
    annotations: &Sets,
    space: Option<Result<(&[i64], f64), &Unready>>,
    now: i64,
    started: i64,
) -> Option<Unready> {
    let Trigger::Level {
        symbol,
        interval,
        condition:
            Condition::Drawing {
                when,
                drawing: id,
                shape,
            },
        session,
        ..
    } = &mut watch.trigger
    else {
        return None;
    };
    let Some(annotation) = find(annotations, symbol, *id) else {
        return Some(Unready::Refused("drawing removed".into()));
    };
    if let Some(now_shape) = shape_of(annotation).filter(|one| one.whens().contains(when)) {
        *shape = now_shape;
    }
    let (shape, session) = (*shape, hours(*session));
    let drawn = fingerprint(annotation);
    if watch.drawn.replace(drawn).is_some_and(|was| was != drawn) {
        watch.last_side[0] = None;
    }
    let tf = interval.as_deref().and_then(Timeframe::from_word)?;
    let (opens, at, forming) = if indexed(shape) {
        let (opens, at) = match space {
            Some(Ok(space)) => space,
            Some(Err(why)) => return Some(why.clone()),
            None => return Some(Unready::Waiting("reading bars".into())),
        };
        let first = earliest(&annotation.primitive).unwrap_or(f64::NAN);
        if opens.first().is_none_or(|open| *open as f64 > first) {
            return Some(Unready::Refused(format!(
                "the drawing's first anchor is older than a drawn alert reads ({})",
                drawn_words(symbol, tf)
            )));
        }
        (opens, at, 0)
    } else {
        (
            &[][..],
            0.0,
            crate::data::chart_bar_start(symbol, session, now, tf),
        )
    };
    match level_at(annotation, shape, opens, at, forming) {
        // Past its time with no side below it to cross from: closed through
        // it, or dragged or undone into the past. It stops.
        Ok(Level::Time { time, opened }) if opened >= time && watch.last_side[0] != Some(false) => {
            watch.state = State::Expired;
            Some(Unready::Waiting(if time < started {
                "its time passed while Taji was closed".into()
            } else {
                "its time is past".into()
            }))
        }
        Ok(level) => {
            watch.level = Some(level);
            None
        }
        Err(why) => Some(Unready::Waiting(why)),
    }
}

/// The closed bars a move reads back, at most: [`BARS_MAX`] and the one the
/// first bar moves from.
const WINDOW: usize = BARS_MAX as usize + 1;

/// A window that cannot be judged is read again after this, doubling with each
/// read that still cannot (a weekend's daily window) up to [`RETRY_MAX`]; one
/// whose forming bar has just closed, after [`ROLL_RETRY`].
const RETRY: i64 = 60;
const RETRY_MAX: i64 = 900;
const ROLL_RETRY: i64 = 5;
/// A drawing window's closed bar this long past its close is late: the row
/// says so and nothing is judged until it lands.
const LATE: i64 = 120;

/// Bars, oldest first.
pub type Bars = Vec<Bar>;

/// Why a window's closes cannot be judged: `Waiting` until a read catches up,
/// `Refused` while no read answers bars at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unready {
    Waiting(String),
    Refused(String),
}

/// A drawn alert's window reaches back this many bars of its interval's tier:
/// at 1m the 33 extended-hours equity sessions 45 calendar days hold at most.
const DRAWN_BARS: usize = 32_000;
/// A drawn alert's window reaches back this many days at most.
const DRAWN_DAYS: i64 = 365;

/// A drawn alert's reach on `tf`, in words: what a drawing older than it is
/// refused with.
fn drawn_words(item: &Subject, tf: Timeframe) -> String {
    let tier = Interval::of_item(tf, item).timeframe();
    format!("{DRAWN_BARS} bars of {tier}, {DRAWN_DAYS} days at most")
}

/// Where a drawn alert's window on `item`, `tf` and `session` begins at `now`.
fn drawn_from(item: &Subject, tf: Timeframe, session: EquitySession, now: i64) -> i64 {
    if !tf.is_intraday() {
        return now - DRAWN_DAYS * 86_400;
    }
    let tier = Interval::of_item(tf, item).timeframe();
    let from = item.class().map_or_else(
        || now - DRAWN_BARS as i64 * tier.seconds(),
        |class| taji_trading::hub::tail_start(&item.key(), class, tier, session, DRAWN_BARS, now),
    );
    crate::data::chart_bar_start(item, session, from.max(now - DRAWN_DAYS * 86_400), tf)
}

/// What a [`Window`] reads: `interval`'s bars, a move's newest [`WINDOW`]
/// (in the alert's session), or, `drawn`, the span [`drawn_from`] names in its
/// `session`; one window a symbol, interval and session, shared by its
/// drawings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub interval: String,
    pub drawn: bool,
    pub session: EquitySession,
}

/// What a window's read answers: its bars.
pub type Read = Result<Bars, String>;

/// A drawing window's whole span is read again at most this often; between,
/// only the bars after the last read.
const FULL_EVERY: i64 = 86_400;

/// One symbol's bars on one [`Span`], read off the app thread. A move's
/// closes are judged only while they reach the bar right before the forming
/// one ([`Window::state`]); a drawing's closed bars are appended to at each
/// roll and kept through a failed read ([`Window::space`]).
pub struct Window {
    /// A drawing's: the chart's span, appended to, trimmed to its horizon.
    whole: bool,
    session: EquitySession,
    /// When a drawing's whole span was last read.
    full_at: Option<i64>,
    /// Whether the read in flight is the whole span.
    asked_full: bool,
    /// Since when a drawing's reads have failed.
    failed_since: Option<i64>,
    /// The bars closed at the last read, oldest first.
    closed: Bars,
    /// The bar forming at the last read, when it answered one.
    forming: Option<Bar>,
    /// Why the last read answered no bars.
    failed: Option<String>,
    read_at: Option<i64>,
    /// Reads in a row that could not be judged when they landed.
    misses: u32,
    asked_utc: Option<i64>,
    read: Option<std::sync::mpsc::Receiver<Read>>,
}

impl Window {
    /// An unread window over `span`.
    #[must_use]
    pub fn of(span: &Span) -> Self {
        Self {
            whole: span.drawn,
            session: span.session,
            full_at: None,
            asked_full: false,
            failed_since: None,
            closed: Vec::new(),
            forming: None,
            failed: None,
            read_at: None,
            misses: 0,
            asked_utc: None,
            read: None,
        }
    }

    /// A drawing's index space at `now`: the closed bars' opens, oldest
    /// first, and the index of the bar now, one past the last closed, where
    /// the chart draws its forming bar.
    ///
    /// # Errors
    /// The words the row shows: no read yet, reads failing for a whole bar,
    /// or daily and coarser bars last read more than two bars ago (a long
    /// sleep), judged again once a read lands.
    pub fn space(
        &self,
        item: &Subject,
        interval: &str,
        now: i64,
    ) -> Result<(Vec<i64>, f64), Unready> {
        self.ready(item, interval, now)?;
        let opens: Vec<i64> = self.closed.iter().map(|bar| bar.time).collect();
        let at = opens.len() as f64;
        Ok((opens, at))
    }

    /// [`Window::space`]'s checks, the interval's timeframe when they pass.
    fn ready(&self, item: &Subject, interval: &str, now: i64) -> Result<Timeframe, Unready> {
        let refused = |why: &str| Unready::Refused(format!("no bars for {interval}: {why}"));
        let tf = Timeframe::from_word(interval).ok_or_else(|| refused("not an interval"))?;
        if self.closed.is_empty() {
            return Err(self.failed.as_deref().map_or_else(
                || Unready::Waiting(format!("reading {interval} bars")),
                refused,
            ));
        }
        if let (Some(why), Some(since)) = (&self.failed, self.failed_since)
            && now - since >= tf.seconds()
        {
            return Err(refused(why));
        }
        // A sleep: the bars read lag the clock, inside a session or on daily
        // and coarser bars, by more than two.
        let in_session = item.class().is_some_and(|class| {
            taji_trading::hub::chart_session(&item.key(), class, self.session, now).is_some()
        });
        if (in_session || !tf.is_intraday())
            && self.read_at.is_some_and(|at| now - at > 2 * tf.seconds())
        {
            let failed = self
                .failed
                .as_deref()
                .map(|why| format!("; the last read failed: {why}"))
                .unwrap_or_default();
            return Err(Unready::Waiting(format!(
                "the {interval} bars were read more than two bars ago{failed}"
            )));
        }
        if self
            .owed(item, tf, now)
            .is_some_and(|closed| now - closed > LATE)
        {
            return Err(Unready::Waiting(format!(
                "the {interval} bar before now's is late"
            )));
        }
        Ok(tf)
    }

    /// Inside an intraday session, when the oldest bar that has closed since
    /// the last one read closed: a roll the reads have not brought yet.
    fn owed(&self, item: &Subject, tf: Timeframe, now: i64) -> Option<i64> {
        let (open, _) =
            taji_trading::hub::chart_session(&item.key(), item.class()?, self.session, now)
                .filter(|_| tf.is_intraday())?;
        let last = self.closed.last()?.time;
        let before = crate::data::chart_bar_start(item, self.session, now, tf) - tf.seconds();
        (before >= open && before > last)
            .then(|| (last + 2 * tf.seconds()).max(open + tf.seconds()))
    }

    /// Whether a drawing window's next read is its whole span: the first,
    /// and once a [`FULL_EVERY`].
    fn full_due(&self, now: i64) -> bool {
        self.closed.is_empty() || self.full_at.is_none_or(|at| now - at >= FULL_EVERY)
    }

    /// Where a drawing window's next read starts: [`drawn_from`] for
    /// the whole span, else past the last bar read. `None` for a move's.
    #[must_use]
    pub fn next_from(&self, item: &Subject, interval: &str, now: i64) -> Option<i64> {
        let tf = Timeframe::from_word(interval).filter(|_| self.whole)?;
        match self.closed.last() {
            Some(last) if !self.full_due(now) => Some(last.time + 1),
            _ => Some(drawn_from(item, tf, self.session, now)),
        }
    }

    /// The closes at `now`, or why they cannot be judged: the forming bar the
    /// read answered must still be forming (the session calendar's, months
    /// and years by the calendar), or with none answered (an intraday read)
    /// the newest closed bar must be the one right before `now`'s.
    ///
    /// # Errors
    /// The words the row shows.
    pub fn state(&self, item: &Subject, interval: &str, now: i64) -> Result<Vec<f64>, Unready> {
        if let Some(why) = &self.failed {
            return Err(Unready::Refused(format!("no bars for {interval}: {why}")));
        }
        if self.read_at.is_none() {
            return Err(Unready::Waiting(format!("reading {interval} bars")));
        }
        if self.current(item, interval, now) {
            return Ok(self.closed.iter().map(|bar| bar.close).collect());
        }
        Err(Unready::Waiting(format!(
            "waiting on the {interval} bar before the forming one"
        )))
    }

    /// Whether the closes reach the bar right before the one forming at `now`.
    fn current(&self, item: &Subject, interval: &str, now: i64) -> bool {
        let Some(tf) = Timeframe::from_word(interval) else {
            return false;
        };
        if let Some(bar) = self.forming {
            return crate::data::forming(item, tf, self.session, bar.time, now);
        }
        let Some(newest) = self.closed.last().map(|bar| bar.time) else {
            return false;
        };
        let start = crate::data::chart_bar_start(item, self.session, now, tf);
        tf.is_intraday() && newest < start && newest + tf.seconds() >= start
    }

    /// Takes a finished read; whether a new one is due at `now`: never while
    /// the closes can be judged, else after [`RETRY`], or [`ROLL_RETRY`] once
    /// the forming bar the last read answered has closed.
    pub fn due(&mut self, item: &Subject, interval: &str, now: i64) -> bool {
        if let Some(read) = &self.read {
            match read.try_recv() {
                Ok(bars) => {
                    let at = self.asked_utc.unwrap_or(now);
                    self.take(bars, item, interval, at);
                    self.read = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.take(Err("the read stopped".into()), item, interval, now);
                    self.read = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            }
        }
        if self.whole {
            return self.drawn_due(item, interval, now);
        }
        let rolled = self.failed.is_none() && self.forming.is_some();
        if self.state(item, interval, now).is_ok() {
            return false;
        }
        let retry = if rolled {
            ROLL_RETRY
        } else {
            (RETRY << self.misses.saturating_sub(1).min(4)).min(RETRY_MAX)
        };
        self.asked_utc.is_none_or(|at| now - at >= retry)
    }

    /// A drawing window's: the whole span when it is due; a bar owed since a
    /// roll inside a session every [`ROLL_RETRY`] until [`LATE`]; else once a
    /// bar after the last read has closed, again after [`ROLL_RETRY`] while
    /// reads bring bars, else backing off as a failing read does: up to
    /// [`RETRY`] in an intraday session, [`RETRY_MAX`] outside one.
    fn drawn_due(&self, item: &Subject, interval: &str, now: i64) -> bool {
        let Some(tf) = Timeframe::from_word(interval) else {
            return false;
        };
        let since = self.asked_utc.map_or(i64::MAX, |at| now - at);
        let backoff = (RETRY << self.misses.saturating_sub(1).min(4)).min(RETRY_MAX);
        let Some(last) = self
            .closed
            .last()
            .filter(|_| self.failed.is_none())
            .map(|bar| bar.time)
        else {
            return since >= backoff;
        };
        if self.full_due(now) {
            return since >= ROLL_RETRY;
        }
        // A bar owed since a roll is asked for every few seconds, misses
        // uncounted, until it is late.
        if self
            .owed(item, tf, now)
            .is_some_and(|closed| now - closed <= LATE)
        {
            return since >= ROLL_RETRY;
        }
        // A forming bar held past its close is read again, closed.
        let rolled = crate::data::chart_bar_start(item, self.session, now, tf)
            > last + tf.seconds()
            || self
                .forming
                .is_some_and(|bar| !crate::data::forming(item, tf, self.session, bar.time, now));
        let in_session = tf.is_intraday()
            && item.class().is_some_and(|class| {
                taji_trading::hub::chart_session(&item.key(), class, self.session, now).is_some()
            });
        let wait = match self.misses {
            0 => ROLL_RETRY,
            _ if in_session => backoff.min(RETRY),
            _ => backoff,
        };
        rolled && since >= wait
    }

    /// A read in flight from `now`.
    pub fn reading(&mut self, read: std::sync::mpsc::Receiver<Read>, now: i64) {
        self.asked_full = self.whole && self.full_due(now);
        self.read = Some(read);
        self.asked_utc = Some(now);
    }

    /// A read asked at `at`: its newest bar, if forming then, set apart.
    fn take(&mut self, bars: Result<Bars, String>, item: &Subject, interval: &str, at: i64) {
        if self.whole {
            return self.take_drawn(bars, item, interval, at);
        }
        self.read_at = Some(at);
        let mut bars = match bars {
            Ok(bars) if bars.is_empty() => Err("none answered".to_string()),
            bars => bars,
        };
        if let Ok(bars) = &mut bars {
            let tf = Timeframe::from_word(interval);
            self.forming = bars
                .last()
                .filter(|bar| {
                    tf.is_some_and(|tf| crate::data::forming(item, tf, self.session, bar.time, at))
                })
                .copied();
            if self.forming.is_some() {
                bars.pop();
            }
            let from = bars.len().saturating_sub(WINDOW);
            self.closed = bars.split_off(from);
        }
        self.failed = bars.err();
        self.misses = if self.failed.is_none() && self.current(item, interval, at) {
            0
        } else {
            self.misses.saturating_add(1)
        };
    }

    /// A drawing window's read asked at `at`: its closed bars, the whole span
    /// or those after the last read appended, trimmed to [`drawn_from`];
    /// a failed one keeps the bars it had.
    fn take_drawn(&mut self, bars: Result<Bars, String>, item: &Subject, interval: &str, at: i64) {
        let Some(tf) = Timeframe::from_word(interval) else {
            return;
        };
        let bars = match bars {
            Ok(bars) if bars.is_empty() && self.asked_full => Err("none answered".to_string()),
            bars => bars,
        };
        let mut bars = match bars {
            Ok(bars) => bars,
            Err(why) => {
                self.failed = Some(why);
                self.failed_since.get_or_insert(at);
                self.misses = self.misses.saturating_add(1);
                return;
            }
        };
        let forming = bars
            .last()
            .filter(|bar| crate::data::forming(item, tf, self.session, bar.time, at))
            .copied();
        if forming.is_some() {
            bars.pop();
        }
        let fresh = bars.len();
        if self.asked_full {
            self.closed.clear();
            self.full_at = Some(at);
        } else if let Some(first) = bars.first().map(|bar| bar.time) {
            self.closed.retain(|bar| bar.time < first);
        }
        self.closed.extend(bars);
        let horizon = drawn_from(item, tf, self.session, at);
        self.closed.retain(|bar| bar.time >= horizon);
        // A read that answered no forming bar keeps the one held until it is read closed.
        let newest = self.closed.last().map_or(i64::MIN, |bar| bar.time);
        self.forming = forming.or(self.forming.filter(|bar| bar.time > newest));
        self.read_at = Some(at);
        (self.failed, self.failed_since) = (None, None);
        self.misses = if fresh > 0 {
            0
        } else {
            self.misses.saturating_add(1)
        };
    }
}

/// A page of a drawing's span read.
const PAGE: usize = 10_000;

/// `item`'s bars on `span`, oldest first, through `get/bars`
/// (never `fetch`, so nothing is bought): a move's newest, or with
/// `from` every one since, paged. Blocking: a vendor round trip a page.
///
/// # Errors
/// The wire's words for a refusal, or an answer with no rows.
pub fn read_bars(
    item: &Subject,
    span: &Span,
    from: Option<i64>,
    state: &std::path::Path,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Read {
    let interval = &span.interval;
    let tf = Timeframe::from_word(interval)
        .ok_or_else(|| format!("interval {interval}: {}", taji_types::INTERVAL_WORDS))?;
    let g = taji_brokerage::Get {
        timeframe: Some(tf),
        session: item.class().map(|class| span.session.for_bars(class, tf)),
        ..taji_brokerage::Get::new(
            DataProduct::Bars,
            vec![item.clone()],
            taji_brokerage::read::open_end(now),
        )
    };
    let held = match from {
        // One more than the window: the forming bar may answer too.
        None => {
            read_page(
                &taji_brokerage::Get {
                    limit: Some(WINDOW + 1),
                    ..g
                },
                (None, Lane::Interactive),
                hub,
                now,
            )?
            .0
        }
        Some(from) => {
            let mut tried = Err("no read".to_string());
            // As the chart's first load: pinned to the provider it names, then the hub's order.
            let named = crate::data::first_named(state, hub, item);
            for provider in named.map(Some).into_iter().chain([None]) {
                tried = read_span(&g, (provider, Lane::Interactive), from, hub, now)
                    .map(|(bars, basis, ..)| (bars, basis))
                    .map_err(String::from);
                if tried.as_ref().is_ok_and(|(bars, _)| !bars.is_empty()) {
                    break;
                }
            }
            tried?.0
        }
    };
    Ok(held.iter().map(analytic).collect())
}

/// A read refused: the wire's words, and each provider it tried.
#[derive(Debug, Clone)]
pub struct Unread {
    pub why: String,
    pub tried: Vec<taji_brokerage::read::Tried>,
    /// No source serves it: none was asked and failed.
    pub unserved: bool,
}

impl Unread {
    /// The `get/<read>` refusal `refused`, as an in-kernel reader words it,
    /// with the providers its body names as tried.
    #[must_use]
    pub fn refused(refused: &crate::wire::Reply, read: &str) -> Self {
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap_or_default();
        Self {
            why: crate::wire::data::refusal_words(refused, read),
            tried: serde_json::from_value(body["tried"].clone()).unwrap_or_default(),
            unserved: body["error"] == crate::wire::Code::NotServed.as_str(),
        }
    }
}

impl From<Unread> for String {
    fn from(unread: Unread) -> Self {
        unread.why
    }
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Self {
            why,
            tried: Vec::new(),
            unserved: false,
        }
    }
}

/// Bars read, the adjustment they state, the providers tried and the one
/// that served them.
type Paged = (
    Vec<taji_types::OHLCV>,
    Option<String>,
    Vec<taji_brokerage::read::Tried>,
    Option<taji_brokerage::ProviderId>,
);

/// Every bar of `g` from `from`, paged, pinned to `provider` where named, its
/// store queries on `lane`; with the adjustment its first page states, the
/// providers the last page tried and the provider of its first page.
pub(crate) fn read_span(
    g: &taji_brokerage::Get,
    (provider, lane): (Option<taji_brokerage::ProviderId>, Lane),
    mut from: i64,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<Paged, Unread> {
    let mut bars = Vec::new();
    let (mut basis, mut served) = (None, None);
    loop {
        let page = taji_brokerage::Get {
            from: Some(from),
            limit: Some(PAGE),
            ..g.clone()
        };
        let (page, stated, tried, by) = read_page(&page, (provider, lane), hub, now)?;
        basis = basis.or(stated);
        served = served.or(by);
        let full = page.len() >= PAGE;
        bars.extend(page);
        if !full {
            return Ok((bars, basis, tried, served));
        }
        from = bars.last().map_or(now, |bar| bar.time + 1);
    }
}

/// One `get/bars` page, as the hub answers it, the adjustment it states,
/// the providers it tried and the one that served it.
fn read_page(
    g: &taji_brokerage::Get,
    (provider, lane): (Option<taji_brokerage::ProviderId>, Lane),
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<Paged, Unread> {
    let g = taji_brokerage::Get {
        provider,
        ..g.clone()
    };
    let policy = taji_brokerage::Policy {
        provider,
        lane,
        ..taji_brokerage::Policy::default()
    };
    let answer = crate::wire::data::answer(&g, &policy, hub, now)
        .map_err(|refused| Unread::refused(&refused, "bars"))?;
    let part = answer
        .parts
        .first()
        .ok_or_else(|| "get/bars answered no part".to_string())?;
    let batch = part.rows.batch();
    let basis = batch.and_then(|b| {
        taji_brokerage::read::meta::of(b, taji_brokerage::read::meta::ADJUSTMENT)
            .map(str::to_string)
    });
    Ok((
        batch.map(taji_brokerage::read::ohlcv).unwrap_or_default(),
        basis,
        part.tried.clone(),
        part.provider,
    ))
}

/// `bar` as the f64 a watch's arithmetic runs on.
fn analytic(bar: &taji_types::OHLCV) -> Bar {
    Bar {
        time: bar.time,
        open: px::to_f64(bar.open),
        high: px::to_f64(bar.high),
        low: px::to_f64(bar.low),
        close: px::to_f64(bar.close),
        volume: px::to_f64(bar.volume),
    }
}

/// Why `watch`'s moves cannot be judged on `closes` (a window's state): its
/// words, too few closes for a move's `bars`, or a percent move's base close
/// not above 0, which never moves by a percent. `None` with no move, or when
/// each can be judged.
#[must_use]
pub fn unjudged(watch: &Watch, closes: Result<&[f64], &Unready>) -> Option<Unready> {
    let Trigger::Level {
        condition,
        and,
        interval,
        ..
    } = &watch.trigger
    else {
        return None;
    };
    std::iter::once(condition).chain(and).find_map(|one| {
        let Condition::Move { when, bars, .. } = *one else {
            return None;
        };
        let closes = match closes {
            Ok(closes) => closes,
            Err(why) => return Some(why.clone()),
        };
        let interval = interval.as_deref().unwrap_or_default();
        match closes.len().checked_sub(bars as usize).map(|at| closes[at]) {
            None => Some(Unready::Waiting(format!(
                "{} of {bars} {interval} bars read",
                closes.len()
            ))),
            Some(back) if when.percent() && back <= 0.0 => Some(Unready::Waiting(
                "a percent move needs a close above 0".into(),
            )),
            Some(_) => None,
        }
    })
}

/// The symbol and [`Span`] of a watch whose drawing is read in bar-index
/// space, or holding a move.
#[must_use]
pub fn window_of(watch: &Watch) -> Option<(&Subject, Span)> {
    let Trigger::Level {
        symbol,
        interval: Some(interval),
        condition,
        and,
        session,
    } = &watch.trigger
    else {
        return None;
    };
    if let Condition::Drawing { shape, .. } = condition
        && indexed(*shape)
    {
        return Some((
            symbol,
            Span {
                interval: interval.clone(),
                drawn: true,
                session: hours(*session),
            },
        ));
    }
    std::iter::once(condition)
        .chain(and)
        .any(|one| matches!(one, Condition::Move { .. }))
        .then(|| {
            (
                symbol,
                Span {
                    interval: interval.clone(),
                    drawn: false,
                    session: hours(*session),
                },
            )
        })
}

/// What `watch` says as an `add` body: its row's members `add` takes.
#[must_use]
pub fn said(watch: &Watch) -> AlertSpec {
    let mut row = serde_json::to_value(watch).expect("plain data renders");
    if let Some(row) = row.as_object_mut() {
        row.retain(|key, _| FIELDS.contains(&key.as_str()));
    }
    serde_json::from_value(row).expect("a watch's row reads as its body")
}

/// `changes` over `watch`, checked as an `add` body is, and the watch re-armed,
/// which restarts a stopped or paused alert.
///
/// # Errors
/// What is wrong with the edited watch, in the wire's words.
pub fn edit(watch: &mut Watch, changes: &AlertSpec, now_utc: i64) -> Result<(), String> {
    let patch = serde_json::to_value(changes).map_err(|e| e.to_string())?;
    let patch = patch.as_object().ok_or("a JSON object")?;
    let mut body = serde_json::to_value(said(watch)).map_err(|e| e.to_string())?;
    if let Some(row) = body.as_object_mut() {
        // A price or a move replaces a drawing only with `drawing: null`.
        if row.get("drawing").is_some_and(|id| !id.is_null())
            && !patch.contains_key("drawing")
            && ["price", "value"]
                .iter()
                .any(|key| patch.contains_key(*key))
        {
            return Err("a drawing's alert takes drawing: null to become a price or a move".into());
        }
        let held = row.get("notify").cloned();
        row.extend(patch.clone());
        // A partial `notify` changes only the keys it names.
        if let (Some(Value::Object(mut notify)), Some(Value::Object(keys))) =
            (held, patch.get("notify"))
        {
            notify.extend(keys.clone());
            row.insert("notify".into(), Value::Object(notify));
        }
    }
    let spec = serde_json::from_value(body).map_err(|e| e.to_string())?;
    let (trigger, alert) = adding(&spec, now_utc)?;
    watch.trigger = trigger;
    watch.alert = alert;
    watch.state = State::Active;
    watch.last_side = [None; 2];
    Ok(())
}

/// Pause: an active watch stops polling until an edit restarts it.
///
/// # Errors
/// The watch is not active.
pub fn pause(watch: &mut Watch) -> Result<(), String> {
    if watch.state != State::Active {
        return Err("not active".into());
    }
    watch.state = State::Paused;
    Ok(())
}

/// Mark as read: every fire of the watches `ids` names (every
/// watch when `None`), or with `at_utc` only the fire at that second, a log
/// row clicked.
///
/// # Errors
/// An id `held` has no watch for.
pub fn mark_read(
    held: &mut [Watch],
    ids: Option<&[uuid::Uuid]>,
    at_utc: Option<i64>,
) -> Result<(), String> {
    if let Some(id) = ids.and_then(|ids| ids.iter().find(|id| !held.iter().any(|w| w.id == **id))) {
        return Err(format!("no watch {id}"));
    }
    for watch in held
        .iter_mut()
        .filter(|w| ids.is_none_or(|ids| ids.contains(&w.id)))
    {
        for fire in watch
            .fires
            .iter_mut()
            .filter(|f| at_utc.is_none_or(|at| f.at_utc == at))
        {
            fire.read = true;
        }
    }
    Ok(())
}

/// Clone: a new active watch per id, its source's trigger and
/// alert, beside the source whatever its state — the one path past
/// [`duplicate`].
///
/// A copy is bound as an add is ([`bind`]).
///
/// # Errors
/// `no watch <id>` for an id `held` lacks, `expired <id>` for a source whose
/// expiry is past `now_utc`, or a copy [`bind`] refuses; nothing is cloned
/// then.
pub fn clone(
    held: &[Watch],
    ids: &[uuid::Uuid],
    annotations: &Sets,
    time_based: bool,
    now_utc: i64,
    host: &IndicatorHost,
    desk: DeskId,
) -> Result<Vec<Watch>, String> {
    ids.iter()
        .map(|id| {
            let source = held
                .iter()
                .find(|watch| watch.id == *id)
                .ok_or_else(|| format!("no watch {id}"))?;
            if source.alert.expires_utc.is_some_and(|at| at <= now_utc) {
                return Err(format!("expired {id}"));
            }
            let mut trigger = source.trigger.clone();
            // The copy keeps the source's session, already its chart's.
            let source_session = match &trigger {
                Trigger::Level { session, .. } => *session,
                Trigger::Instant { .. } => BarSession::Regular,
            };
            bind(
                &mut trigger,
                &source.alert,
                annotations,
                time_based,
                now_utc,
                host,
                desk,
                source_session,
                true,
            )?;
            let mut alert = source.alert.clone();
            // Starting the agent is opted into per watch, never copied.
            alert.notify.agent = false;
            Ok(new(trigger, alert, now_utc))
        })
        .collect()
}

/// Clear log: every fire dropped; each watch keeps its state.
pub fn clear_log(held: &mut [Watch]) {
    for watch in held {
        watch.fires.clear();
    }
}

/// A new watch on `trigger`, active from `now_utc`.
#[must_use]
pub fn new(trigger: Trigger, alert: Alert, now_utc: i64) -> Watch {
    Watch {
        id: taji_types::ids::mint("watch"),
        trigger,
        alert,
        added_utc: now_utc,
        state: State::Active,
        fires: Vec::new(),
        tool: None,
        last_side: [None; 2],
        spot: None,
        source: None,
        refused: None,
        waiting: None,
        level: None,
        drawn: None,
        missing_since: None,
        of_value: None,
        reloads: None,
        rebased: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};
    use taji_trading::hub::TickEvent;
    use uuid::Uuid;

    /// A body as the wire reads it.
    fn spec(body: &Value) -> Result<AlertSpec, String> {
        serde_json::from_value(body.clone()).map_err(|e| e.to_string())
    }

    fn adding(body: &Value, now: i64) -> Result<(Trigger, Alert), String> {
        super::adding(&spec(body)?, now)
    }

    fn holder(body: Value, sets: &Sets) -> Value {
        let held = super::holder(spec(&body).expect("a body"), sets);
        serde_json::to_value(held).expect("a spec")
    }

    fn edit(watch: &mut Watch, patch: &Map<String, Value>, now: i64) -> Result<(), String> {
        super::edit(watch, &spec(&Value::Object(patch.clone()))?, now)
    }

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn level(symbol: &str, when: When, price: f64) -> Trigger {
        Trigger::Level {
            symbol: crate::it(symbol),
            condition: Condition::Price {
                when,
                price,
                upper: None,
            },
            interval: None,
            and: Vec::new(),
            session: BarSession::Regular,
        }
    }

    fn moving(when: When, value: f64, bars: u32) -> Watch {
        new(
            Trigger::Level {
                symbol: crate::it("equity:SPY"),
                condition: Condition::Move { when, value, bars },
                interval: Some("D".into()),
                and: Vec::new(),
                session: BarSession::Regular,
            },
            Alert::default(),
            0,
        )
    }

    fn watch(when: When, price: f64) -> Watch {
        new(level("equity:AAPL", when, price), Alert::default(), 0)
    }

    fn channel(when: When, every: bool) -> Watch {
        let mut w = new(
            Trigger::Level {
                symbol: crate::it("equity:AAPL"),
                condition: Condition::Price {
                    when,
                    price: 110.0,
                    upper: Some(100.0),
                },
                interval: None,
                and: Vec::new(),
                session: BarSession::Regular,
            },
            Alert::default(),
            0,
        );
        if every {
            w.alert.repeat = Repeat::Every;
        }
        w
    }

    fn ny() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::get("America/New_York").expect("zone")
    }

    /// A level's trip, no bars.
    fn trip_(watch: &mut Watch, spot: f64, now_utc: i64) -> Option<Fired> {
        trip(watch, spot, &[], now_utc, &ny())
    }

    /// A move is the spot against the close `bars` back, by percent or price,
    /// up or down. Short of that many closes, or at a percent of 0, it waits,
    /// fires nothing and says why; a level waits on no bar.
    #[test]
    fn a_move_over_n_bars_fires_both_ways_and_waits_short_of_them() {
        // Closed closes oldest first; the spot is the forming bar's close.
        let closes = [100.0, 104.0, 102.0];
        for (when, value, bars, polls, ends) in [
            (
                When::MovingUpPct,
                2.0,
                3,
                &[
                    (101.9, &closes[..], false, "1.9% over 3 bars"),
                    (102.0, &closes[1..], false, "two bars read"),
                    (102.0, &closes[..], true, "2% from 100"),
                ][..],
                State::Triggered,
            ),
            (
                When::MovingDownPct,
                2.0,
                1,
                &[
                    (100.0, &closes[..], false, "1.96% down"),
                    (99.96, &closes[..], true, "2% under 102"),
                ][..],
                State::Triggered,
            ),
            (
                When::MovingUp,
                1.5,
                2,
                &[
                    (105.0, &closes[..], false, "1 over 104"),
                    (105.5, &closes[..], true, "1.5 over 104"),
                ][..],
                State::Triggered,
            ),
            (
                When::MovingDown,
                1.5,
                1,
                &[
                    (103.0, &closes[..], false, "up from 102"),
                    (100.5, &closes[..], true, "1.5 under 102"),
                ][..],
                State::Triggered,
            ),
            (
                When::MovingUp,
                1.0,
                1,
                &[(200.0, &closes[..0], false, "no bars, no fire")][..],
                State::Active,
            ),
        ] {
            let mut w = moving(when, value, bars);
            for (at, &(spot, closes, fires, why)) in (1..).zip(polls) {
                let fired = trip(&mut w, spot, closes, at, &ny());
                assert_eq!(fired.is_some(), fires, "{when:?}: {why}");
            }
            assert_eq!(w.state, ends, "{when:?}");
        }

        let w = moving(When::MovingUpPct, 1.0, 3);
        assert_eq!(
            unjudged(&w, Ok(&[1.0, 2.0])),
            Some(Unready::Waiting("2 of 3 D bars read".into()))
        );
        assert_eq!(
            unjudged(&w, Ok(&[0.0, 1.0, 2.0])),
            Some(Unready::Waiting(
                "a percent move needs a close above 0".into()
            ))
        );
        let mut at_0 = moving(When::MovingUpPct, 1.0, 1);
        assert_eq!(
            trip(&mut at_0, 5.0, &[0.0], 1, &ny()),
            None,
            "no percent of 0"
        );
        assert_eq!(unjudged(&w, Ok(&[1.0, 1.0, 2.0])), None, "three read");
        assert_eq!(
            unjudged(
                &new(level("equity:SPY", When::Above, 1.0), Alert::default(), 0),
                Ok(&[])
            ),
            None,
            "a level"
        );
    }

    #[test]
    fn an_and_fires_only_when_both_hold() {
        let body = json!({"symbol": "equity:spy", "when": "moving_up_pct", "value": 1, "bars": 1, "interval": "D",
            "and": [{"when": "above", "price": 101}]});
        let (trigger, alert) = adding(&body, 10).expect("takes");
        let mut w = new(trigger, alert, 10);
        let closes = [100.0];
        assert_eq!(trip(&mut w, 100.5, &closes, 1, &ny()), None, "neither");
        assert_eq!(
            trip(&mut w, 101.0, &closes, 2, &ny()),
            None,
            "the move alone: 101 is not above 101"
        );
        w.trigger = adding(
            &json!({"symbol": "equity:SPY", "when": "moving_up_pct", "value": 5, "bars": 1,
            "interval": "D", "and": [{"when": "above", "price": 101}]}),
            10,
        )
        .expect("takes")
        .0;
        assert_eq!(
            trip(&mut w, 102.0, &closes, 3, &ny()),
            None,
            "the level alone"
        );
        w.trigger = adding(&body, 10).expect("takes").0;
        assert!(trip(&mut w, 101.5, &closes, 4, &ny()).is_some(), "both");
        assert_eq!(
            w.message(),
            "SPY, 1D Moving Up 1% in 1 bar and Greater Than 101.00"
        );

        let body = json!({"symbol": "equity:SPY", "when": "above", "price": 100, "and": [{"when": "crosses_up", "price": 105}]});
        let (trigger, alert) = adding(&body, 10).expect("takes");
        let mut w = new(trigger, alert, 10);
        assert_eq!(
            trip_(&mut w, 104.0, 1),
            None,
            "the first poll seeds the crossing"
        );
        assert!(
            trip_(&mut w, 106.0, 2).is_some(),
            "above 100 as it crosses 105"
        );
        assert_eq!(
            w.message(),
            "SPY Greater Than 100.00 and Crossing Up 105.00"
        );
    }

    #[test]
    fn a_move_out_of_its_clamps_is_refused_in_the_wires_words() {
        let ok = json!({"symbol": "equity:SPY", "when": "moving_up_pct", "value": 0.01, "bars": 300, "interval": "5m"});
        let (trigger, _) = adding(&ok, 10).expect("the floor and the ceiling");
        assert!(matches!(&trigger, Trigger::Level { interval: Some(i), .. } if i == "5m"));
        for (key, bad, why) in [
            ("value", json!(0.009), "value, a percent of at least 0.01"),
            ("value", json!(null), "value, a percent of at least 0.01"),
            ("bars", json!(0), "bars is a whole number 1-300"),
            ("bars", json!(301), "bars is a whole number 1-300"),
            (
                "bars",
                json!(1.5),
                "invalid type: floating point `1.5`, expected u32",
            ),
            (
                "interval",
                json!("10S"),
                "interval 10S: Ns seconds (1-59), Nm minutes (1-1439, no whole hour), Nh (1-24), D or ND (2-365), W or NW (2-52), M or NM (2-12), Y",
            ),
            (
                "and",
                json!([{"when": "above", "price": 1}, {"when": "below", "price": 2}]),
                "and is at most one condition",
            ),
            (
                "and",
                json!([{"when": "moving_down", "value": 0, "bars": 1}]),
                "and: value, a move above 0",
            ),
        ] {
            let mut body = ok.clone();
            body[key] = bad.clone();
            assert_eq!(
                adding(&body, 10).map(|_| ()),
                Err(why.to_string()),
                "{key}: {bad}"
            );
        }
        let abs = json!({"symbol": "equity:SPY", "when": "moving_down", "value": 0.001, "bars": 1});
        assert!(
            adding(&abs, 10).is_ok(),
            "an absolute move has no floor but 0"
        );
    }

    #[test]
    fn a_move_takes_the_charts_interval_and_a_level_none() {
        let (mut trigger, _) = adding(
            &json!({"symbol": "equity:SPY", "when": "moving_up", "value": 1, "bars": 1}),
            10,
        )
        .expect("takes");
        chart_interval(&mut trigger, Timeframe::Daily);
        let w = new(trigger, Alert::default(), 10);
        assert_eq!(w.message(), "SPY, 1D Moving Up 1.0000 in 1 bar");
        let (mut trigger, _) = adding(
            &json!({"symbol": "equity:SPY", "when": "crosses", "price": 1, "interval": "5m"}),
            10,
        )
        .expect("takes");
        chart_interval(&mut trigger, Timeframe::Daily);
        assert_eq!(
            trigger,
            level("equity:SPY", When::Crosses, 1.0),
            "a level keeps no interval"
        );
        let mut w = moving(When::MovingUpPct, 1.0, 3);
        assert_eq!(w.message(), "SPY, 1D Moving Up 1% in 3 bars");
        let patch = json!({"interval": "15m", "bars": 1});
        edit(&mut w, patch.as_object().expect("an object"), 1).expect("edits");
        assert_eq!(w.message(), "SPY, 15m Moving Up 1% in 1 bar");
        let back = json!({"when": "crosses", "price": 700});
        edit(&mut w, back.as_object().expect("an object"), 1).expect("back to a level");
        assert_eq!(w.trigger, level("equity:SPY", When::Crosses, 700.0));
    }

    /// 2024-03-01, a Friday, 10:30:20 ET: inside SPY's regular session.
    const FRI_1030: i64 = 1_709_307_020;

    /// A flat bar opening at `time`, closing at `close`.
    fn oc(time: i64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    /// A move's window on the regular session.
    fn a_moves_window() -> Window {
        Window::of(&Span {
            interval: String::new(),
            drawn: false,
            session: EquitySession::Regular,
        })
    }

    fn minutes(from: i64, to: i64) -> Bars {
        (from..=to).step_by(60).map(|t| oc(t, t as f64)).collect()
    }

    #[test]
    fn a_window_judges_only_closes_that_reach_the_forming_bar() {
        let start = FRI_1030 - 20;
        let mut w = a_moves_window();
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "1m", FRI_1030),
            Err(Unready::Waiting("reading 1m bars".into()))
        );
        assert!(
            w.due(&crate::it("equity:SPY"), "1m", FRI_1030),
            "never read"
        );
        // A forming bar answered: the closes are the bars before it.
        w.take(
            Ok(minutes(start - 600, start)),
            &crate::it("equity:SPY"),
            "1m",
            FRI_1030,
        );
        let closes = w
            .state(&crate::it("equity:SPY"), "1m", FRI_1030)
            .expect("current");
        assert_eq!(
            (closes.len(), closes.last()),
            (10, Some(&((start - 60) as f64)))
        );
        assert!(
            !w.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 30),
            "judged, no read"
        );
        // Once it closes, the window waits and reads again within seconds.
        let waiting = Unready::Waiting("waiting on the 1m bar before the forming one".into());
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "1m", FRI_1030 + 45),
            Err(waiting.clone())
        );
        w.asked_utc = Some(FRI_1030 + 42);
        assert!(
            !w.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 46),
            "asked 4 s ago"
        );
        assert!(
            w.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 47),
            "5 s after the last ask"
        );
        // No forming bar answered: the newest closed must be the one right before now's.
        w.take(
            Ok(minutes(start - 600, start - 60)),
            &crate::it("equity:SPY"),
            "1m",
            FRI_1030,
        );
        assert!(
            w.state(&crate::it("equity:SPY"), "1m", FRI_1030).is_ok(),
            "10:29 closed, 10:30 forming"
        );
        // A lagging feed's newest is 10:15: never judged, read again in a minute.
        w.take(
            Ok(minutes(start - 1200, start - 900)),
            &crate::it("equity:SPY"),
            "1m",
            FRI_1030,
        );
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "1m", FRI_1030),
            Err(waiting)
        );
        w.asked_utc = Some(FRI_1030);
        assert!(!w.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 59));
        assert!(w.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 60));
        let mut up = moving(When::MovingUp, 0.5, 1);
        let state = w.state(&crate::it("equity:SPY"), "1m", FRI_1030);
        let closes = state.as_deref().unwrap_or_default();
        assert_eq!(
            trip(&mut up, 1e12, closes, FRI_1030, &ny()),
            None,
            "a lagging window never fires"
        );
        assert_eq!(
            unjudged(&up, state.as_deref()),
            Some(Unready::Waiting(
                "waiting on the 1m bar before the forming one".into()
            ))
        );
    }

    #[test]
    fn a_failed_bars_read_refuses_the_move_and_backs_off() {
        let mut w = a_moves_window();
        w.take(
            Err("timeframe 45m: no provider serves it".into()),
            &crate::it("equity:SPY"),
            "45m",
            FRI_1030,
        );
        let refused =
            Unready::Refused("no bars for 45m: timeframe 45m: no provider serves it".into());
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "45m", FRI_1030),
            Err(refused.clone())
        );
        let w_ = moving(When::MovingUpPct, 1.0, 1);
        assert_eq!(unjudged(&w_, Err(&refused)), Some(refused));
        w.asked_utc = Some(FRI_1030);
        assert!(!w.due(&crate::it("equity:SPY"), "45m", FRI_1030 + 59));
        assert!(
            w.due(&crate::it("equity:SPY"), "45m", FRI_1030 + 60),
            "a minute"
        );
        w.take(
            Err("again".into()),
            &crate::it("equity:SPY"),
            "45m",
            FRI_1030,
        );
        assert!(
            !w.due(&crate::it("equity:SPY"), "45m", FRI_1030 + 119),
            "then two"
        );
        w.take(Ok(Vec::new()), &crate::it("equity:SPY"), "45m", FRI_1030);
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "45m", FRI_1030),
            Err(Unready::Refused("no bars for 45m: none answered".into()))
        );
        let (tx, rx) = std::sync::mpsc::channel();
        w.reading(rx, FRI_1030);
        drop(tx);
        assert!(!w.due(&crate::it("equity:SPY"), "45m", FRI_1030 + 1));
        assert_eq!(
            w.state(&crate::it("equity:SPY"), "45m", FRI_1030),
            Err(Unready::Refused("no bars for 45m: the read stopped".into()))
        );
    }

    #[test]
    fn a_months_bars_close_by_the_calendar() {
        let day = |y: i16, m: i8, d: i8| {
            jiff::civil::date(y, m, d)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .expect("a date")
                .timestamp()
                .as_second()
        };
        // Each at 10:00 ET (15:00 UTC), a session: the 31st of a 31-day month,
        // a leap year's Feb 29, then Mar 1 after it.
        for (now, months, closed) in [
            (day(2024, 1, 31), [(2023, 11), (2023, 12), (2024, 1)], 2),
            (day(2024, 2, 29), [(2023, 12), (2024, 1), (2024, 2)], 2),
            (day(2024, 3, 1), [(2024, 1), (2024, 2), (2024, 3)], 2),
        ] {
            let now = now + 15 * 3600;
            let bars: Bars = months
                .iter()
                .map(|&(y, m)| oc(day(y, m, 1), f64::from(m)))
                .collect();
            let mut w = a_moves_window();
            w.take(Ok(bars.clone()), &crate::it("equity:SPY"), "M", now);
            let closes = w
                .state(&crate::it("equity:SPY"), "M", now)
                .expect("the month forming");
            assert_eq!(
                closes.len(),
                closed,
                "{now}: this month forms, the rest closed"
            );
            assert_eq!(closes.last(), Some(&bars[1].close));
        }
        // Mar 1 with no March bar yet: February closed, but not the one right before.
        let now = day(2024, 3, 1) + 15 * 3600;
        let mut w = a_moves_window();
        w.take(
            Ok(vec![oc(day(2024, 1, 1), 1.0), oc(day(2024, 2, 1), 2.0)]),
            &crate::it("equity:SPY"),
            "M",
            now,
        );
        assert!(
            w.state(&crate::it("equity:SPY"), "M", now).is_err(),
            "no forming month answered"
        );
    }

    /// Above and below fire past their level, once and then never, or on
    /// `every` no sooner than a minute after the last. Each row is one watch
    /// and its polls in order: the spot, the second, whether it fires and why.
    #[test]
    fn above_and_below_fire_once() {
        for (when, repeat, polls, ends) in [
            (
                When::Above,
                Repeat::Once,
                &[
                    (100.0, 1, false, "at the level is not above"),
                    (101.0, 2, true, "over it"),
                    (102.0, 300, false, "a triggered watch is inert"),
                ][..],
                State::Triggered,
            ),
            (
                When::Below,
                Repeat::Once,
                &[
                    (100.0, 1, false, "at the level is not below"),
                    (99.9, 2, true, "under it"),
                ][..],
                State::Triggered,
            ),
            (
                When::Above,
                Repeat::Every,
                &[
                    (101.0, 1_000, true, "over it"),
                    (101.0, 1_059, false, "59 s later"),
                    (101.0, 1_060, true, "a minute later"),
                    (99.0, 1_200, false, "the condition lapsed"),
                ][..],
                State::Active,
            ),
        ] {
            let mut w = watch(when, 100.0);
            w.alert.repeat = repeat;
            let mut fires = Vec::new();
            for &(spot, now, fire, why) in polls {
                let fired = trip_(&mut w, spot, now);
                assert_eq!(
                    fired.as_ref().map(|f| (f.at_utc, f.price)),
                    fire.then_some((now, Some(spot))),
                    "{when:?} {repeat:?} at {spot}: {why}"
                );
                fires.extend(fired);
            }
            assert_eq!(w.state, ends, "{when:?} {repeat:?}");
            assert_eq!(w.fires, fires, "{when:?} {repeat:?}: the log");
        }
    }

    #[test]
    fn a_first_price_frames_the_row_and_a_tick_does_not() {
        let mut w = watch(When::Above, 100.0);
        let source = Some("sim".to_string());
        assert!(fed(&mut w, None, &source, None), "its feed opened");
        assert!(fed(&mut w, Some(99.0), &source, None), "its first price");
        assert!(!fed(&mut w, Some(99.5), &source, None), "a tick");
        assert_eq!(w.spot, Some(99.5));
        assert!(fed(&mut w, None, &source, None), "its price is gone");
    }

    /// Each row is one watch and its polls in order: the spot, the second,
    /// whether it fires and why.
    #[test]
    fn a_crossing_or_a_channel_fires_on_its_own_side_and_direction() {
        // The band is 100–110 whichever price is `upper`.
        for (mut w, polls) in [
            (
                watch(When::Crosses, 100.0),
                &[
                    (99.0, 1, false, "the first poll only seeds"),
                    (98.0, 2, false, "the same side is no crossing"),
                    (101.0, 3, true, "the side changed"),
                ][..],
            ),
            (
                watch(When::Crosses, 100.0),
                &[
                    (101.0, 1, false, "the first poll only seeds"),
                    (102.0, 2, false, "the same side is no crossing"),
                    (99.0, 3, true, "the side changed"),
                ][..],
            ),
            (
                watch(When::CrossesUp, 100.0),
                &[
                    (101.0, 1, false, "the first poll only seeds"),
                    (99.0, 2, false, "downward is not up"),
                    (100.0, 3, true, "up through the level"),
                    (99.0, 4, false, "a fired watch is inert"),
                    (101.0, 5, false, "a fired watch is inert"),
                ][..],
            ),
            (
                watch(When::CrossesDown, 100.0),
                &[
                    (99.0, 1, false, "the first poll only seeds"),
                    (101.0, 2, false, "upward is not down"),
                    (99.5, 3, true, "down through the level"),
                    (101.0, 4, false, "a fired watch is inert"),
                    (99.0, 5, false, "a fired watch is inert"),
                ][..],
            ),
            (
                channel(When::EnteringChannel, false),
                &[
                    (105.0, 1, false, "the first poll only seeds"),
                    (111.0, 2, false, "leaving is not entering"),
                    (109.0, 3, true, "in from above"),
                ][..],
            ),
            (
                channel(When::ExitingChannel, false),
                &[
                    (99.0, 1, false, "the first poll only seeds"),
                    (101.0, 2, false, "entering is not exiting"),
                    (99.0, 3, true, "out through the floor"),
                ][..],
            ),
            (
                channel(When::InsideChannel, true),
                &[
                    (111.0, 1, false, "over the band"),
                    (105.0, 2, true, "inside at once"),
                    (100.0, 100, false, "the edge is outside"),
                ][..],
            ),
            (
                channel(When::OutsideChannel, false),
                &[
                    (105.0, 1, false, "inside the band"),
                    (110.0, 2, true, "the edge is outside"),
                ][..],
            ),
        ] {
            let words = w.message();
            for &(spot, now, fires, why) in polls {
                let fired = trip_(&mut w, spot, now);
                assert_eq!(fired.is_some(), fires, "{words} at {spot}: {why}");
            }
        }
    }

    /// A watch that paused or expired is inert until an edit restarts it, as
    /// an edit restarts one that fired its once. One that fired leaves its
    /// level free for another; one that expired says so once, and restarts on
    /// a later expiry alone.
    #[test]
    fn a_stopped_watch_is_inert_until_an_edit_restarts_it() {
        let mut w = watch(When::Above, 100.0);
        pause(&mut w).expect("an active watch pauses");
        assert_eq!(trip_(&mut w, 101.0, 1), None, "a paused watch is inert");
        assert!(pause(&mut w).is_err(), "only an active one pauses");
        let patch = json!({"price": 102.5, "trigger": "every"});
        edit(&mut w, patch.as_object().expect("an object"), 1).expect("edits");
        assert_eq!(w.state, State::Active, "the edit restarts it");
        assert_eq!(w.trigger, level("equity:AAPL", When::Above, 102.5));
        assert_eq!(w.alert.repeat, Repeat::Every);
        assert!(trip_(&mut w, 103.0, 2).is_some(), "the edited level fires");

        let mut held = vec![watch(When::Above, 100.0)];
        assert!(duplicate(&held, &level("equity:AAPL", When::Above, 100.0)));
        assert!(!duplicate(&held, &level("equity:AAPL", When::Below, 100.0)));
        assert!(!duplicate(&held, &level("equity:MSFT", When::Above, 100.0)));
        trip_(&mut held[0], 101.0, 1).expect("fires");
        assert!(
            !duplicate(&held, &level("equity:AAPL", When::Above, 100.0)),
            "a fired watch holds its level no more"
        );

        let mut once = watch(When::Below, 100.0);
        trip_(&mut once, 99.0, 1).expect("fires");
        edit(&mut once, &Map::new(), 2).expect("a bare edit is Restart");
        assert_eq!(once.state, State::Active, "a fired watch restarts");
        assert!(
            trip_(&mut once, 99.0, 3).is_some(),
            "once has no minute's floor"
        );

        let mut expired = watch(When::Above, 100.0);
        expired.alert.expires_utc = Some(50);
        assert!(!expire(&mut expired, 49), "a second before its expiry");
        assert!(expire(&mut expired, 50), "at its expiry");
        assert_eq!(expired.state, State::Expired);
        assert!(!expire(&mut expired, 51), "it says so once");
        assert_eq!(
            trip_(&mut expired, 101.0, 51),
            None,
            "an expired watch is inert"
        );
        assert_eq!(expired_text(&expired), "AAPL Greater Than 100.00: expired");
        assert!(
            edit(&mut expired, &Map::new(), 51).is_err(),
            "still past its expiry"
        );
        let later = json!({"expires_utc": 600});
        edit(&mut expired, later.as_object().expect("an object"), 51).expect("a new expiry");
        assert_eq!(expired.state, State::Active, "a later expiry restarts it");
    }

    #[test]
    fn a_bad_body_is_refused() {
        let ok = json!({"symbol": "equity:aapl", "when": "entering_channel", "price": 110, "upper": 100,
            "trigger": "every", "expires_utc": 100, "message": " hi ", "name": "", "notify": {"sound": false}});
        let (trigger, alert) = adding(&ok, 10).expect("takes");
        assert_eq!(
            trigger,
            Trigger::Level {
                symbol: crate::it("equity:AAPL"),
                condition: Condition::Price {
                    when: When::EnteringChannel,
                    price: 110.0,
                    upper: Some(100.0)
                },
                interval: None,
                and: Vec::new(),
                session: BarSession::Regular,
            }
        );
        assert_eq!(
            alert,
            Alert {
                repeat: Repeat::Every,
                expires_utc: Some(100),
                message: "hi".into(),
                name: None,
                notify: Notify {
                    sound: false,
                    ..Notify::default()
                },
            }
        );
        for (key, bad) in [
            ("symbol", json!("")),
            ("when", json!("sideways")),
            ("price", json!(-1)),
            ("upper", json!(null)),
            ("upper", json!(110)),
            ("trigger", json!("twice")),
            ("expires_utc", json!(10)),
            ("expires_utc", json!("soon")),
            ("message", json!(1)),
            ("notify", json!({"toast": "yes"})),
            ("notify", json!({"sound_secs": 7})),
            ("notify", json!({"schedule": "nights"})),
            (
                "notify",
                json!({"schedule": {"days": [], "from": "09:00", "to": "18:00"}}),
            ),
            (
                "notify",
                json!({"schedule": {"days": ["mo"], "from": "24:00", "to": "18:00"}}),
            ),
            (
                "notify",
                json!({"schedule": {"days": ["xx"], "from": "09:00", "to": "18:00"}}),
            ),
            (
                "notify",
                json!({"schedule": {"days": ["mo"], "from": "9", "to": "18:00"}}),
            ),
        ] {
            let mut body = ok.clone();
            body[key] = bad.clone();
            assert!(adding(&body, 10).is_err(), "{key}: {bad}");
        }
        let unpriced = json!({"symbol": "equity:AAPL", "when": "above"});
        assert_eq!(
            adding(&unpriced, 10).unwrap_err(),
            "price is missing: send the level as a number above 0"
        );
        let every_instant =
            json!({"fire": {"kind": "et_wall", "hour": 9, "minute": 35}, "trigger": "every"});
        assert!(adding(&every_instant, 10).is_err());
        let edit = |body: Value| serde_json::from_value::<AlertEdit>(body);
        assert!(edit(json!({"price": 1})).is_err(), "no id");
        assert!(edit(json!({"id": Uuid::nil(), "colour": "red"})).is_err());
        let edit = edit(json!({"id": Uuid::nil(), "price": 1})).expect("takes");
        assert_eq!(
            (edit.id, edit.changes),
            (
                Uuid::nil(),
                AlertSpec {
                    price: Said::Is(Operand::Value(1.0)),
                    ..AlertSpec::default()
                }
            )
        );
    }

    /// The window's Create alert body, pinned in `plugins/chart/ui/acts.test.ts`.
    #[test]
    fn the_dialogs_body_is_taken() {
        let body = json!({"symbol": "equity:SPY", "when": "crosses", "price": 778.1, "trigger": "every",
            "expires_utc": null, "message": "", "name": "",
            "notify": {"toast": true, "sound": true, "sound_secs": 0, "schedule": "24/7"}});
        let (trigger, alert) = adding(&body, 10).expect("takes");
        let w = new(trigger, alert, 10);
        assert_eq!(
            (w.alert.repeat, w.alert.name.clone()),
            (Repeat::Every, None)
        );
        assert_eq!(w.message(), "SPY Crossing 778.10");
        assert_eq!(
            w.alert.notify,
            Notify {
                sound: true,
                ..Notify::default()
            }
        );
    }

    #[test]
    fn the_message_defaults_to_the_symbol_and_condition() {
        let mut w = watch(When::Crosses, 778.1);
        assert_eq!(w.message(), "AAPL Crossing 778.10");
        assert_eq!(
            note_text(&w, Some(779.255)),
            "AAPL Crossing 778.10: 779.255"
        );
        w.alert.message = "breakout".into();
        assert_eq!(note_text(&w, Some(779.0)), "breakout: 779.00");
        assert_eq!(
            channel(When::InsideChannel, false).message(),
            "AAPL Inside Channel (Upper Bound: 110.00, Lower Bound: 100.00)"
        );
        assert_eq!(taji_pane_layout::price_words(0.000_125), "0.000125");
    }

    #[test]
    fn a_clone_of_an_active_watch_is_a_second_live_one_that_never_starts_the_agent() {
        let mut held = vec![watch(When::Above, 100.0)];
        held[0].alert.notify.agent = true;
        let copies = clone(
            &held,
            &[held[0].id],
            &Sets::new(),
            true,
            5,
            &IndicatorHost::of(defs::DEFS),
            DeskId::new(),
        )
        .expect("clones");
        assert!(!copies[0].alert.notify.agent, "the clone starts no agent");
        assert!(held[0].alert.notify.agent, "the source keeps its own");
        held[0].alert.notify.agent = false;

        held[0].alert.name = Some("breakout".into());
        let copies = clone(
            &held,
            &[held[0].id],
            &Sets::new(),
            true,
            5,
            &IndicatorHost::of(defs::DEFS),
            DeskId::new(),
        )
        .expect("clones");
        held.extend(copies);
        assert_eq!(held.len(), 2);
        assert_ne!(held[0].id, held[1].id);
        assert_eq!(
            (
                &held[1].trigger,
                &held[1].alert,
                held[1].state,
                held[1].added_utc
            ),
            (&held[0].trigger, &held[0].alert, State::Active, 5)
        );
        assert!(duplicate(&held, &held[0].trigger), "add still refuses it");
        assert_eq!(
            clone(
                &held,
                &[Uuid::nil()],
                &Sets::new(),
                true,
                5,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new()
            )
            .map(|_| ()),
            Err(format!("no watch {}", Uuid::nil()))
        );
        held[0].alert.expires_utc = Some(4);
        assert_eq!(
            clone(
                &held,
                &[held[0].id],
                &Sets::new(),
                true,
                5,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new()
            )
            .map(|_| ()),
            Err(format!("expired {}", held[0].id))
        );
    }

    fn rank_of(table: &str) -> Value {
        json!({"tool": {"table": table, "column": "rank"}})
    }

    /// Refused at add and at edit alike.
    fn refused(body: Value) -> Option<String> {
        let added = adding(&body, 0).err();
        let mut held = watch(When::Above, 1.0);
        let patch = body.as_object().expect("an object").clone();
        assert_eq!(edit(&mut held, &patch, 0).err(), added, "{body}");
        added
    }

    #[test]
    fn a_tables_value_is_judged_alone_against_numbers_and_no_earlier_value() {
        for when in [
            When::Crosses,
            When::CrossesUp,
            When::CrossesDown,
            When::EnteringChannel,
            When::ExitingChannel,
            When::MovingUp,
            When::MovingDownPct,
        ] {
            let body = json!({"symbol": "equity:AAPL", "when": when.word(), "of": rank_of("t"),
                "price": 6, "upper": 9, "value": 1, "bars": 1});
            assert_eq!(refused(body), Some(TOOL_WHEN.into()), "{when:?}");
        }
        for when in [When::Above, When::InsideChannel] {
            let body = json!({"symbol": "equity:AAPL", "when": when.word(), "of": rank_of("t"),
                "price": 6, "upper": 9});
            assert_eq!(refused(body), None, "{when:?}");
        }
        let rsi = json!({"indicator": {"name": "rsi", "params": {}, "plot": "rsi"}});
        for (of, price) in [
            (rank_of("t"), json!("price")),
            (rank_of("t"), rsi.clone()),
            (rank_of("t"), rank_of("u")),
            (json!("price"), rank_of("t")),
            (rsi, rank_of("t")),
        ] {
            let body = json!({"symbol": "equity:AAPL", "when": "below", "of": of, "price": price});
            assert_eq!(refused(body.clone()), Some(TOOL_BOUND.into()), "{body}");
        }
        let price = json!({"when": "above", "price": 100});
        let tool = json!({"when": "below", "of": rank_of("t"), "price": 6});
        for body in [
            json!({"symbol": "equity:AAPL", "when": "above", "price": 1, "and": [tool]}),
            json!({"symbol": "equity:AAPL", "when": "below", "of": rank_of("t"), "price": 6,
                "and": [price]}),
        ] {
            assert_eq!(refused(body.clone()), Some(TOOL_ALONE.into()), "{body}");
        }
    }

    /// A stored table `Movers`, ranked, of one column `gap`, computed at `at`.
    fn movers(at: i64) -> crate::table::Table {
        serde_json::from_value(json!({"id": "t", "title": "Movers", "computed_utc": at,
            "spec": {"universe": {"list": []}, "columns": []},
            "rank": {"of": "t", "weights": {"gap": 1}},
            "columns": [{"name": "gap", "label": "Gap", "unit": null, "how": ""}],
            "rows": [{"symbol": "equity:AAPL", "cells": [{"value": 3.0, "provider": null, "at_utc": at}]}],
            "gaps": [], "assumed": []}))
        .expect("a table")
    }

    fn on(column: &str, label: &str) -> Watch {
        let body = json!({"symbol": "equity:AAPL", "when": "above", "price": 2,
            "of": {"tool": {"table": "t", "column": column, "label": label}}});
        let (trigger, alert) = adding(&body, 0).expect("adds");
        new(trigger, alert, 0)
    }

    /// An add reads its table's value off the table as it stands: refused where
    /// no table, column or rank holds it, else labelled by the kernel, whose
    /// label replaces a sent one, and its judgement seeded, firing nothing.
    #[test]
    fn a_tables_value_is_refused_or_labelled_and_seeded_at_add() {
        let mut unranked = movers(5);
        unranked.rank = None;
        for (column, table, why) in [
            ("gap", None, "no stored table t"),
            ("nope", Some(movers(5)), "table t has no column nope"),
            ("rank", Some(unranked), "table t is not ranked"),
        ] {
            let mut watch = on(column, "");
            assert_eq!(tooled(&mut watch, table.as_ref()), Err(why.into()));
        }

        let mut watch = on("gap", "mine");
        chart_interval(&mut watch.trigger, Timeframe::Daily);
        tooled(&mut watch, Some(&movers(5))).expect("a stored column");
        assert_eq!(
            tool_of(&watch.trigger).and_then(|tool| tool.label.as_deref()),
            Some("Movers · Gap")
        );
        assert_eq!(
            watch.message(),
            "Movers · Gap Greater Than 2.00 on AAPL",
            "no interval"
        );
        assert_eq!(
            watch.tool,
            Some(ToolJudged {
                computed_utc: 5,
                held: true
            })
        );
        assert!(watch.fires.is_empty());
        let mut watch = on("rank", "");
        tooled(&mut watch, Some(&movers(0))).expect("a stored rank");
        assert_eq!(watch.tool, None, "a table never computed");
    }

    /// A table's value is one instant: a replay (a study's trigger or
    /// split, a table's `where`) refuses it in a sentence.
    #[test]
    fn replay_refuses_a_tables_value() {
        let trigger: Trigger = serde_json::from_value(json!({"symbol": "equity:AAPL",
            "when": "above", "of": "price", "session": "regular",
            "price": {"tool": {"table": "movers", "column": "rank"}}}))
        .expect("a trigger");
        assert_eq!(
            replay(&trigger, &[], &[], &IndicatorHost::of(defs::DEFS), DeskId::new()),
            Err(
                "a table's value is one instant: a study, a split or a table's where cannot replay it"
                    .into()
            )
        );
    }

    /// A product's column is an operand once its read checks: no
    /// `interval`, a snapshot product, a text column and a `symbols` word are
    /// each refused in a sentence; an accepted one is labelled by the
    /// kernel, a sent label replaced.
    #[test]
    fn a_product_operand_is_checked_and_labelled_at_add() {
        let add = |product: Value, interval: Option<&str>| {
            let mut body = json!({"symbol": "equity:AAPL", "when": "crosses", "of": "price",
                "price": {"product": product}});
            if let Some(interval) = interval {
                body["interval"] = interval.into();
            }
            let (mut trigger, alert) = adding(&serde_json::from_value(body).expect("a body"), 0)?;
            bind(
                &mut trigger,
                &alert,
                &Sets::new(),
                true,
                0,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
                BarSession::Regular,
                false,
            )?;
            Ok::<_, String>(trigger)
        };
        let refused = |product: Value, interval| add(product, interval).unwrap_err();
        assert_eq!(
            refused(json!({"name": "quotes", "column": "bid"}), None),
            "interval: a product's column is read per bar"
        );
        assert_eq!(
            refused(json!({"name": "chains", "column": "strike"}), Some("5m")),
            "`chains` is a snapshot, many rows an instant: a product is read a row an instant."
        );
        assert_eq!(
            refused(json!({"name": "quotes", "column": "symbol"}), Some("5m")),
            "quotes: no number or bool column symbol"
        );
        assert_eq!(
            refused(
                json!({"name": "quotes", "column": "bid", "words": {"symbols": "equity:MSFT"}}),
                Some("5m")
            ),
            "quotes takes no word symbols"
        );
        let trigger = add(
            json!({"name": "quotes", "column": "bid_size", "label": "mine"}),
            Some("5m"),
        )
        .expect("takes");
        let Trigger::Level {
            condition: Condition::Indicator { price, .. },
            interval,
            ..
        } = &trigger
        else {
            panic!("an indicator condition: {trigger:?}");
        };
        assert_eq!(interval.as_deref(), Some("5m"));
        assert_eq!(
            price.as_ref().map(Operand::words).as_deref(),
            Some("Bid size")
        );
    }

    fn et_wall(hour: i8, minute: i8) -> AlertFire {
        serde_json::from_value(json!({"kind": "et_wall", "hour": hour, "minute": minute}))
            .expect("a fire")
    }

    /// An instant's fire is its instant's, logged when a late poll found it: one
    /// at a wall time then triggers, a repeating one at the last step of its
    /// window. Each row is a watch and the seconds past 09:00 ET it is polled at.
    #[test]
    fn an_instant_watch_fires_at_each_of_its_instants_and_logs_a_late_poll() {
        // 2024-11-29 14:00 UTC is 09:00 ET on the half day; 09:35 ET is 14:35 UTC.
        let half_day = 1_732_888_800;
        // 2024-11-27 14:00 UTC is 09:00 ET; the window is 09:35 to 15:45 ET, every 2 h.
        let whole_day = 1_732_716_000;
        let repeating: AlertFire = serde_json::from_value(json!({"kind": "et_wall_repeating",
            "hour": 9, "minute": 35, "every_minutes": 120, "until_before_session_end": 15}))
        .expect("a fire");
        for (case, fire, message, added, polls, notes, logged) in [
            (
                "a late poll",
                et_wall(9, 35),
                "",
                half_day,
                vec![34 * 60, 40 * 60, 86_400 * 3],
                &[("Time alert: 09:35 ET", State::Triggered)][..],
                &[(35 * 60, Some(40 * 60))][..],
            ),
            (
                "a message of its own",
                et_wall(9, 35),
                "Check the open",
                half_day,
                vec![40 * 60],
                &[("Check the open: 09:35 ET", State::Triggered)][..],
                &[(35 * 60, Some(40 * 60))][..],
            ),
            (
                "a poll on time",
                et_wall(9, 35),
                "",
                half_day,
                vec![35 * 60],
                &[("Time alert: 09:35 ET", State::Triggered)][..],
                &[(35 * 60, None)][..],
            ),
            (
                "each step of a window",
                repeating,
                "",
                whole_day,
                (0..=7 * 3600).step_by(300).collect(),
                &[
                    ("Time alert: 09:35 ET", State::Active),
                    ("Time alert: 11:35 ET", State::Active),
                    ("Time alert: 13:35 ET", State::Active),
                    ("Time alert: 15:35 ET", State::Triggered),
                ][..],
                &[
                    (35 * 60, None),
                    (155 * 60, None),
                    (275 * 60, None),
                    (395 * 60, None),
                ][..],
            ),
        ] {
            let alert = Alert {
                message: message.into(),
                ..Alert::default()
            };
            let mut w = new(instant(fire, None).expect("a valid fire"), alert, added);
            assert_eq!(next_utc(&w), Some(added + 35 * 60), "{case}");
            let mut seen = Vec::new();
            for after in polls {
                if let Some(text) = ring(&mut w, added + after, &ny()) {
                    seen.push((text, w.state));
                }
            }
            let notes: Vec<_> = (notes.iter())
                .map(|&(text, state)| (text.to_string(), state))
                .collect();
            assert_eq!(seen, notes, "{case}");
            let fires: Vec<_> = (w.fires.iter())
                .map(|f| (f.at_utc, f.price, f.logged_utc))
                .collect();
            let logged: Vec<_> = (logged.iter())
                .map(|&(at, late): &(i64, Option<i64>)| {
                    (added + at, None, late.map(|late| added + late))
                })
                .collect();
            assert_eq!(fires, logged, "{case}: the log");
            assert_eq!(next_utc(&w), None, "{case}: a fired-out watch has no next");
        }
        assert!(instant(et_wall(25, 0), None).is_err());
        assert!(
            spec(&json!({"fire": {"kind": "et_wall", "hour": 9, "minute": 0}, "calendar": "lse"}))
                .is_err()
        );
    }

    #[test]
    fn an_old_desk_row_loads_as_an_alert() {
        let row = json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "above", "price": 100.0,
            "session": "regular", "added_utc": 0, "fired": {"at_utc": 1, "price": 101.0}});
        let w: Watch = serde_json::from_value(row).expect("decodes");
        assert_eq!(w.trigger, level("equity:AAPL", When::Above, 100.0));
        assert_eq!(
            (w.state, w.alert.clone()),
            (State::Triggered, Alert::default())
        );
        assert_eq!(
            w.fires,
            [Fired {
                at_utc: 1,
                price: Some(101.0),
                read: false,
                muted: false,
                logged_utc: None,
            }]
        );
        let unfired = json!({"id": Uuid::nil(), "fire": {"kind": "et_wall", "hour": 9, "minute": 35},
            "calendar": "us-equities", "added_utc": 0, "fired": null});
        let w: Watch = serde_json::from_value(unfired).expect("decodes");
        assert!(matches!(w.trigger, Trigger::Instant { .. }));
        assert_eq!((w.state, w.fires.len()), (State::Active, 0));
        let agentless = json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "above", "price": 100.0,
            "session": "regular", "notify": {"toast": true, "sound": true, "sound_secs": 0, "schedule": "24/7"},
            "added_utc": 0});
        let w: Watch = serde_json::from_value(agentless).expect("decodes");
        assert!(!w.alert.notify.agent, "a row that names no agent");
        let partial = json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "above", "price": 100.0,
            "session": "regular", "notify": {"toast": false, "sound": true}, "added_utc": 0});
        let w: Watch = serde_json::from_value(partial).expect("decodes");
        let notify = &w.alert.notify;
        assert_eq!(
            notify.schedule,
            Schedule::Named(Hours::Always),
            "a notify that names no schedule is around the clock"
        );
        assert_eq!(
            serde_json::to_value(&notify.schedule).expect("encodes"),
            json!("24/7")
        );
    }

    /// A row reads back as it was written, says its condition, and an edit
    /// that names nothing keeps its notify.
    #[test]
    fn a_row_round_trips() {
        let scheduled = |schedule: Value| {
            json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "above", "price": 100.0,
                "session": "regular", "trigger": "once", "expires_utc": null, "message": "", "name": null,
                "notify": {"toast": true, "sound": true, "sound_secs": 5, "schedule": schedule},
                "added_utc": 0, "state": "active", "fires": [{"at_utc": 1, "price": 101.0, "read": false, "muted": true}]})
        };
        for (row, message) in [
            (
                json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "outside_channel", "price": 100.0,
                    "upper": 110.0, "session": "extended", "trigger": "every", "expires_utc": 9, "message": "m", "name": "n",
                    "notify": {"toast": false, "sound": true, "sound_secs": 0, "schedule": "24/7"},
                    "added_utc": 0, "state": "paused",
                    "fires": [{"at_utc": 1, "price": 101.0, "read": true}]}),
                "m",
            ),
            (
                json!({"id": Uuid::nil(), "symbol": "equity:SPY", "when": "moving_down_pct", "value": 1.5,
                    "bars": 3, "interval": "D", "and": [{"when": "inside_channel", "price": 100.0, "upper": 110.0}],
                    "session": "regular", "trigger": "once", "expires_utc": null, "message": "", "name": null,
                    "notify": {"toast": true, "sound": true, "sound_secs": 0, "schedule": "24/7"},
                    "added_utc": 0, "state": "active", "fires": []}),
                "SPY, 1D Moving Down 1.5% in 3 bars and Inside Channel (Upper Bound: 110.00, Lower Bound: 100.00)",
            ),
            (scheduled(json!("weekdays")), "AAPL Greater Than 100.00"),
            (
                scheduled(json!({"days": ["mo", "fr"], "from": "09:00", "to": "18:00"})),
                "AAPL Greater Than 100.00",
            ),
        ] {
            let w: Watch = serde_json::from_value(row.clone()).expect("decodes");
            assert_eq!(serde_json::to_value(&w).expect("encodes"), row);
            assert_eq!(w.message(), message);
            assert_eq!(
                matches!(
                    w.trigger,
                    Trigger::Level {
                        condition: Condition::Move { bars: 3, .. },
                        ..
                    }
                ),
                row["bars"] == 3,
                "{row}"
            );
            let mut again = w.clone();
            edit(&mut again, &Map::new(), 0).expect("an edit takes the row back");
            assert_eq!(again.alert.notify, w.alert.notify, "{row}");
        }
    }

    #[test]
    fn fires_are_read_by_watch_or_one_by_one_and_the_log_clears() {
        let old = json!({"id": Uuid::nil(), "symbol": "equity:AAPL", "when": "above", "price": 100.0,
            "session": "regular", "added_utc": 0, "state": "active", "fires": [{"at_utc": 1, "price": 101.0}]});
        let w: Watch = serde_json::from_value(old).expect("a fire written before `read` loads");
        assert!(!w.fires[0].read, "unread");
        let mut every = watch(When::Above, 100.0);
        every.alert.repeat = Repeat::Every;
        let mut held = vec![every, watch(When::Below, 50.0)];
        for at in [100, 200] {
            trip_(&mut held[0], 101.0, at).expect("fires");
        }
        trip_(&mut held[1], 49.0, 300).expect("fires");
        let unread = |held: &[Watch]| {
            held.iter()
                .flat_map(|w| &w.fires)
                .filter(|f| !f.read)
                .count()
        };
        assert_eq!(unread(&held), 3);
        let first = [held[0].id];
        mark_read(&mut held, Some(&first), Some(200)).expect("one fire");
        assert_eq!(
            (held[0].fires[0].read, held[0].fires[1].read),
            (false, true)
        );
        assert!(
            mark_read(&mut held, Some(&[Uuid::nil()]), None).is_err(),
            "an unknown id"
        );
        mark_read(&mut held, Some(&first), None).expect("a watch's fires");
        assert_eq!(unread(&held), 1);
        mark_read(&mut held, None, None).expect("every fire");
        assert_eq!(unread(&held), 0);
        held[1].state = State::Paused;
        clear_log(&mut held);
        assert!(held.iter().all(|w| w.fires.is_empty()));
        assert_eq!(
            (held[0].state, held[1].state),
            (State::Active, State::Paused),
            "states stay"
        );
    }

    /// A schedule is open on its days and hours, read in the display zone. A
    /// watch still fires while it is closed: the log keeps that fire, muted.
    #[test]
    fn a_fire_outside_its_schedules_days_and_hours_logs_muted() {
        let utc = jiff::tz::TimeZone::UTC;
        let new_york = jiff::tz::TimeZone::get("America/New_York").expect("zone");
        let london = jiff::tz::TimeZone::get("Europe/London").expect("zone");
        // 2026-10-14 is a Wednesday; 2026-10-17 a Saturday.
        let wed = |h: i64, m: i64| 1_791_936_000 + h * 3600 + m * 60;
        let sat = |h: i64, m: i64| wed(h, m) + 3 * 86_400;
        let custom = |days: &[&str], from: &str, to: &str| -> Schedule {
            serde_json::from_value(json!({"days": days, "from": from, "to": to})).expect("decodes")
        };
        let always = Schedule::Named(Hours::Always);
        let weekdays = Schedule::Named(Hours::Weekdays);
        let working = Schedule::Named(Hours::Working);
        let night = custom(&["we"], "22:00", "02:00");
        let all_day = custom(&["we"], "00:00", "00:00");
        for (schedule, at, zone, told, why) in [
            (&always, sat(3, 0), &utc, true, "always"),
            (&weekdays, wed(23, 59), &utc, true, "a weekday"),
            (&weekdays, sat(12, 0), &utc, false, "a Saturday"),
            (&working, wed(9, 0), &utc, true, "from is inclusive"),
            (&working, wed(18, 0), &utc, false, "to is exclusive"),
            (&working, wed(8, 59), &utc, false, "a minute early"),
            (&night, wed(23, 0), &utc, true, "Wednesday's night"),
            (&night, wed(25, 0), &utc, true, "past midnight, Wednesday's"),
            (
                &night,
                wed(1, 0),
                &utc,
                false,
                "Tuesday's night is not picked",
            ),
            (&all_day, wed(13, 0), &utc, true, "midnight to midnight"),
            (
                &working,
                wed(13, 0) - 6 * 3600,
                &new_york,
                false,
                "03:00 ET",
            ),
            (&working, wed(12, 30), &new_york, false, "08:30 ET"),
            (&working, wed(12, 30), &london, true, "13:30 in London"),
        ] {
            assert_eq!(open(schedule, at, zone), told, "{why}");
            let mut w = watch(When::Above, 100.0);
            w.alert.notify.schedule = schedule.clone();
            let fired = trip(&mut w, 101.0, &[], at, zone).expect("it still fires");
            assert_eq!(fired.muted, !told, "{why}: muted while closed");
        }

        let mut w = watch(When::Above, 100.0);
        w.alert.repeat = Repeat::Every;
        // Monday's first minute alone: a Wednesday noon is outside it in every zone.
        w.alert.notify.schedule = custom(&["mo"], "00:00", "00:01");
        let fired = trip_(&mut w, 101.0, wed(12, 0)).expect("it still fires");
        assert!(fired.muted, "muted by schedule");
        assert_eq!(w.fires, [fired], "and the log keeps it");
        assert_eq!(
            serde_json::to_value(&w.fires[0]).expect("encodes")["muted"],
            json!(true)
        );
        w.alert.notify.schedule = Schedule::default();
        let told = trip_(&mut w, 101.0, wed(12, 0) + 60).expect("fires");
        assert!(!told.muted);
        assert!(
            serde_json::to_value(told)
                .expect("encodes")
                .get("muted")
                .is_none(),
            "a told fire carries no muted"
        );
    }

    /// A notify changes only what it names: an add's rest is the default, which
    /// sounds and starts no agent, and an edit's rest is the row's own.
    #[test]
    fn a_partial_notify_changes_only_what_it_names() {
        let default = Notify {
            toast: true,
            sound: true,
            sound_secs: 0,
            schedule: Schedule::default(),
            agent: false,
        };
        let mut body = json!({"symbol": "equity:SPY", "when": "crosses", "price": 778.1});
        let (_, alert) = adding(&body, 10).expect("takes");
        assert_eq!(alert.notify, default, "an add with no notify");
        body["notify"] = json!({"agent": true});
        let (_, alert) = adding(&body, 10).expect("takes");
        assert_eq!(
            alert.notify,
            Notify {
                agent: true,
                ..default
            },
            "the agent alone: the rest default"
        );

        let mut w = watch(When::Above, 100.0);
        w.alert.notify.sound = true;
        w.alert.notify.sound_secs = 10;
        w.alert.notify.agent = true;
        for (patch, want) in [
            (json!({"notify": {"toast": false}}), (false, true, 10, true)),
            (json!({"message": "look"}), (false, true, 10, true)),
            (
                json!({"notify": {"agent": false}}),
                (false, true, 10, false),
            ),
        ] {
            let changes = spec(&patch).expect("an edit");
            super::edit(&mut w, &changes, 0).expect("takes");
            let notify = &w.alert.notify;
            assert_eq!(
                (notify.toast, notify.sound, notify.sound_secs, notify.agent),
                want,
                "an edit of {patch}"
            );
        }
    }

    mod drawings {
        use super::*;
        use std::collections::HashMap;
        use taji_chart_objects::{
            AnnotationScope, AnnotationStyle, ChartObjectSource, DeskId, DrawingV1, LineStyle,
            ObjectId, ObjectOwner, VerticalV1,
        };

        fn item(text: &str) -> Subject {
            text.parse().expect("an item")
        }

        /// 14:30 UTC (09:30 ET) on a day of 2024.
        fn open(month: i8, day: i8) -> i64 {
            jiff::civil::date(2024, month, day)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .expect("a date")
                .timestamp()
                .as_second()
                + 14 * 3600
                + 1800
        }

        fn tp(time: i64, price: f64) -> Anchor {
            Anchor::TimePrice {
                time: time as f64,
                price,
            }
        }

        fn drawn(primitive: AnnotationPrimitive) -> Annotation {
            Annotation::from_primitive(
                primitive,
                None,
                AnnotationStyle {
                    color: 0xFF_FF_FF_FF,
                    width: 1.0,
                    line_style: LineStyle::Solid,
                    opacity: 1.0,
                    text: None,
                },
                AnnotationScope::Desk,
                ChartObjectSource {
                    owner: ObjectOwner::User,
                    desk_id: DeskId::new(),
                    model: None,
                    turn_id: None,
                },
            )
        }

        fn line(a: Anchor, b: Anchor, left: bool, right: bool) -> Annotation {
            drawn(AnnotationPrimitive::Trendline(
                taji_chart_objects::TrendlineV1 {
                    a,
                    b,
                    extend_left: left,
                    extend_right: right,
                },
            ))
        }

        fn flat(price: f64) -> Annotation {
            drawn(AnnotationPrimitive::Horizontal(
                taji_chart_objects::HorizontalV1 {
                    anchor: Anchor::PriceOnly { price },
                },
            ))
        }

        fn tool(tool: DrawingTool, points: Vec<Anchor>) -> Annotation {
            drawn(AnnotationPrimitive::Drawing(DrawingV1 {
                tool,
                points,
                levels: Vec::new(),
            }))
        }

        fn spy(annotations: &[&Annotation]) -> Sets {
            let mut set = AnnotationSet::new(item("equity:SPY"));
            for one in annotations {
                set.state.add(Box::new((*one).clone())).expect("added");
            }
            HashMap::from([(item("equity:SPY"), set)])
        }

        /// A watch on `drawing` as the wire adds it: parsed, the interval
        /// given, bound on a default-session chart of its interval.
        fn on(drawing: &Annotation, body: Value, sets: &Sets, now: i64) -> Result<Watch, String> {
            on_in(drawing, body, sets, now, None)
        }

        /// [`on`] on a chart whose pane picked `pick`.
        fn on_in(
            drawing: &Annotation,
            body: Value,
            sets: &Sets,
            now: i64,
            pick: Option<EquitySession>,
        ) -> Result<Watch, String> {
            let mut body = body;
            body["drawing"] = json!(drawing.id.0);
            let named = !body["session"].is_null();
            let tf = body["interval"]
                .as_str()
                .and_then(Timeframe::from_word)
                .unwrap_or(Timeframe::Daily);
            let (mut trigger, alert) = adding(&holder(body, sets), now)?;
            chart_interval(&mut trigger, Timeframe::Daily);
            bind(
                &mut trigger,
                &alert,
                sets,
                true,
                now,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
                chart_session(&item("equity:SPY"), tf, pick, None),
                named,
            )?;
            Ok(new(trigger, alert, now))
        }

        /// Moves `id`'s annotation in `sets` as a drag or a settings edit does.
        fn change(sets: &mut Sets, id: ObjectId, edit: impl FnOnce(&mut Annotation)) {
            sets.get_mut(&item("equity:SPY"))
                .expect("a set")
                .state
                .mutate(id, |one| {
                    edit(
                        one.as_any_mut()
                            .downcast_mut::<Annotation>()
                            .expect("an annotation"),
                    );
                })
                .expect("changed");
        }

        /// Thu Feb 29, Fri Mar 1, Mon Mar 4 closed; Tue Mar 5 forming: the
        /// weekend is no bar.
        fn days() -> Vec<i64> {
            vec![open(2, 29), open(3, 1), open(3, 4), open(3, 5)]
        }

        /// The level with the last of `opens` the bar now.
        fn level(watch: &mut Watch, sets: &Sets, opens: &[i64]) -> Result<Level, Unready> {
            let at = (opens.len() - 1) as f64;
            match relevel(watch, sets, Some(Ok((opens, at))), true, FRI_1030) {
                None => Ok(watch.level.expect("a level")),
                Some(why) => Err(why),
            }
        }

        /// A drawing's line is in its chart's bar-index space: an alert on it
        /// binds on that chart's session, named or not, and refuses another.
        #[test]
        fn a_drawing_reads_its_charts_session() {
            let regular = Some(EquitySession::Regular);
            assert_eq!(
                chart_session(&item("equity:SPY"), Timeframe::FiveMinute, regular, None),
                BarSession::Regular
            );
            let trend = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), false, true);
            let flat = flat(100.0);
            let sets = spy(&[&trend, &flat]);
            let refused: Result<BarSession, String> =
                Err("an alert on a drawing reads its chart's session".into());
            for (drawing, body, pick, want) in [
                (
                    &trend,
                    json!({"when": "crosses_up", "session": "extended"}),
                    None,
                    refused.clone(),
                ),
                (
                    &trend,
                    json!({"when": "crosses_up", "session": "regular"}),
                    None,
                    Ok(BarSession::Regular),
                ),
                (
                    &flat,
                    json!({"when": "crosses", "interval": "5m"}),
                    regular,
                    Ok(BarSession::Regular),
                ),
                (
                    &flat,
                    json!({"when": "crosses", "interval": "5m", "session": "regular"}),
                    regular,
                    Ok(BarSession::Regular),
                ),
                (
                    &flat,
                    json!({"when": "crosses", "interval": "5m", "session": "extended"}),
                    regular,
                    refused,
                ),
            ] {
                let case = format!("{body} on a pane that picked {pick:?}");
                let bound = on_in(drawing, body, &sets, FRI_1030, pick).map(|w| match w.trigger {
                    Trigger::Level { session, .. } => session,
                    Trigger::Instant { .. } => unreachable!("a level"),
                });
                assert_eq!(bound, want, "{case}");
            }
        }

        #[test]
        fn a_lines_level_runs_over_bar_indexes_and_past_an_end_only_where_it_extends() {
            // 100 at Thursday's bar, 101 at Friday's: a bar a dollar. Tuesday
            // is three bars on, five days on.
            let ray = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), false, true);
            let sets = spy(&[&ray]);
            let mut w = on(&ray, json!({"when": "crosses_up"}), &sets, FRI_1030).expect("binds");
            assert_eq!(
                level(&mut w, &sets, &days()),
                Ok(Level::Price(103.0)),
                "a ray across the weekend"
            );
            assert_eq!(w.message(), "SPY, 1D Crossing Up ray");
            assert_eq!(trip(&mut w, 102.0, &[], 1, &ny()), None, "seeds below");
            assert!(
                trip(&mut w, 103.5, &[], 2, &ny()).is_some(),
                "up through 103"
            );

            let anchors = (tp(open(3, 1), 101.0), tp(open(3, 4), 102.0));
            let extended = line(anchors.0, anchors.1, true, true);
            let trend = line(anchors.0, anchors.1, false, false);
            let sets = spy(&[&extended, &trend]);
            let mut ext = on(&extended, json!({"when": "above"}), &sets, FRI_1030).expect("binds");
            assert_eq!(
                level(
                    &mut ext,
                    &sets,
                    &[open(2, 28), open(2, 29), open(3, 1), open(3, 4), open(3, 5)]
                ),
                Ok(Level::Price(103.0)),
                "extended, past b"
            );
            assert_eq!(
                level(&mut ext, &sets, &[open(2, 28), open(2, 29), open(3, 1)]),
                Ok(Level::Price(101.0)),
                "extended, at a"
            );
            let mut seg = on(&trend, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            assert_eq!(seg.message(), "SPY, 1D Crossing trendline");
            assert_eq!(
                level(&mut seg, &sets, &[open(2, 29), open(3, 1), open(3, 4)]),
                Ok(Level::Price(102.0)),
                "a trend line at b"
            );
            assert_eq!(trip(&mut seg, 101.0, &[], 1, &ny()), None, "seeds below");
            assert_eq!(
                level(&mut seg, &sets, &days()),
                Err(Unready::Waiting(
                    "the forming bar is past the trendline's end".into()
                ))
            );
            assert_eq!(seg.level, None, "a trend line past b");
            assert_eq!(
                trip(&mut seg, 1e9, &[], 2, &ny()),
                None,
                "no level, no fire"
            );
        }

        /// A drawing window over `interval` with `bars` read whole at `at`.
        fn read_whole(interval: &str, bars: Bars, at: i64) -> Window {
            let mut window = Window::of(&Span {
                interval: interval.into(),
                drawn: true,
                session: EquitySession::Extended,
            });
            window.asked_full = true;
            window.take(Ok(bars), &crate::it("equity:SPY"), interval, at);
            window
        }

        /// The level off `window` at `now`, as the poll asks it.
        fn polled(w: &mut Watch, sets: &Sets, window: &Window, now: i64) -> Option<Unready> {
            let Trigger::Level {
                interval: Some(interval),
                ..
            } = &w.trigger
            else {
                panic!("an interval")
            };
            let space = window.space(&crate::it("equity:SPY"), &interval.clone(), now);
            relevel(
                w,
                sets,
                Some(space.as_ref().map(|(opens, at)| (opens.as_slice(), *at))),
                true,
                now,
            )
        }

        /// Twenty sessions of 5m bars, 78 a session, nights and weekends
        /// between them, read as the chart loads them; a line from 15
        /// sessions back to 10.
        #[test]
        fn a_line_is_read_over_the_charts_own_span_and_never_past_it() {
            let mut opens = Vec::new();
            let mut day = jiff::civil::date(2024, 2, 5);
            while opens.len() < 20 * 78 {
                if day.weekday().to_monday_zero_offset() < 5 {
                    let first = day
                        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                        .expect("a date")
                        .timestamp()
                        .as_second()
                        + 14 * 3600
                        + 1800;
                    opens.extend((0..78).map(|k| first + k * 300));
                }
                day = day.tomorrow().expect("a day");
            }
            let at = opens[opens.len() - 1] + 60;
            let window = read_whole("5m", opens.iter().map(|t| oc(*t, 1.0)).collect(), at);
            let (a, b) = (opens[5 * 78], opens[10 * 78]);
            let ray = line(tp(a, 100.0), tp(b, 110.0), false, true);
            let sets = spy(&[&ray]);
            let mut w = on_in(
                &ray,
                json!({"when": "crosses", "interval": "5m"}),
                &sets,
                FRI_1030,
                Some(EquitySession::Extended),
            )
            .expect("binds");
            // One window a symbol, interval and session.
            let Some((_, span)) = window_of(&w) else {
                panic!("a window")
            };
            assert_eq!((span.drawn, span.session), (true, EquitySession::Extended));
            // The last bar forms: it is the bar now, at index 20·78 − 1.
            let now = (opens.len() - 1) as f64;
            let want = 100.0 + 10.0 * (now - (5 * 78) as f64) / (5 * 78) as f64;
            assert_eq!(polled(&mut w, &sets, &window, at), None);
            assert_eq!(w.level, Some(Level::Price(want)));
            // 225 days on, the alert's horizon (32,000 extended-hours 5m bars,
            // ≈167 sessions) has passed the anchor.
            let mut later = window;
            later.asked_full = false;
            later.take(
                Ok(Vec::new()),
                &crate::it("equity:SPY"),
                "5m",
                at + 225 * 86_400,
            );
            assert_eq!(
                polled(&mut w, &sets, &later, at + 225 * 86_400),
                Some(Unready::Refused(
                    "the drawing's first anchor is older than a drawn alert reads (32000 bars of 5m, 365 days at most)"
                        .into()
                ))
            );
            assert_eq!(w.level, None);
        }

        /// A drawn alert's window keeps its own session's horizon, whatever
        /// session a new chart opens on.
        #[test]
        fn a_drawn_alerts_horizon_is_its_own_session() {
            let spy = crate::it("equity:SPY");
            let five = Timeframe::FiveMinute;
            for session in [
                EquitySession::Regular,
                EquitySession::Extended,
                EquitySession::H24,
            ] {
                let horizon = drawn_from(&spy, five, session, FRI_1030);
                let mut window = Window::of(&Span {
                    interval: "5m".into(),
                    drawn: true,
                    session,
                });
                assert_eq!(window.next_from(&spy, "5m", FRI_1030), Some(horizon));
                window.asked_full = true;
                window.take(
                    Ok(vec![oc(horizon - 300, 1.0), oc(horizon, 1.0)]),
                    &spy,
                    "5m",
                    FRI_1030,
                );
                let kept: Vec<i64> = window.closed.iter().map(|bar| bar.time).collect();
                assert_eq!(kept, [horizon], "{session:?}");
            }
        }

        #[test]
        fn the_bar_now_is_one_past_the_last_closed_and_reads_are_appended() {
            let start = FRI_1030 - 20;
            let window = read_whole("1m", minutes(start - 600, start), FRI_1030);
            // 10:30 forms: ten closed bars, the bar now at 10.
            assert_eq!(
                window
                    .space(&crate::it("equity:SPY"), "1m", FRI_1030)
                    .map(|(_, at)| at),
                Ok(10.0)
            );
            // A line a cent a bar from 100.00 at the first bar read.
            let ray = line(tp(start - 600, 100.0), tp(start - 540, 100.01), false, true);
            let sets = spy(&[&ray]);
            let mut w = on(
                &ray,
                json!({"when": "crosses_up", "interval": "1m"}),
                &sets,
                FRI_1030,
            )
            .expect("binds");
            assert_eq!(polled(&mut w, &sets, &window, FRI_1030), None);
            assert_eq!(
                trip(&mut w, 100.0, &[], FRI_1030, &ny()),
                None,
                "seeds below 100.10"
            );
            // 10:31 opened, no read yet: still judged at 10, the side kept.
            let mut window = window;
            assert_eq!(polled(&mut w, &sets, &window, FRI_1030 + 45), None);
            assert!(
                trip(&mut w, 100.5, &[], FRI_1030 + 45, &ny()).is_some(),
                "over the roll"
            );
            // The roll reads only past the last bar, and appends.
            assert!(window.due(&crate::it("equity:SPY"), "1m", FRI_1030 + 45));
            assert_eq!(
                window.next_from(&crate::it("equity:SPY"), "1m", FRI_1030 + 45),
                Some(start - 60 + 1)
            );
            window.reading(std::sync::mpsc::channel().1, FRI_1030 + 45);
            window.read = None; // asked, its answer taken by hand
            assert!(!window.asked_full, "an incremental read");
            window.take(
                Ok(minutes(start, start + 60)),
                &crate::it("equity:SPY"),
                "1m",
                FRI_1030 + 45,
            );
            assert_eq!(
                window
                    .space(&crate::it("equity:SPY"), "1m", FRI_1030 + 45)
                    .map(|(_, at)| at),
                Ok(11.0)
            );
            // 10:32:05: the 10:31 bar is owed; an empty answer is no miss to
            // back off on, it is asked again in five seconds.
            let owed = FRI_1030 + 105;
            assert!(window.due(&crate::it("equity:SPY"), "1m", owed));
            window.reading(std::sync::mpsc::channel().1, owed);
            window.read = None; // asked, its answer taken by hand
            window.take(Ok(Vec::new()), &crate::it("equity:SPY"), "1m", owed);
            assert!(!window.due(&crate::it("equity:SPY"), "1m", owed + 4));
            assert!(
                window.due(&crate::it("equity:SPY"), "1m", owed + 5),
                "every five seconds"
            );
            assert_eq!(
                window
                    .space(&crate::it("equity:SPY"), "1m", owed)
                    .map(|(_, at)| at),
                Ok(11.0)
            );
            // Two minutes past its close the bar is late: said, nothing judged.
            assert_eq!(
                window
                    .space(&crate::it("equity:SPY"), "1m", FRI_1030 + 40 + 181)
                    .map(|(_, at)| at),
                Err(Unready::Waiting("the 1m bar before now's is late".into()))
            );
            assert_eq!(
                polled(&mut w, &sets, &window, FRI_1030 + 40 + 181),
                Some(Unready::Waiting("the 1m bar before now's is late".into()))
            );
            assert!(w.last_side[0].is_some(), "the side kept");
        }

        #[test]
        fn intraday_bars_after_a_sleep_judge_nothing_until_a_read_lands() {
            let start = FRI_1030 - 20;
            let mut window = read_whole("1m", minutes(start - 600, start), FRI_1030);
            let ray = line(tp(start - 600, 100.0), tp(start - 540, 100.01), false, true);
            let sets = spy(&[&ray]);
            let mut w = on(
                &ray,
                json!({"when": "crosses", "interval": "1m"}),
                &sets,
                FRI_1030,
            )
            .expect("binds");
            assert_eq!(polled(&mut w, &sets, &window, FRI_1030), None);
            assert_eq!(
                trip(&mut w, 100.0, &[], FRI_1030, &ny()),
                None,
                "seeds below"
            );
            // Three hours asleep: the index read is 180 bars old.
            let woke = FRI_1030 + 3 * 3600;
            let slept = Unready::Waiting("the 1m bars were read more than two bars ago".into());
            assert_eq!(polled(&mut w, &sets, &window, woke), Some(slept));
            assert_eq!(
                trip(&mut w, 200.0, &[], woke, &ny()),
                None,
                "nothing judged"
            );
            assert_eq!(w.last_side[0], Some(false), "the side kept");
            // The catch-up read fails: still nothing judged, and why.
            window.take(
                Err("rate limited".into()),
                &crate::it("equity:SPY"),
                "1m",
                woke,
            );
            assert_eq!(
                window.space(&crate::it("equity:SPY"), "1m", woke + 30).map(|(_, at)| at),
                Err(Unready::Waiting(
                    "the 1m bars were read more than two bars ago; the last read failed: rate limited"
                        .into()
                ))
            );
            // Failing a whole bar is a refusal, which clears the side.
            assert_eq!(
                window
                    .space(&crate::it("equity:SPY"), "1m", woke + 60)
                    .map(|(_, at)| at),
                Err(Unready::Refused("no bars for 1m: rate limited".into()))
            );
            assert!(polled(&mut w, &sets, &window, woke + 60).is_some());
            assert_eq!(w.last_side[0], None);
        }

        /// A `24h` alert's bars are in session on a session day's night, so
        /// a stalled read says so; on a Saturday nothing is owed.
        #[test]
        fn a_24h_alert_waits_on_a_stalled_read_at_night_and_not_on_a_saturday() {
            // Tuesday 2026-10-13 22:00 ET; Saturday 2026-10-17 12:00 ET.
            for (now, stalled) in [(1_791_943_200, true), (1_792_252_800, false)] {
                let mut window = Window::of(&Span {
                    interval: "1m".into(),
                    drawn: true,
                    session: EquitySession::H24,
                });
                window.asked_full = true;
                let read = now - 600;
                window.take(
                    Ok(minutes(read - 3_600, read - 60)),
                    &crate::it("equity:SPY"),
                    "1m",
                    read,
                );
                let space = window.space(&crate::it("equity:SPY"), "1m", now);
                assert_eq!(
                    space.err(),
                    stalled.then(|| Unready::Waiting(
                        "the 1m bars were read more than two bars ago".into()
                    )),
                    "{now}"
                );
            }
        }

        /// A line gone or moved seeds its alert's side again, firing nothing:
        /// its chart drawn as bricks and back, or the line dragged across the
        /// price. The next crossing fires.
        #[test]
        fn a_line_back_from_bricks_or_dragged_re_seeds_rather_than_fires() {
            let line = flat(100.0);
            let mut sets = spy(&[&line]);
            let mut w = on(&line, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            assert_eq!(relevel(&mut w, &sets, None, true, FRI_1030), None);
            assert_eq!(trip(&mut w, 99.0, &[], 1, &ny()), None, "seeds below");
            assert_eq!(
                relevel(&mut w, &sets, None, false, FRI_1030),
                Some(Unready::Refused(
                    "an alert on a drawing needs a time-based chart".into()
                ))
            );
            assert_eq!(
                trip(&mut w, 101.0, &[], 2, &ny()),
                None,
                "never fires on bricks"
            );
            assert_eq!(relevel(&mut w, &sets, None, true, FRI_1030), None);
            assert_eq!(
                trip(&mut w, 101.0, &[], 3, &ny()),
                None,
                "back: re-seeded, not fired"
            );
            assert!(
                trip(&mut w, 99.0, &[], 4, &ny()).is_some(),
                "then a crossing"
            );

            let mut w = on(&line, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            relevel(&mut w, &sets, None, true, FRI_1030);
            assert_eq!(trip(&mut w, 101.0, &[], 1, &ny()), None, "seeds above");
            change(&mut sets, line.id, |one| {
                one.set_anchors(&taji_chart_objects::AnnotationAnchors::Horizontal {
                    anchor: Anchor::PriceOnly { price: 102.0 },
                });
            });
            relevel(&mut w, &sets, None, true, FRI_1030);
            assert_eq!(
                trip(&mut w, 101.0, &[], 2, &ny()),
                None,
                "dragged over the price"
            );
            relevel(&mut w, &sets, None, true, FRI_1030);
            assert!(
                trip(&mut w, 102.5, &[], 3, &ny()).is_some(),
                "the price crosses it"
            );
        }

        #[test]
        fn daily_bars_after_a_long_sleep_judge_nothing_but_keep_the_side() {
            let days: Bars = (0..30).map(|d| oc(open(2, 1) + d * 86_400, 1.0)).collect();
            let at = days[29].time + 86_400 - 600;
            let window = read_whole("D", days.clone(), at);
            let flat = line(tp(days[0].time, 100.0), tp(days[1].time, 100.0), true, true);
            let sets = spy(&[&flat]);
            let mut w = on(&flat, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            assert_eq!(polled(&mut w, &sets, &window, at), None);
            assert_eq!(trip(&mut w, 99.0, &[], at, &ny()), None, "seeds below");
            let slept = at + 3 * 86_400;
            assert_eq!(
                polled(&mut w, &sets, &window, slept),
                Some(Unready::Waiting(
                    "the D bars were read more than two bars ago".into()
                ))
            );
            assert_eq!(
                trip(&mut w, 101.0, &[], slept, &ny()),
                None,
                "nothing judged"
            );
            assert_eq!(w.last_side[0], Some(false), "the side kept");
            let mut window = window;
            // A day on, the whole span is read again.
            window.reading(std::sync::mpsc::channel().1, slept);
            window.read = None; // asked, its answer taken by hand
            assert!(window.asked_full);
            window.take(Ok(days), &crate::it("equity:SPY"), "D", slept);
            assert_eq!(polled(&mut w, &sets, &window, slept), None);
            assert!(
                trip(&mut w, 101.0, &[], slept, &ny()).is_some(),
                "up through it"
            );
        }

        #[test]
        fn an_edited_line_is_re_levelled_and_re_named_on_the_next_poll() {
            let trend = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), false, false);
            let mut sets = spy(&[&trend]);
            let mut w = on(&trend, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            change(&mut sets, trend.id, |one| {
                if let AnnotationPrimitive::Trendline(line) = &mut one.primitive {
                    line.extend_right = true;
                }
            });
            assert_eq!(
                level(&mut w, &sets, &days()),
                Ok(Level::Price(103.0)),
                "extended"
            );
            assert_eq!(drawing_of(&w), Some((trend.id.0, Shape::Ray)));
            assert_eq!(w.message(), "SPY, 1D Crossing ray");

            let trend = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), true, true);
            let mut sets = spy(&[&trend]);
            let mut w = on(&trend, json!({"when": "crosses"}), &sets, FRI_1030).expect("binds");
            assert_eq!(
                level(&mut w, &sets, &days()),
                Ok(Level::Price(103.0)),
                "before the move"
            );
            change(&mut sets, trend.id, |one| {
                one.set_anchors(&taji_chart_objects::AnnotationAnchors::Trendline {
                    a: tp(open(2, 29), 200.0),
                    b: tp(open(3, 1), 199.0),
                });
            });
            assert_eq!(
                level(&mut w, &sets, &days()),
                Ok(Level::Price(197.0)),
                "moved"
            );
            assert_eq!(
                drawing_of(&w),
                Some((trend.id.0, Shape::ExtendedLine)),
                "only the id is kept"
            );
        }

        #[test]
        fn a_channel_fires_on_entering_its_bounds_at_the_bar_now() {
            // The base line 100 → 104 over four bars, its parallel 10 above.
            let opens = days();
            let next = opens[3] + 86_400;
            let channel = tool(
                DrawingTool::ParallelChannel,
                vec![tp(opens[0], 100.0), tp(next, 104.0), tp(opens[0], 110.0)],
            );
            let sets = spy(&[&channel]);
            assert_eq!(
                on(&channel, json!({"when": "crosses"}), &sets, FRI_1030).map(|_| ()),
                Err("a parallel channel takes entering_channel, exiting_channel, inside_channel, outside_channel".into())
            );
            let mut w = on(
                &channel,
                json!({"when": "entering_channel"}),
                &sets,
                FRI_1030,
            )
            .expect("binds");
            assert_eq!(
                level(&mut w, &sets, &opens),
                Ok(Level::Band {
                    upper: 113.0,
                    lower: 103.0
                })
            );
            assert_eq!(
                w.message(),
                "SPY, 1D Entering Channel (Upper Bound: parallel channel, Lower Bound: parallel channel)"
            );
            assert_eq!(trip(&mut w, 114.0, &[], 1, &ny()), None, "seeds outside");
            assert!(
                trip(&mut w, 112.0, &[], 2, &ny()).is_some(),
                "in from above"
            );
        }

        #[test]
        fn a_rectangle_fires_on_exiting_within_its_time_span() {
            // 10:00 to 11:00 ET on Friday, 100 to 110; one-minute bars.
            let (from, to) = (FRI_1030 - 1820, FRI_1030 + 1780);
            let rect = drawn(AnnotationPrimitive::Rectangle(
                taji_chart_objects::RectangleV1 {
                    a: tp(to, 110.0),
                    b: tp(from, 100.0),
                },
            ));
            let sets = spy(&[&rect]);
            let body = json!({"when": "exiting_channel", "interval": "1m"});
            let mut w = on(&rect, body.clone(), &sets, FRI_1030).expect("binds");
            assert_eq!(w.message(), "SPY, 1m Exiting rectangle");
            assert_eq!(
                relevel(&mut w, &sets, None, true, FRI_1030),
                None,
                "no bars read"
            );
            assert_eq!(
                w.level,
                Some(Level::Band {
                    upper: 110.0,
                    lower: 100.0
                })
            );
            assert_eq!(trip(&mut w, 105.0, &[], 1, &ny()), None, "seeds inside");
            assert!(
                trip(&mut w, 99.0, &[], 2, &ny()).is_some(),
                "out through the floor"
            );
            let mut late = on(&rect, body, &sets, FRI_1030).expect("binds");
            assert_eq!(
                relevel(&mut late, &sets, None, true, to + 120),
                Some(Unready::Waiting(
                    "the forming bar is outside the rectangle's span".into()
                ))
            );
            let below = on(
                &rect,
                json!({"when": "below", "interval": "1m"}),
                &sets,
                FRI_1030,
            )
            .expect("a rectangle takes less than");
            assert_eq!(below.message(), "SPY, 1m Less Than rectangle");
        }

        #[test]
        fn a_vertical_line_fires_once_its_bar_opens_and_never_late() {
            // 10:32:00 ET; now is 10:30:20.
            let at = FRI_1030 - 20 + 120;
            let vertical = drawn(AnnotationPrimitive::Vertical(VerticalV1 {
                anchor: Anchor::TimeOnly { time: at as f64 },
            }));
            let sets = spy(&[&vertical]);
            let body = json!({"when": "crosses", "interval": "1m"});
            assert_eq!(
                on(
                    &vertical,
                    json!({"when": "crosses", "interval": "1m", "trigger": "every"}),
                    &sets,
                    FRI_1030
                )
                .map(|_| ()),
                Err("a vertical line fires once".into())
            );
            assert_eq!(
                on(
                    &vertical,
                    json!({"when": "above", "interval": "1m"}),
                    &sets,
                    FRI_1030
                )
                .map(|_| ()),
                Err("a vertical line takes crosses".into())
            );
            assert_eq!(
                on(&vertical, body.clone(), &sets, at + 5).map(|_| ()),
                Err("the vertical line's bar has opened".into())
            );
            let w = on(&vertical, body, &sets, FRI_1030).expect("binds");
            assert_eq!(w.message(), "SPY, 1m Crossing vertical line");
            // A clone is bound as an add is.
            assert_eq!(
                clone(
                    std::slice::from_ref(&w),
                    &[w.id],
                    &sets,
                    true,
                    at + 5,
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new()
                )
                .map(|_| ()),
                Err("the vertical line's bar has opened".into())
            );
            let mut live = w.clone();
            relevel(&mut live, &sets, None, true, at - 1);
            assert_eq!(
                trip(&mut live, 100.0, &[], at - 1, &ny()),
                None,
                "10:31 forming"
            );
            relevel(&mut live, &sets, None, true, at + 5);
            assert!(
                trip(&mut live, 100.0, &[], at + 5, &ny()).is_some(),
                "10:32 opened"
            );
            assert_eq!(live.state, State::Triggered);
            // Past its time with no side to cross from: before this process,
            // missed; after it (dragged or undone into the past), past. Either stops.
            let mut missed = w.clone();
            assert_eq!(
                relevel(&mut missed, &sets, None, true, at + 3600),
                Some(Unready::Waiting(
                    "its time passed while Taji was closed".into()
                ))
            );
            assert_eq!(missed.state, State::Expired);
            assert_eq!(trip(&mut missed, 100.0, &[], at + 3600, &ny()), None);
            let mut past = w;
            assert_eq!(
                level_of(&mut past, &sets, None, at + 3600, at - 7200),
                Some(Unready::Waiting("its time is past".into()))
            );
            assert_eq!(past.state, State::Expired);
        }

        #[test]
        fn a_deleted_drawing_outlives_an_undo_then_goes() {
            let line = flat(100.0);
            let mut sets = spy(&[&line]);
            let mut w = on(
                &line,
                json!({"when": "below", "symbol": "equity:spy"}),
                &sets,
                FRI_1030,
            )
            .expect("binds");
            assert_eq!(w.message(), "SPY, 1D Less Than horizontal line");
            assert_eq!(relevel(&mut w, &sets, None, true, FRI_1030), None);
            assert_eq!(w.level, Some(Level::Price(100.0)));
            let mut held = vec![w.clone(), watch(When::Above, 1.0)];
            let (t, none) = (1_000, std::collections::BTreeSet::new());
            assert!(
                !drop_orphans(&mut held, &sets, &none, t),
                "the drawing stands"
            );
            let set = sets.get_mut(&item("equity:SPY")).expect("a set");
            let kept = set.state.remove(line.id).expect("deleted");
            assert_eq!(
                relevel(&mut held[0], &sets, None, true, FRI_1030),
                Some(Unready::Refused("drawing removed".into()))
            );
            assert_eq!(trip(&mut held[0], 50.0, &[], 2, &ny()), None, "never fires");
            assert!(!drop_orphans(&mut held, &sets, &none, t));
            assert!(!drop_orphans(&mut held, &sets, &none, t + ORPHAN_SECS - 1));
            // ⌘Z: the drawing back under its id, the alert live again.
            sets.get_mut(&item("equity:SPY"))
                .expect("a set")
                .state
                .add(kept)
                .expect("back");
            assert!(!drop_orphans(&mut held, &sets, &none, t + ORPHAN_SECS));
            assert_eq!(held[0].missing_since, None);
            assert_eq!(relevel(&mut held[0], &sets, None, true, FRI_1030), None);
            // Deleted again and gone for five minutes: dropped.
            sets.get_mut(&item("equity:SPY"))
                .expect("a set")
                .state
                .remove(line.id);
            let t = t + 2 * ORPHAN_SECS;
            assert!(!drop_orphans(&mut held, &sets, &none, t));
            assert!(drop_orphans(&mut held, &sets, &none, t + ORPHAN_SECS));
            assert_eq!(held.len(), 1, "the price alert stays");
            assert!(drawing_of(&held[0]).is_none());
        }

        #[test]
        fn a_drawing_binds_to_its_symbol_and_kind_on_a_time_based_chart_or_is_refused() {
            let ray = tool(DrawingTool::HorizontalRay, vec![tp(open(3, 1), 50.0)]);
            let arrow = tool(
                DrawingTool::Arrow,
                vec![tp(open(3, 1), 1.0), tp(open(3, 4), 2.0)],
            );
            let sets = spy(&[&ray, &arrow]);
            let w = on(&ray, json!({"when": "crosses_down"}), &sets, FRI_1030).expect("binds");
            assert!(matches!(&w.trigger, Trigger::Level { symbol, .. } if symbol.key() == "SPY"));
            assert_eq!(w.message(), "SPY, 1D Crossing Down horizontal ray");
            assert_eq!(
                on(
                    &ray,
                    json!({"when": "crosses", "symbol": "equity:AAPL"}),
                    &sets,
                    FRI_1030
                )
                .map(|_| ()),
                Err(format!("no drawing {} on equity:AAPL", ray.id.0))
            );
            assert!(
                on(&arrow, json!({"when": "crosses"}), &sets, FRI_1030).is_err_and(|why| why
                    .starts_with(&format!("drawing {}, arrow, takes no alert", arrow.id.0)))
            );
            assert_eq!(
                adding(&json!({"symbol": "equity:SPY", "when": "above", "price": 1, "and": [{"when": "above", "drawing": ray.id.0}]}), 1).map(|_| ()),
                Err("and: a drawing is the first condition".into())
            );
            let flat = flat(100.0);
            assert_eq!(
                adding(
                    &json!({"symbol": "equity:SPY", "drawing": flat.id.0, "when": "crosses", "and": [{"when": "moving_up", "value": 1, "bars": 1}]}),
                    1
                )
                .map(|_| ()),
                Err("and: a drawing's alert takes a price condition beside it, not a move".into())
            );
            let unknown = ObjectId::new();
            assert_eq!(
                adding(
                    &holder(json!({"drawing": unknown.0, "when": "crosses"}), &sets),
                    1
                )
                .map(|_| ()),
                Err(format!("no drawing {}", unknown.0)),
                "no set holds it"
            );
            assert_eq!(
                bind(
                    &mut adding(
                        &json!({"symbol": "equity:SPY", "drawing": unknown.0, "when": "crosses"}),
                        1
                    )
                    .expect("parses")
                    .0,
                    &Alert::default(),
                    &sets,
                    true,
                    1,
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new(),
                    BarSession::Regular,
                    false,
                ),
                Err(format!("no drawing {} on equity:SPY", unknown.0))
            );
            let trend = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), false, true);
            let held = spy(&[&trend]);
            let (mut trigger, alert) = adding(
                &json!({"symbol": "equity:SPY", "drawing": trend.id.0, "when": "crosses"}),
                1,
            )
            .expect("parses");
            assert_eq!(
                bind(
                    &mut trigger,
                    &alert,
                    &held,
                    false,
                    1,
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new(),
                    BarSession::Regular,
                    false
                ),
                Err("an alert on a drawing needs a time-based chart".into()),
                "a brick chart"
            );
            // A horizontal ray holds from its bar on.
            let mut early = w.clone();
            assert_eq!(
                relevel(&mut early, &sets, None, true, open(2, 29) + 600),
                Some(Unready::Waiting(
                    "the forming bar is before the horizontal ray's start".into()
                ))
            );
            let mut later = w;
            assert_eq!(
                relevel(&mut later, &sets, None, true, open(3, 4) + 600),
                None
            );
            assert_eq!(later.level, Some(Level::Price(50.0)));
        }

        #[test]
        fn a_drawing_row_round_trips_and_only_drawing_null_makes_it_a_price() {
            let trend = line(tp(open(2, 29), 100.0), tp(open(3, 1), 101.0), false, false);
            let sets = spy(&[&trend]);
            let w = on(
                &trend,
                json!({"when": "crosses", "interval": "5m"}),
                &sets,
                FRI_1030,
            )
            .expect("binds");
            let row = serde_json::to_value(&w).expect("encodes");
            assert_eq!(
                (
                    row["drawing"].clone(),
                    row["shape"].clone(),
                    row["session"].clone()
                ),
                (json!(trend.id.0), json!("trend_line"), json!("regular"))
            );
            let back: Watch = serde_json::from_value(row).expect("decodes");
            assert_eq!(back.trigger, w.trigger);
            let mut edited = w.clone();
            let patch = json!({"when": "crosses_up"});
            edit(&mut edited, patch.as_object().expect("an object"), 1).expect("edits");
            assert!(matches!(drawing_of(&edited), Some((id, _)) if id == trend.id.0));
            let patch = json!({"when": "above", "price": 700});
            assert_eq!(
                edit(&mut edited, patch.as_object().expect("an object"), 1),
                Err("a drawing's alert takes drawing: null to become a price or a move".into())
            );
            let patch = json!({"when": "above", "price": 700, "drawing": null});
            edit(&mut edited, patch.as_object().expect("an object"), 1).expect("to a price");
            assert_eq!(drawing_of(&edited), None);
        }
    }

    fn quote(bid: i64, ask: i64) -> taji_brokerage::QuoteTick {
        taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: "AAPL".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some(bid.into()),
            ask_price: Some(ask.into()),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 0,
            delayed: Some(false),
            halted: None,
            session: None,
        }
    }

    fn trade(price: i64) -> taji_brokerage::TradeTick {
        taji_brokerage::TradeTick {
            symbol: "AAPL".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            price: price.into(),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: None,
            ts_init: 0,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    /// A trade's price, or a two-sided quote's mid, is a spot. Of several, a
    /// drain's newest trade is the spot, its quotes' mid only while the feed
    /// has taken no trade: a mid beside a last would fire a level between the two
    /// on a price that never traded. Robinhood re-sends the 16:00 close after an
    /// extended print: the older print, in the same drain or a later one, leaves
    /// the extended spot.
    #[test]
    fn the_spot_is_the_newest_trade_and_a_mid_only_before_any() {
        assert_eq!(spot_from(&Update::Quote(quote(99, 101))), Some(100.into()));
        assert_eq!(spot_from(&Update::Trade(trade(100))), Some(100.into()));
        assert_eq!(spot_from(&Update::Quote(quote(0, 101))), None, "no bid");
        assert_eq!(spot_from(&Update::Trade(trade(0))), None, "no price");

        // Every price in cents.
        let cents = |price: i64| rust_decimal::Decimal::new(price, 2);
        let quoted = |bid: i64, ask: i64| {
            TickEvent::Quote(taji_brokerage::QuoteTick {
                bid_price: Some(cents(bid)),
                ask_price: Some(cents(ask)),
                ..quote(0, 0)
            })
        };
        let print = |price: i64| taji_brokerage::TradeTick {
            price: cents(price),
            ..trade(0)
        };
        let traded = |price: i64| TickEvent::Trade(print(price));
        let at = |price: i64, secs: i64| {
            TickEvent::Trade(taji_brokerage::TradeTick {
                ts_event: Some(secs * 1_000_000_000),
                ..print(price)
            })
        };
        // 2026-09-15 16:00 and 18:16 ET.
        let (close, evening) = (1_789_502_400, 1_789_510_560);
        // Each drain and its spot; `anew`: no trade is remembered between them.
        for (case, anew, drains) in [
            (
                "a drain alone",
                true,
                vec![
                    (
                        vec![
                            quoted(10_000, 10_200),
                            traded(10_500),
                            quoted(11_000, 11_200),
                        ],
                        Some(10_500_i64),
                    ),
                    (vec![quoted(11_000, 11_200)], Some(11_100)),
                    (vec![traded(12_000)], Some(12_000)),
                ],
            ),
            (
                "a last of 100.01, then the same with a mid of 99.99 across a level of 100",
                true,
                vec![
                    (vec![traded(10_001)], Some(10_001)),
                    (vec![traded(10_001), quoted(9_998, 10_000)], Some(10_001)),
                ],
            ),
            (
                "quotes before and after the last",
                false,
                vec![
                    (vec![quoted(10_000, 10_200)], Some(10_100)),
                    (vec![traded(9_900)], Some(9_900)),
                    (vec![quoted(10_000, 10_400)], None),
                ],
            ),
            (
                "a re-sent close, and a tie to the later arrival",
                false,
                vec![
                    (vec![at(10_100, evening), at(10_000, close)], Some(10_100)),
                    (vec![at(10_000, close)], None),
                    (vec![at(10_200, evening)], Some(10_200)),
                ],
            ),
        ] {
            let (tx, mut ticks) = Feed::fed(
                DataProduct::Quotes,
                &crate::it("equity:AAPL"),
                EquitySession::H24,
                taji_alpaca::provider(),
            );
            let mut newest = i64::MIN;
            for (n, (events, spot)) in drains.into_iter().enumerate() {
                for event in events {
                    tx.send(event).expect("held");
                }
                if anew {
                    newest = i64::MIN;
                }
                assert_eq!(
                    latest_spot(&mut ticks, &mut newest),
                    Ok(spot.map(cents)),
                    "{case}: drain {n}"
                );
            }
            drop(tx);
            if anew {
                newest = i64::MIN;
            }
            assert!(
                latest_spot(&mut ticks, &mut newest).is_err(),
                "{case}: a closed upstream lapses"
            );
        }
    }

    /// A level's session is the one it names, regular, extended or 24h. Naming
    /// none, an add takes its chart's and an edit keeps the row's.
    #[test]
    fn a_levels_session_is_the_one_it_names_else_its_charts() {
        let held = |trigger: Trigger| match trigger {
            Trigger::Level { session, .. } => session,
            Trigger::Instant { .. } => unreachable!("a level"),
        };
        let session = |word: Value| {
            let body =
                json!({"symbol": "equity:SPY", "when": "above", "price": 1, "session": word});
            adding(&body, 0).map(|(trigger, _)| held(trigger))
        };
        assert_eq!(session(Value::Null), Ok(BarSession::Regular));
        assert_eq!(session(json!("regular")), Ok(BarSession::Regular));
        assert_eq!(session(json!("extended")), Ok(BarSession::Extended));
        assert_eq!(session(json!("24h")), Ok(BarSession::H24));
        for bad in [json!("overnight"), json!(1)] {
            assert!(session(bad.clone()).is_err(), "{bad}");
        }

        let mut price = json!({"symbol": "equity:SPY", "when": "above", "price": 1});
        for (named, chart, want) in [
            (None, BarSession::Extended, BarSession::Extended),
            (None, BarSession::Regular, BarSession::Regular),
            (Some("regular"), BarSession::Extended, BarSession::Regular),
        ] {
            if let Some(word) = named {
                price["session"] = json!(word);
            }
            let (mut trigger, alert) = adding(&price, 0).expect("parses");
            bind(
                &mut trigger,
                &alert,
                &Sets::new(),
                true,
                0,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
                chart,
                named.is_some(),
            )
            .expect("binds");
            assert_eq!(held(trigger), want, "{named:?} on a chart in {chart:?}");
        }

        let mut w = new(level("equity:SPY", When::Above, 1.0), Alert::default(), 0);
        for (patch, why) in [
            (json!({"session": "extended"}), "an edit names it"),
            (json!({"price": 2}), "an edit keeps the row's session"),
        ] {
            edit(&mut w, patch.as_object().expect("an object"), 0).expect("edits");
            assert_eq!(held(w.trigger.clone()), BarSession::Extended, "{why}");
        }
    }

    /// A pane's pick, else the class's default; `24h` reads `24h`, pre and
    /// post extended; only an intraday equity's or future's chart has a
    /// session to pick.
    #[test]
    fn a_charts_session_is_its_panes_pick_on_an_intraday_equity() {
        let spy = crate::it("equity:SPY");
        let five = Timeframe::FiveMinute;
        assert_eq!(chart_session(&spy, five, None, None), BarSession::Regular);
        assert_eq!(
            chart_session(&spy, five, Some(EquitySession::Extended), None),
            BarSession::Extended,
            "an extended pane's intraday chart reads extended"
        );
        assert_eq!(
            chart_session(&spy, five, Some(EquitySession::H24), None),
            BarSession::H24
        );
        assert_eq!(
            chart_session(&spy, five, Some(EquitySession::Pre), None),
            BarSession::Extended
        );
        assert_eq!(
            chart_session(&spy, Timeframe::Daily, Some(EquitySession::Extended), None),
            BarSession::Regular
        );
        assert_eq!(
            chart_session(&crate::it("crypto:BTC/USD"), five, None, None),
            BarSession::Regular
        );
    }

    /// A move alert on a future's intraday pane naming no session reads the
    /// chart's, `extended`, its whole Globex tape: at 20:32 ET the 20:30 bar
    /// is forming, the closes through 20:25 are judged, and a move up fires.
    #[test]
    fn an_alert_on_a_futures_pane_reads_extended_and_judges_its_2030_bar() {
        let es = crate::it("future:ESZ26");
        let chart = chart_session(&es, Timeframe::FiveMinute, None, None);
        assert_eq!(chart, BarSession::Extended);
        let body = json!({"symbol": "future:ESZ26", "when": "moving_up", "value": 1, "bars": 1,
            "interval": "5m"});
        let (mut trigger, alert) = adding(&body, 0).expect("parses");
        bind(
            &mut trigger,
            &alert,
            &Sets::new(),
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            DeskId::new(),
            chart,
            false,
        )
        .expect("binds");
        let mut watch = new(trigger, alert, 0);
        let (_, span) = window_of(&watch).expect("a move has a window");
        let mut w = Window::of(&span);
        let bar = taji_trading::hub::fake::GLOBEX_GUARDS[0];
        let at = bar + 120;
        let bars: Bars = (bar - 1_800..=bar)
            .step_by(300)
            .map(|t| oc(t, t as f64))
            .collect();
        w.take(Ok(bars), &es, "5m", at);
        let closes = w.state(&es, "5m", at).expect("the 20:30 bar forms");
        assert_eq!(
            (closes.len(), closes.last()),
            (6, Some(&((bar - 300) as f64)))
        );
        let spot = (bar - 300) as f64;
        assert_eq!(trip(&mut watch, spot, &closes, at, &ny()), None, "seeds");
        assert!(trip(&mut watch, spot + 2.0, &closes, at, &ny()).is_some());
    }

    /// Two alerts on one symbol in two sessions are two watches, each on a
    /// feed asking its own session; a crypto's feed asks none. A move reads its
    /// bars in the alert's session.
    #[test]
    fn an_alert_reads_its_spot_and_its_bars_in_its_own_session() {
        let in_session = |symbol: &str, session: BarSession| match level(symbol, When::Above, 1.0) {
            Trigger::Level {
                symbol,
                condition,
                interval,
                and,
                ..
            } => Trigger::Level {
                symbol,
                condition,
                interval,
                and,
                session,
            },
            instant @ Trigger::Instant { .. } => instant,
        };
        let regular = in_session("equity:SPY", BarSession::Regular);
        let extended = in_session("equity:SPY", BarSession::Extended);
        let held = [new(regular.clone(), Alert::default(), 0)];
        assert!(!duplicate(&held, &extended));
        let (Some(a), Some(b)) = (feed_of(&regular), feed_of(&extended)) else {
            panic!("a level has a feed");
        };
        assert_eq!(a, (crate::it("equity:SPY"), EquitySession::Regular));
        assert_eq!(b, (crate::it("equity:SPY"), EquitySession::Extended));
        let session = |(item, session): (Subject, EquitySession)| ask(&item, session).session;
        assert_eq!(session(a), Some(EquitySession::Regular));
        assert_eq!(session(b), Some(EquitySession::Extended));
        let crypto = feed_of(&in_session("crypto:BTC/USD", BarSession::Extended)).expect("a feed");
        assert_eq!(session(crypto), Some(EquitySession::H24));

        for session in [BarSession::Regular, BarSession::Extended] {
            let mut trigger = adding(
                &json!({"symbol": "equity:SPY", "when": "moving_up", "value": 1, "bars": 1,
                    "interval": "5m"}),
                0,
            )
            .expect("parses")
            .0;
            if let Trigger::Level { session: held, .. } = &mut trigger {
                *held = session;
            }
            let watch = new(trigger, Alert::default(), 0);
            let (_, span) = window_of(&watch).expect("a move has a window");
            assert_eq!(span.session, hours(session), "a move's bars");
        }
    }

    mod indicators {
        use super::*;

        fn ind(name: &str, params: Value, plot: &str) -> Value {
            json!({"indicator": {"name": name, "params": params, "plot": plot}})
        }

        /// `n` daily bars, a wave on a slow rise.
        fn daily(n: usize) -> Bars {
            (0..n)
                .map(|i| {
                    let x = i as f64;
                    let close = 100.0 + 10.0 * (x / 7.0).sin() + 0.05 * x;
                    Bar {
                        time: 1_704_067_200 + i as i64 * 86_400,
                        open: close - 0.5,
                        high: close + 1.0,
                        low: close - 1.0,
                        close,
                        volume: 1000.0 + x,
                    }
                })
                .collect()
        }

        /// `bars` with `n` more, each `step` from the last close.
        fn then(mut bars: Bars, n: usize, step: f64) -> Bars {
            for _ in 0..n {
                let last = *bars.last().expect("a bar");
                let close = last.close + step;
                bars.push(Bar {
                    time: last.time + 86_400,
                    open: last.close,
                    high: close.max(last.close) + 0.5,
                    low: close.min(last.close) - 0.5,
                    close,
                    volume: 1000.0,
                });
            }
            bars
        }

        /// A watch as `add` binds it on a daily chart.
        fn watching(body: Value) -> Result<Watch, String> {
            let (mut trigger, alert) = adding(&body, 0)?;
            chart_interval(&mut trigger, Timeframe::Daily);
            bind(
                &mut trigger,
                &alert,
                &Sets::new(),
                true,
                0,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
                BarSession::Regular,
                false,
            )?;
            Ok(new(trigger, alert, 0))
        }

        /// The plot's stream over `bars` with no session columns, drawn: the
        /// reference a watch's value is held to.
        fn direct(name: &str, params: Value, plot: &str, bars: &[Bar]) -> Vec<f64> {
            let def = defs::resolve(name).expect("a built-in");
            let at = def
                .plots
                .iter()
                .position(|p| p.name == plot)
                .expect("the plot");
            let mut step = (def.make)(&params).expect("makes");
            let col: Vec<f64> = bars
                .iter()
                .map(|b| {
                    let bar = taji_indicators::stream::Bar {
                        time: b.time,
                        open: b.open,
                        high: b.high,
                        low: b.low,
                        close: b.close,
                        volume: b.volume,
                        ..taji_indicators::stream::Bar::default()
                    };
                    step.next(&bar, def.source.of(&bar));
                    step.commit();
                    step.outputs()[at]
                })
                .collect();
            defs::drawn(&col, (def.offsets)(&params).expect("offsets")[at])
        }

        /// A store and a chart no pass has run over.
        fn fresh() -> (crate::indicators::Store, taji_chart::ChartEngine) {
            (
                crate::indicators::Store::new(IndicatorHost::of(defs::DEFS)),
                taji_chart::ChartEngine::new(800.0, 600.0),
            )
        }

        /// The instance store after a pass over a live chart on `w`'s series
        /// holding `bars`, `w`'s slots set as the kernel sets an active one's.
        fn computed(w: &Watch, bars: &[Bar]) -> crate::indicators::Store {
            let (mut store, mut engine) = fresh();
            compute(&mut store, &mut engine, w, bars);
            store
        }

        /// [`computed`]'s pass, over a store and a chart kept between them.
        fn compute(
            store: &mut crate::indicators::Store,
            engine: &mut taji_chart::ChartEngine,
            w: &Watch,
            bars: &[Bar],
        ) {
            let active = Watch {
                state: State::Active,
                ..w.clone()
            };
            let watched = watched(DeskId::new(), std::slice::from_ref(&active));
            let series = watched.first().expect("a plot").series.clone();
            engine.set_data(
                bars.iter()
                    .map(|b| taji_types::OHLCV {
                        time: b.time,
                        open: d(b.open),
                        high: d(b.high),
                        low: d(b.low),
                        close: d(b.close),
                        volume: d(b.volume),
                        vwap: None,
                        ..taji_types::OHLCV::default()
                    })
                    .collect(),
            );
            store.set_watched(watched);
            let reload = crate::indicators::Event::Reload;
            store.event(&series, &reload, engine.bars(), false);
            let pane = crate::indicators::Pane {
                id: 1,
                series,
                engine,
                live: true,
            };
            store.pass(&[pane], &[], std::time::Instant::now());
        }

        /// One poll over closed `bars` at `spot`, the slots read off the store:
        /// what the row waits on, and the fire.
        fn poll(
            w: &mut Watch,
            bars: &[Bar],
            spot: f64,
            now: i64,
        ) -> (Option<Unready>, Option<Fired>) {
            let store = computed(w, bars);
            // Each poll's store is built afresh, not a reload the kernel's
            // store would see: the side alone is judged.
            w.reloads = None;
            polled_off(&store, w, spot, now)
        }

        /// [`poll`] off `store` as it stands.
        fn polled_off(
            store: &crate::indicators::Store,
            w: &mut Watch,
            spot: f64,
            now: i64,
        ) -> (Option<Unready>, Option<Fired>) {
            w.level = None;
            let plots = slots(store, w);
            let (why, closes) = replot(
                w,
                plots,
                Some(spot),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            (why, trip(w, spot, &closes, now, &ny()))
        }

        /// One poll over given rows of the source's plot, `forming` its last.
        fn poll_rows(
            w: &mut Watch,
            rows: &[f64],
            forming: bool,
            spot: f64,
            now: i64,
        ) -> (Option<Unready>, Option<Fired>) {
            w.level = None;
            let (why, closes) = replot(
                w,
                [Some(Ok((rows, forming))), None, None],
                Some(spot),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            (why, trip(w, spot, &closes, now, &ny()))
        }

        fn close(a: f64, b: f64) -> bool {
            (a - b).abs() <= 1e-9 * b.abs().max(1.0)
        }

        /// An alert reads its plot's value at the bar now, as its source or as
        /// its level, and fires on that and not on the price; the fire keeps the
        /// spot. Each row is one watch and its polls: the bars, the spot, the
        /// source's value, the level and whether it fires.
        #[test]
        fn an_alert_on_a_plot_judges_its_value_at_the_bar_now() {
            let last = |name: &str, params: &Value, plot: &str, bars: &[Bar]| {
                *direct(name, params.clone(), plot, bars).last().unwrap()
            };
            let (calm, hot) = (daily(300), then(daily(300), 20, 2.0));
            let (length, period) = (json!({"length": 14}), json!({"period": 20}));
            let (cool, heated) = (
                last("rsi", &length, "rsi", &calm),
                last("rsi", &length, "rsi", &hot),
            );
            assert!(cool < 70.0 && heated > 70.0, "{cool}, then {heated}");
            let ema = last("ema", &period, "ema", &calm);
            let macd = json!({"fast": 12, "slow": 26, "signal": 9});
            let risen = then(daily(300), 10, 2.0);
            let (line, signal) = (
                last("macd", &macd, "macd", &risen),
                last("macd", &macd, "signal", &risen),
            );
            assert!(line > signal, "a rise lifts the line over its signal");
            // Two sessions of 5m bars: day one at 100, day two at 200 and 210. A
            // session VWAP restarts: day two's is its own bars' alone.
            let open = |day: i8| {
                jiff::civil::date(2024, 3, day)
                    .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .expect("a date")
                    .timestamp()
                    .as_second()
                    + 14 * 3600
                    + 1800
            };
            let flat = |time: i64, price: f64, volume: f64| Bar {
                volume,
                ..oc(time, price)
            };
            let mut two_days: Bars = (0..78)
                .map(|k| flat(open(4) + k * 300, 100.0, 10.0))
                .collect();
            two_days.extend((0..6).map(|k| {
                let up = k % 2 == 1;
                flat(
                    open(5) + k * 300,
                    if up { 210.0 } else { 200.0 },
                    if up { 3.0 } else { 1.0 },
                )
            }));
            let second_day = (3.0 * (200.0 + 3.0 * 210.0)) / 12.0;
            for (body, message, polls) in [
                (
                    json!({"symbol": "equity:SPY", "when": "above", "of": ind("rsi", length, "rsi"), "price": 70}),
                    "rsi (14) Greater Than 70.00 on SPY, 1D",
                    vec![
                        (&calm, 101.0, cool, 70.0, false),
                        (&hot, 150.0, heated, 70.0, true),
                    ],
                ),
                (
                    json!({"symbol": "equity:SPY", "when": "crosses", "price": ind("ema", period, "ema")}),
                    "SPY, 1D Crossing ema (20)",
                    vec![
                        (&calm, ema - 1.0, ema - 1.0, ema, false),
                        (&calm, ema + 1.0, ema + 1.0, ema, true),
                    ],
                ),
                // No title: the catalog name and the params' values in key order, as the window's fallback reads them.
                (
                    json!({"symbol": "equity:SPY", "when": "above", "of": ind("macd", macd.clone(), "macd"),
                        "price": ind("macd", macd, "signal")}),
                    "macd (12, 9, 26) Greater Than macd (12, 9, 26) on SPY, 1D",
                    vec![(&risen, 100.0, line, signal, true)],
                ),
                (
                    json!({"symbol": "equity:SPY", "when": "crosses", "interval": "5m",
                        "price": ind("vwap", json!({"anchor": "session"}), "vwap")}),
                    "SPY, 5m Crossing vwap (session)",
                    vec![(&two_days, 190.0, 190.0, second_day, false)],
                ),
            ] {
                let mut w = watching(body.clone()).expect("binds");
                assert_eq!(w.message(), message);
                for (now, (bars, spot, of, level, fires)) in (1..).zip(polls) {
                    let (why, fired) = poll(&mut w, bars, spot, now);
                    assert_eq!(why, None, "{message} at {spot}");
                    let value = w.of_value.expect("a value");
                    assert!(close(value, of), "{message}: {value} against {of}");
                    match w.level {
                        Some(Level::Price(at)) => {
                            assert!(close(at, level), "{message}: {at} against {level}");
                        }
                        other => panic!("{message}: {other:?}"),
                    }
                    if body["of"].is_null() {
                        assert_eq!(value, spot, "a price source is the spot");
                    }
                    if body["price"].is_number() {
                        assert_eq!(w.level, Some(Level::Price(level)), "a number is itself");
                    }
                    assert_eq!(
                        fired.map(|f| f.price),
                        fires.then_some(Some(spot)),
                        "{message} at {spot}: the fire keeps the spot"
                    );
                }
            }
        }

        #[test]
        fn ema_9_crossing_up_ema_21_fires_at_the_bar_it_crosses() {
            let mut w = watching(json!({
                "symbol": "equity:SPY",
                "when": "crosses_up",
                "of": ind("ema", json!({"period": 9}), "ema"),
                "price": ind("ema", json!({"period": 21}), "ema"),
            }))
            .expect("binds");
            assert_eq!(w.message(), "ema (9) Crossing Up ema (21) on SPY, 1D");
            let bars = then(then(daily(200), 30, -1.0), 30, 1.5);
            let fast = direct("ema", json!({"period": 9}), "ema", &bars);
            let slow = direct("ema", json!({"period": 21}), "ema", &bars);
            let want = (201..bars.len())
                .find(|&i| fast[i - 1] < slow[i - 1] && fast[i] >= slow[i])
                .expect("a cross up");
            let fired: Vec<usize> = (200..bars.len())
                .filter(|&n| poll(&mut w, &bars[..=n], 100.0, n as i64 * 60).1.is_some())
                .collect();
            assert_eq!(fired.first(), Some(&want));
        }

        #[test]
        fn a_plots_moving_up_percent_reads_its_closed_values_back() {
            let mut w = watching(json!({
                "symbol": "equity:SPY",
                "when": "moving_up_pct",
                "of": ind("ema", json!({"period": 5}), "ema"),
                "value": 1,
                "bars": 3,
            }))
            .expect("binds");
            assert_eq!(w.message(), "ema (5) Moving Up 1% in 3 bars on SPY, 1D");
            let bars = then(daily(100), 6, 2.0);
            let ema = direct("ema", json!({"period": 5}), "ema", &bars);
            // The last row forms: the move is its value against the closed one 3 back.
            let (why, closes) = replot(
                &mut w,
                [Some(Ok((&ema, true))), None, None],
                Some(110.0),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            assert_eq!(why, None);
            assert_eq!(closes.len(), bars.len() - 1);
            let (now, back) = (ema[ema.len() - 1], ema[ema.len() - 4]);
            assert!(close(w.of_value.unwrap(), now));
            let fired = trip(&mut w, 110.0, &closes, 1, &ny());
            assert_eq!(fired.is_some(), now - back >= 0.01 * back);
            assert!(fired.is_some());
        }

        #[test]
        fn an_alert_waits_on_a_side_with_no_value_at_the_bar_now_and_shows_the_other() {
            let mut w = watching(json!({"symbol": "equity:SPY", "when": "above", "price": ind("rsi", json!({"length": 14}), "rsi")}))
                .expect("binds");
            let (why, fired) = poll(&mut w, &daily(5), 101.0, 1);
            assert_eq!(
                why,
                Some(Unready::Waiting(
                    "rsi (14) has no value at the bar now".into()
                ))
            );
            assert_eq!(
                (fired, w.of_value, w.level),
                (None, Some(101.0), None),
                "the spot shows, the plot waits"
            );

            // The lagging span is drawn back: none at the last bar.
            let params =
                serde_json::to_value(taji_indicators::ichimoku::Params::default()).expect("params");
            let mut w = watching(json!({"symbol": "equity:SPY", "when": "above", "of": ind("ichimoku", params, "chikou"), "price": 0}))
                .expect("binds");
            let (why, fired) = poll(&mut w, &daily(300), 101.0, 1);
            assert!(matches!(why, Some(Unready::Waiting(_))), "chikou: {why:?}");
            assert_eq!(fired, None, "chikou");

            let mut w = watching(json!({"symbol": "equity:SPY", "when": "crosses", "price": ind("ema", json!({"period": 20}), "ema")}))
                .expect("binds");
            let bars = daily(300);
            assert_eq!(poll(&mut w, &bars, 1e9, 1), (None, None), "seeds above");
            w.reloads = None;
            let store = computed(&w, &bars);
            let plots = slots(&store, &mut w);
            let (why, _) = replot(
                &mut w,
                plots,
                None,
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            assert_eq!(why, Some(Unready::Waiting("no price yet".into())));
            let ema = *direct("ema", json!({"period": 20}), "ema", &bars)
                .last()
                .unwrap();
            match w.level {
                Some(Level::Price(at)) => assert!(close(at, ema), "the plot shows, the spot waits"),
                other => panic!("{other:?}"),
            }
            assert_eq!(w.of_value, None);
            assert_eq!(trip(&mut w, 1.0, &[], 2, &ny()), None);
        }

        /// By the built-in's own offset, or one its params choose. A Desk's own
        /// `ichimoku` draws where its script says, never by the built-in's
        /// lagging span; another Desk's is the built-in's.
        #[test]
        fn an_alert_reads_an_offset_plot_where_the_chart_draws_it() {
            let read = |plot: Value, bars: &Bars| {
                let mut w = watching(
                    json!({"symbol": "equity:SPY", "when": "above", "of": plot, "price": 0}),
                )
                .expect("binds");
                let (why, _) = poll(&mut w, bars, 101.0, 1);
                assert_eq!(why, None, "{plot}");
                w.of_value.expect("a value")
            };

            let params = serde_json::to_value(taji_indicators::alligator::Params::default())
                .expect("params");
            let bars = daily(300);
            let jaw = direct("alligator", params.clone(), "jaw", &bars);
            assert!(jaw.last().unwrap().is_finite());
            let value = read(ind("alligator", params, "jaw"), &bars);
            assert!(close(value, *jaw.last().unwrap()), "an offset of its own");

            let bars = daily(60);
            let ema = direct("ema", json!({"period": 5}), "ema", &bars);
            let value = read(ind("ema", json!({"period": 5, "offset": 3}), "ema"), &bars);
            assert!(close(value, ema[ema.len() - 4]), "an offset chosen");
            assert!(!close(value, ema[ema.len() - 1]), "an offset chosen");

            let (host, desk) = (IndicatorHost::of(defs::DEFS), DeskId::new());
            host.customs.insert(
                Some(desk),
                taji_indicators_host::customs::Version {
                    name: "ichimoku".into(),
                    n: 1,
                    source: "".into(),
                    manifest: Some(crate::customs::tests::manifest()),
                    held: None,
                },
            );
            let one: Operand =
                serde_json::from_value(ind("ichimoku@1", json!({"displacement": 26}), "chikou"))
                    .expect("an operand");
            assert_eq!(offset(&one, &host, desk), Some(0), "the Desk's own");
            assert_eq!(offset(&one, &host, DeskId::new()), Some(-25), "another's");
        }

        /// `source` as the Desk's custom `name@n`, its manifest the lane's.
        fn version(name: &str, n: u32, source: &str) -> taji_indicators_host::customs::Version {
            let manifest = taji_script::Lane::shared()
                .compile(source)
                .expect("the source compiles")
                .manifest;
            taji_indicators_host::customs::Version {
                name: name.into(),
                n,
                source: source.into(),
                manifest: Some(manifest),
                held: None,
            }
        }

        #[test]
        fn heavy_a_plot_pins_a_built_in_a_plugins_script_or_the_desks_custom_and_refuses_the_rest()
        {
            const RSI_RS: &str = include_str!("../../taji-script/examples/rsi.rs");
            let (host, desk) = (IndicatorHost::of(defs::DEFS), DeskId::new());
            for n in [1, 2] {
                host.customs
                    .insert(Some(desk), version("rsi_ts", n, RSI_RS));
            }
            let bound = |of: Value| {
                let body = json!({"symbol": "equity:SPY", "when": "above", "of": of, "price": 1});
                let (mut trigger, alert) = adding(&body, 0)?;
                chart_interval(&mut trigger, Timeframe::Daily);
                bind(
                    &mut trigger,
                    &alert,
                    &Sets::new(),
                    true,
                    0,
                    &host,
                    desk,
                    BarSession::Regular,
                    false,
                )?;
                let w = new(trigger, alert, 0);
                Ok::<_, String>(operands(&w)[0].expect("a plot").name.clone())
            };
            assert_eq!(
                bound(ind("rsi", json!({"length": 14}), "rsi")),
                Ok("rsi@1".into())
            );
            assert_eq!(
                bound(ind("rsi_ts", json!({"length": 14}), "rsi")),
                Ok("rsi_ts@2".into())
            );
            assert_eq!(
                bound(ind("rsi_ts@1", json!({}), "rsi")),
                Ok("rsi_ts@1".into())
            );
            for name in ["custom", "series:breadth"] {
                assert_eq!(
                    bound(ind(name, json!({}), "close")),
                    Err(format!("no indicator {name} on this desk"))
                );
            }
            assert_eq!(
                bound(ind("rsi", json!({"length": 14}), "signal")),
                Err("plot is one of rsi, ma, bb_upper, bb_lower".into())
            );
            assert_eq!(
                bound(ind("rsi_ts", json!({}), "levels")),
                Err("plot is one of rsi".into())
            );
            const ZIGZAG_RS: &str = include_str!("../../taji-script/examples/zigzag.rs");
            host.customs
                .insert(Some(desk), version("zigzag", 1, ZIGZAG_RS));
            assert_eq!(
                bound(ind("zigzag", json!({}), "zigzag")),
                Err("zigzag draws no plot".into())
            );
            let plugin = |version_word: &str| {
                let owner = taji_indicators_host::Owner {
                    plugin: "taji-gex".into(),
                    version: version_word.into(),
                    enabled: std::sync::Arc::new(|| Ok(())),
                };
                host.replug(
                    vec![(version("rsi_plug", 1, RSI_RS), owner.clone())],
                    vec![(crate::indicators::tests::gex_layer("walls", None), owner)],
                );
            };
            plugin("0.1.0");
            host.customs
                .insert(Some(desk), version("rsi_plug", 3, RSI_RS));
            for (name, pinned) in [
                ("rsi_plug", "rsi_plug@3"),
                ("rsi_plug@0.1.0", "rsi_plug@0.1.0"),
                ("rsi_plug@3", "rsi_plug@3"),
            ] {
                assert_eq!(
                    bound(ind(name, json!({}), "rsi")),
                    Ok(pinned.into()),
                    "{name}"
                );
            }
            assert_eq!(
                bound(ind("rsi_plug@7", json!({}), "rsi")),
                Err("rsi_plug has no version 7: it has 3".into())
            );
            plugin("0.2.0");
            assert_eq!(
                bound(ind("rsi_plug", json!({}), "rsi")),
                Ok("rsi_plug@3".into())
            );
            assert_eq!(
                bound(ind("rsi_plug@0.1.0", json!({}), "rsi")),
                Err("rsi_plug has no version 0.1.0: it has 3".into())
            );
            assert_eq!(
                bound(ind("rsi@2", json!({}), "rsi")),
                Err("rsi has no version 2: it has 1".into())
            );
            assert_eq!(
                bound(ind("taji-gex.walls", json!({}), "levels")),
                Err("taji-gex.walls draws no plot".into())
            );
            let bad = bound(ind("rsi_ts", json!({"length": 1}), "rsi"));
            assert!(
                bad.as_ref()
                    .is_err_and(|why| why.starts_with("rsi_ts params:")),
                "{bad:?}"
            );
            let bad = watching(json!({"symbol": "equity:SPY", "when": "above", "of": ind("rsi", json!({"length": "x"}), "rsi"), "price": 1})).map(|_| ());
            assert!(
                bad.as_ref()
                    .is_err_and(|why| why.starts_with("rsi params:") && why.contains("length")),
                "{bad:?}"
            );
            assert_eq!(
                watching(json!({"symbol": "equity:SPY", "when": "crosses", "price": "price"}))
                    .map(|_| ()),
                Err("price: the price against itself is no condition".into())
            );
            assert_eq!(
                watching(json!({"symbol": "equity:SPY", "when": "above", "of": 3, "price": 1}))
                    .map(|_| ()),
                Err("of is \"price\" or {indicator: {name, params, plot}}".into())
            );
        }

        #[test]
        fn an_indicator_row_round_trips_and_an_edit_keeps_its_plot() {
            let rsi = ind("rsi", json!({"length": 14}), "rsi");
            for body in [
                json!({"symbol": "equity:SPY", "when": "inside_channel", "of": rsi.clone(), "price": 30, "upper": 70}),
                json!({"symbol": "equity:SPY", "when": "moving_up", "of": rsi.clone(), "value": 5, "bars": 2}),
                json!({"symbol": "equity:SPY", "when": "crosses", "of": rsi.clone(), "price": "price"}),
            ] {
                let w = watching(body).expect("binds");
                let row = serde_json::to_string(&w).expect("serialises");
                let back: Watch = serde_json::from_str(&row).expect("deserialises");
                assert_eq!(back.trigger, w.trigger, "{row}");
            }
            let mut w =
                watching(json!({"symbol": "equity:SPY", "when": "above", "of": rsi, "price": 70}))
                    .expect("binds");
            let patch = json!({"price": 60});
            edit(&mut w, patch.as_object().unwrap(), 0).expect("edits");
            assert_eq!(w.message(), "rsi (14) Greater Than 60.00 on SPY, 1D");
        }

        /// A vendor's rewrite of a bar mid-history, the ends unchanged, recomputes
        /// the plot in the store that held it.
        #[test]
        fn a_mid_history_rewrite_recomputes_the_plot() {
            let mut w = watching(json!({"symbol": "equity:SPY", "when": "above", "of": ind("ema", json!({"period": 50}), "ema"), "price": 1}))
                .expect("binds");
            let mut bars = daily(300);
            let (mut store, mut engine) = fresh();
            compute(&mut store, &mut engine, &w, &bars);
            assert_eq!(polled_off(&store, &mut w, 100.0, 1).0, None);
            bars[280].close += 50.0;
            compute(&mut store, &mut engine, &w, &bars);
            assert_eq!(polled_off(&store, &mut w, 100.0, 2).0, None);
            let ema = *direct("ema", json!({"period": 50}), "ema", &bars)
                .last()
                .unwrap();
            assert!(
                close(w.of_value.unwrap(), ema),
                "{:?} against {ema}",
                w.of_value
            );
        }

        /// A MACD histogram crossing 0 over the store's rows: the first poll
        /// seeds the side, the sign change fires once, the next holds.
        #[test]
        fn a_sign_change_between_two_polls_fires_crosses_once() {
            let macd = json!({"fast": 12, "slow": 26, "signal": 9});
            let mut w = watching(json!({"symbol": "equity:SPY", "when": "crosses", "of": ind("macd", macd, "hist"), "price": 0}))
                .expect("binds");
            assert_eq!(
                poll_rows(&mut w, &[0.2, -0.5], true, 100.0, 1),
                (None, None),
                "seeds below"
            );
            assert_eq!(w.of_value, Some(-0.5));
            assert_eq!(w.level, Some(Level::Price(0.0)));
            let (why, fired) = poll_rows(&mut w, &[0.2, -0.5, 0.3], true, 100.0, 2);
            assert_eq!(why, None);
            assert!(fired.is_some(), "up through 0");
            assert_eq!(
                poll_rows(&mut w, &[0.2, -0.5, 0.4], true, 100.0, 3),
                (None, None)
            );
        }

        #[test]
        fn a_slot_without_rows_waits_and_one_refused_says_why() {
            let mut w = watching(json!({"symbol": "equity:SPY", "when": "crosses", "of": ind("rsi", json!({"length": 14}), "rsi"), "price": ind("ema", json!({"period": 20}), "ema")}))
                .expect("binds");
            let rows = [50.0];
            assert_eq!(
                replot(
                    &mut w,
                    [Some(Ok((&rows, false))), None, None],
                    Some(1.0),
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new()
                ),
                (Some(Unready::Waiting("reading bars".into())), Vec::new())
            );
            assert_eq!(w.of_value, None);
            let fault = Err("no indicator ema@1".to_string());
            assert_eq!(
                replot(
                    &mut w,
                    [Some(Ok((&rows, false))), Some(fault), None],
                    Some(1.0),
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new()
                ),
                (
                    Some(Unready::Refused("no indicator ema@1".into())),
                    Vec::new()
                )
            );
            let reading = Err(crate::indicators::WAITING.to_string());
            assert_eq!(
                replot(
                    &mut w,
                    [Some(Ok((&rows, false))), Some(reading), None],
                    Some(1.0),
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new()
                ),
                (
                    Some(Unready::Waiting(crate::indicators::WAITING.into())),
                    Vec::new()
                )
            );
        }

        #[test]
        fn only_an_active_watchs_plots_are_watched() {
            let body = json!({"symbol": "equity:spy", "when": "crosses", "of": ind("rsi", json!({"length": 14}), "rsi"), "price": ind("ema", json!({"period": 20}), "ema")});
            let active = watching(body.clone()).expect("binds");
            let mut paused = watching(body.clone()).expect("binds");
            paused.state = State::Paused;
            let mut triggered = watching(body).expect("binds");
            triggered.state = State::Triggered;
            let price = watching(json!({"symbol": "equity:SPY", "when": "above", "price": 1}))
                .expect("binds");
            let desk = DeskId::new();
            let list = watched(desk, &[active.clone(), paused, triggered, price]);
            let seen: Vec<_> = list
                .iter()
                .map(|one| {
                    let crate::indicators::Reads::Plot { definition, params } = &one.reads else {
                        panic!("a plot");
                    };
                    (
                        one.watch,
                        one.slot,
                        one.desk,
                        definition.as_str(),
                        params.clone(),
                    )
                })
                .collect();
            assert_eq!(
                seen,
                [
                    (active.id, 0, desk, "rsi@1", json!({"length": 14})),
                    (active.id, 1, desk, "ema@1", json!({"period": 20})),
                ]
            );
            assert!(list.iter().all(|one| one.series
                == crate::data::SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily)));
            // The store computes them for the poll.
            let store = computed(&active, &daily(50));
            assert!(
                slots(&store, &mut active.clone())[..2]
                    .iter()
                    .all(|slot| matches!(slot, Some(Ok(_))))
            );
        }

        /// A daily window read at 15:00 ET on a Wednesday, its bar forming;
        /// past the 16:00 close (the UTC day not yet over) the bar is read
        /// again, closed.
        #[test]
        fn a_daily_bar_past_its_close_is_read_again() {
            let wednesday = 1_709_683_200; // 2024-03-06 00:00 UTC
            let bars: Bars = (0..5)
                .map(|d| oc(wednesday - (4 - d) * 86_400, 100.0))
                .collect();
            let at = wednesday + 20 * 3600;
            let mut window = Window::of(&Span {
                interval: "D".into(),
                drawn: true,
                session: EquitySession::Regular,
            });
            window.asked_full = true;
            window.asked_utc = Some(at);
            window.take(Ok(bars), &crate::it("equity:SPY"), "D", at);
            assert!(window.forming.is_some());
            assert!(
                !window.due(&crate::it("equity:SPY"), "D", at + 60),
                "nothing owed while it forms"
            );
            let late = wednesday + 21 * 3600 + 1800; // 16:30 ET
            assert!(
                window.due(&crate::it("equity:SPY"), "D", late),
                "read again, closed"
            );
        }
    }
}

#[cfg(test)]
mod note {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use taji_indicators_host::customs::Version;

    use super::*;
    use crate::badge::tests::{rsi, stored, trigger};

    const RSI_RS: &str = include_str!("../../taji-script/examples/rsi.rs");

    /// A watch on SIMA with `of` crossing 30 on the D bars, as `badge::tests::trigger` plants.
    fn watch_on(of: Value, when: &str) -> Watch {
        let mut body = trigger(of)["trigger"].clone();
        body["when"] = json!(when);
        new(serde_json::from_value(body).unwrap(), Alert::default(), 0)
    }

    fn text(watch: &Watch, host: &IndicatorHost, desk: DeskId, dir: &std::path::Path) -> String {
        fire_text(watch, Some(31.0), host, desk, Some(dir), &|_| None)
    }

    fn host() -> (IndicatorHost, DeskId) {
        (IndicatorHost::of(defs::DEFS), DeskId::new())
    }

    fn product() -> Value {
        json!({"product": {"name": "fake.levels", "column": "call_wall"}})
    }

    /// A fire wears the badge of the study that tested it, else says untested. A
    /// tool's is the finished study that ranks its table. A plot's is the study
    /// of the watch's own condition, else one of another condition on the plot,
    /// its subject's (Amendment 4).
    #[test]
    fn a_fire_wears_the_badge_of_the_study_that_tested_its_operand() {
        let (host, desk) = host();
        let dir = tempfile::tempdir().unwrap();
        let watch = watch_on(
            json!({"tool": {"table": "t1", "column": "rank"}}),
            "crosses",
        );
        assert_eq!(
            fire_text(&watch, None, &host, desk, Some(dir.path()), &|_| None),
            format!("{} · rank: untested", watch.message()),
            "no study, no spot"
        );
        let events = json!({"rank": "t1", "top": 5, "each": "week"});
        stored(dir.path(), "s1", 100, "failed", events.clone(), &[]);
        let said = text(&watch, &host, desk, dir.path());
        assert!(
            said.ends_with(" · rank: untested"),
            "a failed study: {said}"
        );
        stored(dir.path(), "s2", 100, "done", events, &["6 of 10"]);
        let said = text(&watch, &host, desk, dir.path());
        assert!(
            said.ends_with(
                " · rank: tested on equity:SIMA, top 5 each week: 6 of 10: insufficient: 3 periods"
            ),
            "{said}"
        );

        let other = trigger(rsi("rsi@1"));
        stored(dir.path(), "s3", 200, "done", other, &["2 of 3"]);
        let watch = watch_on(rsi("rsi@1"), "crosses_up");
        let fell_back = text(&watch, &host, desk, dir.path());
        assert!(
            fell_back.contains("Crossing 30.00: 2 of 3: "),
            "{fell_back}"
        );
        let mut own = trigger(rsi("rsi@1"));
        own["trigger"]["when"] = json!("crosses_up");
        stored(dir.path(), "s4", 100, "done", own, &["1 of 3"]);
        let matched = text(&watch, &host, desk, dir.path());
        assert!(matched.contains("Crossing Up 30.00: 1 of 3: "), "{matched}");
        assert!(!matched.contains("2 of 3"), "{matched}");
    }

    #[test]
    fn heavy_a_desk_customs_plot_is_said_written_on_this_desk() {
        let (host, desk) = host();
        let manifest = taji_script::Lane::shared()
            .compile(RSI_RS)
            .expect("compiles")
            .manifest;
        host.customs.insert(
            Some(desk),
            Version {
                name: "mine".into(),
                n: 1,
                source: Arc::from(RSI_RS),
                manifest: Some(manifest),
                held: None,
            },
        );
        let dir = tempfile::tempdir().unwrap();
        let custom = text(&watch_on(rsi("mine@1"), "crosses"), &host, desk, dir.path());
        assert!(
            custom.ends_with(": untested, written on this desk"),
            "{custom}"
        );
        let built_in = text(&watch_on(rsi("rsi@1"), "crosses"), &host, desk, dir.path());
        assert!(built_in.ends_with(": untested"), "{built_in}");
    }

    /// A stored table `id` of a column `mine` a Desk custom computed, a
    /// column `sma` a built-in did, and a column `wall` and a count `n`
    /// `fake@2` did.
    fn stored_table(dir: &std::path::Path, id: &str) {
        let tables = dir.join(crate::desks_dir::TABLES);
        std::fs::create_dir_all(&tables).unwrap();
        let column = |name: &str, origin: Value| json!({"name": name, "label": name, "unit": null, "how": "", "origin": origin});
        let table = json!({"id": id, "title": "Mine", "computed_utc": 5, "rank": null,
            "spec": {"universe": {"list": []},
                     "columns": [{"plot": "mine@1", "as": "mine"},
                                 {"plot": "sma", "params": {"period": 5}},
                                 {"fold": "last", "product": "fake.levels", "column": "call_wall",
                                  "last": 1, "as": "wall"},
                                 {"fold": "count", "product": "fake.levels", "last": 3, "as": "n"}]},
            "columns": [column("mine", json!({"origin": "yours", "name": "mine@1",
                                              "badge": null, "said": null})),
                        column("sma", Value::Null),
                        column("wall", serde_json::to_value(written()).unwrap()),
                        column("n", serde_json::to_value(written()).unwrap())],
            "rows": [], "gaps": [], "assumed": []});
        std::fs::write(tables.join(format!("{id}.json")), table.to_string()).unwrap();
    }

    /// A Desk custom's column is said written on this desk. A written plugin's
    /// wears its version, its hosts and, as its table row does, the badge of the
    /// product column it folds, never a rank study's of its table; a count of its
    /// rows wears no badge.
    #[test]
    fn a_tool_operand_says_who_computed_its_column_and_wears_its_table_rows_badge() {
        let (host, desk) = host();
        let dir = tempfile::tempdir().unwrap();
        let id = "00000000-0000-4000-8000-000000000001";
        stored_table(dir.path(), id);
        let on = |column: &str| {
            let watch = watch_on(json!({"tool": {"table": id, "column": column}}), "crosses");
            text(&watch, &host, desk, dir.path())
        };
        let mine = on("mine");
        assert!(
            mine.ends_with(" · mine: untested, written on this desk"),
            "{mine}"
        );
        let sma = on("sma");
        assert!(sma.ends_with(" · sma: untested"), "{sma}");
        let wall = on("wall");
        assert!(
            wall.ends_with(&format!(" · wall: {SAID}. Reaches a.example.com")),
            "{wall}"
        );

        stored(
            dir.path(),
            "rank",
            200,
            "done",
            json!({"rank": id, "top": 5, "each": "week"}),
            &["6 of 10"],
        );
        stored(
            dir.path(),
            "wall",
            100,
            "done",
            json!({"product": "fake.levels", "where": {"call_wall": {"above": 0}},
                   "symbols": ["equity:SIMA"]}),
            &["1 of 2"],
        );
        let mut tables = crate::study::runs::tables(dir.path()).0;
        let wrote = crate::wire::Served::Written {
            name: "fake@2".into(),
            reach: Some(REACH.into()),
        };
        assert_eq!(
            crate::table::badged(&mut tables, dir.path(), desk),
            [
                crate::wire::Served::Desk(desk, "mine@1".into()),
                wrote.clone(),
                wrote
            ]
        );
        let said = |column: &str| {
            let origin = tables[0].written(column).expect("written");
            origin.said.clone().expect("said")
        };
        let (wall, n) = (said("wall"), said("n"));
        assert!(wall.contains("1 of 2"), "{wall}");
        let note = on("wall");
        assert!(
            note.ends_with(&format!(" · wall: {wall}. Reaches a.example.com")),
            "{note}"
        );
        let note = on("n");
        assert!(note.ends_with(&format!(" · n: {n}")), "{note}");
        assert_eq!(
            n,
            "Read fake@2, written on this machine: Reaches a.example.com"
        );
    }

    /// `fake@2`'s read of a product it serves, reaching `a.example.com`.
    fn written() -> crate::badge::Sourced {
        crate::badge::Sourced::written("fake@2".into(), Some(REACH.into()))
    }

    const REACH: &str = "Reaches a.example.com.";
    const SAID: &str = "Read fake@2, written on this machine: untested";

    /// A fire is its note, then a product operand's badge: with the version and
    /// the hosts of the written plugin that serves it, the version alone where
    /// it reaches none, the badge alone where no written plugin serves it. A
    /// number or the spot adds nothing.
    #[test]
    fn a_written_products_operand_carries_its_version_badge_and_hosts() {
        let (host, desk) = host();
        let dir = tempfile::tempdir().unwrap();
        let plain = new(
            serde_json::from_value(
                json!({"symbol": "equity:SIMA", "when": "crosses", "price": 30,
                                          "session": "regular"}),
            )
            .unwrap(),
            Alert::default(),
            0,
        );
        let fake = Some(("fake@2", &["a.example.com"][..]));
        let nowhere: &[&str] = &[];
        for (watch, server, added) in [
            (
                watch_on(product(), "crosses"),
                fake,
                format!(" · call_wall: {SAID}. Reaches a.example.com"),
            ),
            (
                watch_on(product(), "crosses"),
                Some(("calc@1", nowhere)),
                " · call_wall: Read calc@1, written on this machine: untested".into(),
            ),
            (
                watch_on(product(), "crosses"),
                None,
                " · call_wall: untested".into(),
            ),
            (watch_on(json!("price"), "crosses"), None, String::new()),
            (watch_on(json!(12.5), "crosses"), None, String::new()),
            (plain, None, String::new()),
        ] {
            // The plugin that serves `fake.levels`, as `Registry::written` says it.
            let written = |product: &str| {
                let (name, hosts) = server.filter(|_| product == "fake.levels")?;
                let hosts: Vec<String> = hosts.iter().map(|&host| host.to_owned()).collect();
                Some((name.to_owned(), hosts, Vec::new()))
            };
            let said = fire_text(&watch, Some(31.0), &host, desk, Some(dir.path()), &written);
            assert_eq!(
                said,
                note_text(&watch, Some(31.0)) + &added,
                "served by {server:?}"
            );
        }
    }
}
