//! The planted drift's calendar, which `fake` serves and the generative gate
//! (`tests/headless/generative.rs`, which includes this file) asks after:
//! [`SYMBOLS`] equities `FAKE00` on, each with bars on every session from
//! 2022-01-03 to 2025-12-31 alone. Symbol `k` jumps over 4% on each session
//! [`jumps`] names, two sessions after symbol `k - 1`'s, drifts up 0.4% a
//! session for the 19 after and gives it back over the 20 before its next,
//! beside a small walk of its own. Beside them the planted gap, [`GAP`]: on
//! each of [`gap_sessions`], the last before today, a plain day then a gap
//! day by turns, as [`day`] says, the last a gap day its bars stop in at
//! [`FORMING_MINUTES`], its price [`gap_price`]. For M3's playbooks: the
//! planted breakouts ([`breakout`]), each planted symbol's [`quality`], the
//! planted volatility [`VOL`], and [`SLOW`], whose bars wait for a test, and [`SILENT`],
//! whose never come. For M4's:
//! [`GAP`]'s `fake.levels` rows ([`levels`]) and the crossings of their call
//! wall planted on its bars ([`crossing`]); and `FAKE`'s two rows
//! ([`live_levels`]), whose call wall the quote crosses at [`LIVE_CROSS`].

use std::sync::LazyLock;

use jiff::civil::{Date, date};
use taji_plugin::vendor::brokerage::calendar;

pub const SYMBOLS: usize = 20;
/// Sessions from one jump to the next.
pub const CYCLE: usize = 40;
/// A jump's session and the 19 of drift up after it.
pub const DRIFT: usize = 20;
/// The economic releases: 08:30 ET on symbol 0's first this many jump days.
const RELEASES: usize = 6;
/// The symbol-0 jump whose `iv_percentile` row was stamped late.
const LATE: usize = 10;
/// How late, in seconds.
pub const LATE_BY: i64 = 30 * 86_400;

static SESSIONS: LazyLock<Vec<Date>> = LazyLock::new(|| {
    (date(2022, 1, 3).series(jiff::Span::new().days(1)))
        .take_while(|day| *day <= date(2025, 12, 31))
        .filter(|day| calendar::session_open_utc(*day).is_some())
        .collect()
});

/// Every session a planted symbol has a bar on, oldest first.
pub fn sessions() -> &'static [Date] {
    &SESSIONS
}

/// `FAKE00` to `FAKE19`.
pub fn symbol(k: usize) -> String {
    format!("FAKE{k:02}")
}

/// Sessions since symbol `k`'s last jump at session `i`: 0 on a jump.
pub fn phase(k: usize, i: usize) -> usize {
    (i + CYCLE * SYMBOLS - 2 * k - DRIFT) % CYCLE
}

/// The sessions symbol `k` jumps on, each with a session before it.
pub fn jumps(k: usize) -> impl Iterator<Item = usize> {
    (1..SESSIONS.len()).filter(move |&i| phase(k, i) == 0)
}

/// `day`'s regular session's close, UTC seconds.
pub fn close_utc(day: Date) -> i64 {
    calendar::session_end_utc(day)
        .expect("a session day")
        .as_second()
}

/// `day`'s regular session's open, UTC seconds.
pub fn open_utc(day: Date) -> i64 {
    calendar::session_open_utc(day)
        .expect("a session day")
        .as_second()
}

/// Each economic release's instant, an hour before its day's open.
pub fn releases() -> Vec<i64> {
    (jumps(0).take(RELEASES))
        .map(|i| open_utc(SESSIONS[i]) - 3_600)
        .collect()
}

/// The late row's session: it states that session's close, and was stamped
/// [`LATE_BY`] after it.
pub fn late() -> usize {
    jumps(0).nth(LATE).expect("enough jumps")
}

/// The planted gap's symbol.
pub const GAP: &str = "FAKEGAP";
/// Its sessions: the last this many whole ones before today, New York's.
const GAP_SESSIONS: usize = 102;
/// Minutes of the last session [`GAP`] has bars for: its first 90, to 11:00 ET.
pub const FORMING_MINUTES: i64 = 90;

/// Recent, so `taji.sessions` read with no `from` answers its last; an
/// early close is skipped, so every gap day's path fits its session.
static GAPS: LazyLock<Vec<Date>> = LazyLock::new(|| {
    let today = (taji_types::clock::now().in_tz("America/New_York"))
        .expect("tzdb has New York")
        .date();
    let whole = |day: &Date| {
        calendar::session_open_utc(*day)
            .is_some_and(|open| close_utc(*day) - open.as_second() == 390 * 60)
    };
    let mut days: Vec<Date> = (today.yesterday().expect("a date in range"))
        .series(jiff::Span::new().days(-1))
        .filter(whole)
        .take(GAP_SESSIONS)
        .collect();
    days.reverse();
    days
});

/// Every session [`GAP`] has a bar on, oldest first.
pub fn gap_sessions() -> &'static [Date] {
    &GAPS
}

/// What a session of [`GAP`] does, from 100.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Day {
    /// Opens at the last close and walks to 100.
    Plain,
    /// Opens `pct` percent off the prior close of 100; `fills` trades back
    /// through 100 before the close, else runs 2% on and gives some back.
    Gap { pct: f64, fills: bool },
}

/// Session `i` of [`gap_sessions`]: a plain day on even `i`, a gap day on
/// odd. Of the gap days, every fifth is unlike the rest (a 1% gap up, then
/// a 4% gap down, by turns); the others gap up 3.6% to 4.4%, above the prior
/// session's range, the first three of each five filling.
pub fn day(i: usize) -> Day {
    if i.is_multiple_of(2) {
        return Day::Plain;
    }
    let j = i / 2;
    let like = j - j / 5;
    match (j % 5, j / 5 % 2) {
        (4, 0) => Day::Gap {
            pct: 1.0,
            fills: false,
        },
        (4, _) => Day::Gap {
            pct: -4.0,
            fills: false,
        },
        _ => Day::Gap {
            pct: [4.0, 3.6, 3.8, 4.2, 4.4][like % 5],
            fills: like % 5 < 3,
        },
    }
}

/// The planted breakouts, `FAKEBO00` on, `fake`'s `breakout_close`:
/// `FAKEBO00` breaks out on the last session.
pub const BREAKOUTS: usize = 20;

pub fn breakout(k: usize) -> String {
    format!("FAKEBO{k:02}")
}

/// One planted symbol's fundamentals: its ratios, the same each year, and
/// how many of its last ten fiscal years lost money, the latest first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// Percent.
    pub roe: f64,
    pub debt_to_equity: f64,
    /// Percent.
    pub operating_margin: f64,
    pub pe: f64,
    pub losses: usize,
}

/// The one planted symbol best on every ratio and profitable every year.
pub const CHEAP_AND_GOOD: usize = 7;

/// Planted symbol `k`'s fundamentals: return on equity 12% where `k % 6 ==
/// 5`, debt to equity 0.9 where `k % 5 == 4`, and a loss year where `k % 4
/// == 2`, each failing the value screen's cut; [`CHEAP_AND_GOOD`] better
/// than every other on all four ratios.
pub fn quality(k: usize) -> Quality {
    if k == CHEAP_AND_GOOD {
        return Quality {
            roe: 32.0,
            debt_to_equity: 0.1,
            operating_margin: 38.0,
            pe: 9.0,
            losses: 0,
        };
    }
    Quality {
        roe: if k % 6 == 5 {
            12.0
        } else {
            16.0 + (k % 5) as f64
        },
        debt_to_equity: if k % 5 == 4 {
            0.9
        } else {
            0.2 + 0.01 * k as f64
        },
        operating_margin: 15.0 + (k % 9) as f64,
        pe: 14.0 + (k % 7) as f64,
        losses: usize::from(k % 4 == 2),
    }
}

/// The planted volatility, `fake`'s `vol_closes`: trending under [`IV`]'s
/// first, quiet under its second, trending on the last session.
pub const VOL: &str = "FAKEVOL";
/// The implied volatility of a trending and of a quiet session, annualised.
pub const IV: [f64; 2] = [0.30, 0.60];

/// A symbol whose every bars read `fake` answers, with `FAKE`'s bars, once
/// [`RELEASE`] exists: a table over it is still reading when its run first
/// answers, however slow the machine.
pub const SLOW: &str = "FAKESLOW";
/// The file a test writes in the kernel's working directory to answer [`SLOW`].
pub const RELEASE: &str = "fakeslow-answers";
/// A symbol whose bars reads `fake` never answers.
pub const SILENT: &str = "FAKESILENT";

/// Each session of [`gap_sessions`] as (minute, price) knots: a
/// [`Day::Plain`] opens at the last close and walks to 100; a gap day opens
/// its gap off 100, and one that fills crosses 100 by minute 120 and closes
/// at 100.50, else it runs 2% by minute 150 and closes at 102.
static GAP_KNOTS: LazyLock<Vec<Vec<(i64, f64)>>> = LazyLock::new(|| {
    let mut last = 100.0;
    (0..GAPS.len())
        .map(|i| {
            let knots = match day(i) {
                Day::Plain => vec![(0, last), (390, 100.0)],
                Day::Gap { pct, fills } => {
                    let open = 100.0 * (1.0 + pct / 100.0);
                    match (fills, pct > 3.0) {
                        (true, _) => vec![(0, open), (120, 99.9), (390, 100.5)],
                        (false, true) => vec![(0, open), (150, open * 1.02), (390, 102.0)],
                        (false, false) => vec![(0, open), (390, open + 1.0)],
                    }
                }
            };
            last = knots.last().expect("a close").1;
            knots
        })
        .collect()
});

/// [`GAP`]'s price `minute` minutes into session `i`, linear between its
/// knots: a minute's bar opens at its minute's and closes at the next's.
pub fn gap_price(i: usize, minute: i64) -> f64 {
    let knots = &GAP_KNOTS[i];
    let k = (knots.partition_point(|&(m, _)| m <= minute)).clamp(1, knots.len() - 1);
    let ((m0, p0), (m1, p1)) = (knots[k - 1], knots[k]);
    p0 + (p1 - p0) * (minute - m0) as f64 / (m1 - m0) as f64
}

/// A planted crossing of a [`GAP`] session's `call_wall`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// Its place among the planted crossings, from 0.
    pub n: usize,
    /// Whether its row's `net` is above 0.
    pub net_positive: bool,
    /// Whether a close inside the six bars after the crossing's is back
    /// under the wall.
    pub falls_back: bool,
}

/// The planted crossing whose row is stamped [`LATE_LEVELS`] after its
/// session's close: no bar of its session can see it.
pub const LATE_CROSSING: usize = 10;
/// How late, in seconds.
pub const LATE_LEVELS: i64 = 3_600;

/// Session `i`'s planted crossing: one on each gap day over 3% but the
/// forming one, 40 of them. Each wall sits between the prior close of 100
/// and the first bar's close, so price crosses it up on the open's bar, and
/// over the session's close, so price crosses back down later that session.
/// On a filling day falling 4% or so to 99.90 by minute 120, a wall 0.50
/// under the open is crossed back inside 17 minutes, one at 101 near minute
/// 90; on a running day, a wall 0.50 under the open after minute 150. So
/// price falls back on a filling day with `n % 10` 0, 1, 2 or 5 (its wall
/// 0.50 under the open; else 101), and never on a running day. `net` is
/// above 0 where `n % 5` is 0 or 1: 12 of 16 fall back, against 4 of 24.
pub fn crossing(i: usize) -> Option<Crossing> {
    let Day::Gap { pct, fills } = day(i) else {
        return None;
    };
    if pct <= 3.0 || i + 1 == GAPS.len() {
        return None;
    }
    let j = i / 2;
    let n = j - j / 5;
    Some(Crossing {
        n,
        net_positive: n % 5 < 2,
        falls_back: fills && [0, 1, 2, 5].contains(&(n % 10)),
    })
}

/// One `fake.levels` row of [`GAP`], prices in dollars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    /// The session's open.
    pub ts_utc: i64,
    pub knowable_utc: i64,
    /// The open's price.
    pub spot: f64,
    pub net: f64,
    pub call_wall: f64,
    pub put_wall: f64,
}

/// Minutes into the forming session at which its `fake.levels` row is knowable:
/// the wall, half a dollar under the price then, is crossed up on the bar
/// opening there, whose six-bar span the harness clock still has forming.
pub const FORMING_WALL_MINUTE: i64 = 60;

/// Session `i`'s row, knowable at its open but [`LATE_CROSSING`]'s and the
/// forming session's, which is [`FORMING_WALL_MINUTE`]'s: a
/// planted crossing's call wall per [`crossing`], else 10 over the open,
/// above every price of its session and the prior close; the put wall 5
/// under the open; `net` 1.5 billion either way, negative where a crossing
/// is planted with `net_positive` false.
pub fn levels(i: usize) -> Levels {
    let (date, spot) = (GAPS[i], gap_price(i, 0));
    let open = open_utc(date);
    let planted = crossing(i);
    let call_wall = match planted {
        Some(c) if !c.falls_back && matches!(day(i), Day::Gap { fills: true, .. }) => 101.0,
        Some(_) => spot - 0.5,
        None => spot + 10.0,
    };
    let late = planted.is_some_and(|c| c.n == LATE_CROSSING);
    let (call_wall, knowable_utc) = if i + 1 == GAPS.len() {
        (
            gap_price(i, FORMING_WALL_MINUTE) - 0.5,
            open + FORMING_WALL_MINUTE * 60,
        )
    } else if late {
        (call_wall, close_utc(date) + LATE_LEVELS)
    } else {
        (call_wall, open)
    };
    Levels {
        ts_utc: open,
        knowable_utc,
        spot,
        net: if planted.is_some_and(|c| !c.net_positive) {
            -1.5e9
        } else {
            1.5e9
        },
        call_wall,
        put_wall: spot - 5.0,
    }
}

/// The stand-in for the VIX: a symbol with bars on each of [`gap_sessions`].
pub const VIX: &str = "FAKEVIX";

/// [`VIX`]'s close on session `i` of [`gap_sessions`]: 25 on every third, 15 else.
pub fn vix_close(i: usize) -> f64 {
    if i.is_multiple_of(3) { 25.0 } else { 15.0 }
}

/// A minute boundary of the book's session, Fri 2026-11-13 14:21 ET: the
/// instant `FAKE`'s second `fake.levels` row is knowable.
pub const LIVE_CROSS: i64 = 1_794_597_660;
/// `FAKE`'s quote, its bid and ask's mid, in dollars.
pub const LIVE_SPOT: f64 = 101.15;

/// `FAKE`'s `fake.levels` rows: one at the session's open, its call wall a
/// dollar over [`LIVE_SPOT`], then one knowable at [`LIVE_CROSS`], its wall
/// under it, so the quote crosses the wall on that minute's bar.
pub fn live_levels() -> [Levels; 2] {
    let row = |at: i64, call_wall: f64| Levels {
        ts_utc: at,
        knowable_utc: at,
        spot: LIVE_SPOT,
        net: 1.5e9,
        call_wall,
        put_wall: LIVE_SPOT - 5.0,
    };
    [
        row(LIVE_CROSS - 17_460, LIVE_SPOT + 1.0),
        row(LIVE_CROSS, LIVE_SPOT - 0.65),
    ]
}
