//! `POST /verb/desk/<id>/indicators/compare` ([`answer`]): on which closed
//! bars two sets of values agree, changing nothing. Each side is one plot of
//! an indicator, computed by [`super::series`] on a script lane of its own as
//! a study's trigger computes it, or values given, each on the bar it names;
//! one read of the bars serves both. `compare` is the comparison, a pure
//! function over the two by bar.

use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::Subject;
use taji_chart_objects::DeskId;
use taji_indicators::stream::Bar;
use taji_indicators_host::{Found, IndicatorHost};
use taji_script::Lane;
use taji_trading::hub::HistoryPlane;
use taji_types::{Row, px};

use super::{NOT_YET, classified_on, series, uncompiled};
use crate::data::SubscriptionKey;
use crate::study::run;
use crate::wire::{Code, Reply};

/// Most values one ask gives, over both sides.
pub const MAX_GIVEN: usize = 50_000;

/// Most bars [`IndicatorCompared::differ`] lists: the newest.
pub const LISTED: usize = 50;

/// Two sets of values to compare over one symbol's closed bars.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorCompare {
    /// The item, `kind:key`.
    #[schemars(with = "String")]
    pub symbol: Subject,
    /// The bars' interval word (`D`, `1h`).
    pub timeframe: String,
    /// The span's start, UTC seconds. An indicator computes from the first bar read, so its warm-up is inside the span.
    pub from: i64,
    /// The span's end, UTC seconds; a bar still forming now is not read.
    pub to: i64,
    pub a: ComparedSide,
    pub b: ComparedSide,
    /// The most two agreeing values differ by. Unset: 1e-9 of the larger, or where more, half a unit of the finest last digit among a given side's values, the coarser side's where both are given.
    #[serde(default)]
    pub tol: Option<f64>,
}

/// An indicator's plot, or values given.
#[derive(Debug, Clone, PartialEq, JsonSchema)]
#[schemars(untagged)]
pub enum ComparedSide {
    Values(ComparedValues),
    Plot(ComparedPlot),
}

/// By key: `values`, else a plot.
impl<'de> Deserialize<'de> for ComparedSide {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Row::read(deserializer, |row| {
            Ok(if row.has("values") {
                Self::Values(row.rest()?)
            } else {
                Self::Plot(row.rest()?)
            })
        })
    }
}

/// Values worked out elsewhere: a trader's readings, or an old tool's.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComparedValues {
    /// One a bar at most; 50,000 at most over both sides.
    pub values: Vec<GivenValue>,
}

/// One bar's given value.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GivenValue {
    /// The bar's open, UTC seconds; for a daily or longer bar, any time on its date, UTC.
    pub at: i64,
    /// The finest last digit on its side sets `tol` where that is unset: `31.4` beside `31.42` is held to 0.005. A JSON number drops trailing zeros, so where every value ends in one, send strings (`"31.40"`).
    pub value: Decimal,
}

/// One plot of an indicator of the Desk.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComparedPlot {
    /// As `add_indicator`'s: a built-in, a Desk custom's `name` or `name@N`, or a plugin's script.
    pub definition: String,
    /// Each param by name; the rest take their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// The definition's only plot when unset.
    #[serde(default)]
    pub plot: Option<String>,
}

/// On which bars the two sides agree.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct IndicatorCompared {
    /// The bars both sides have a value on: `same` and `differing`.
    pub compared: usize,
    /// Those on which they agree within `tol`.
    pub same: usize,
    /// The newest 50 of `differing`, newest first.
    pub differ: Vec<DifferingBar>,
    /// Those on which they do not agree.
    pub differing: usize,
    /// The bars only `a` has a value on, and its given values on no bar read.
    pub only_a: usize,
    /// The bars only `b` has a value on, and its given values on no bar read.
    pub only_b: usize,
    /// The first bar read, UTC seconds: later than the ask's `from` where no earlier bar is held.
    pub from: i64,
}

/// A bar the two sides do not agree on.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct DifferingBar {
    /// The bar's open, UTC seconds; a daily one's date, midnight UTC.
    pub at: i64,
    /// `a`'s value on it.
    pub a: f64,
    /// `b`'s value on it.
    pub b: f64,
}

/// One side over the bars read.
#[derive(Debug)]
struct Column {
    /// One a bar, NaN for none.
    values: Vec<f64>,
    /// Half a unit of the finest last digit given; 0 computed.
    slack: f64,
    /// Its given values on no bar read.
    stray: usize,
}

impl Column {
    fn computed(values: Vec<f64>) -> Self {
        Self {
            values,
            slack: 0.0,
            stray: 0,
        }
    }

    /// `given` on the bars opening at `opens`, a `dated` bar matched by its
    /// UTC date.
    ///
    /// # Errors
    /// Two values on one bar.
    fn given(given: &[GivenValue], opens: &[i64], dated: bool) -> Result<Self, String> {
        let key = |at: i64| if dated { at.div_euclid(86_400) } else { at };
        let bars: HashMap<i64, usize> = (opens.iter().enumerate())
            .map(|(i, &open)| (key(open), i))
            .collect();
        let mut values = vec![f64::NAN; opens.len()];
        let mut stray = 0;
        for GivenValue { at, value } in given {
            let Some(&i) = bars.get(&key(*at)) else {
                stray += 1;
                continue;
            };
            if !values[i].is_nan() {
                return Err(format!("two values on the bar at {at}"));
            }
            values[i] = px::to_f64(*value);
        }
        let finest = given.iter().map(|given| given.value.scale()).max();
        Ok(Self {
            values,
            slack: finest.map_or(0.0, |scale| 0.5 * 10_f64.powi(-(scale as i32))),
            stray,
        })
    }
}

/// Whether `a` and `b` agree: within `tol`, unset as
/// [`IndicatorCompare::tol`] says, `slack` the coarser side's.
pub(crate) fn agree(a: f64, b: f64, tol: Option<f64>, slack: f64) -> bool {
    let larger = a.abs().max(b.abs());
    // Two values exactly as far apart as they may be are a few float steps past it.
    let steps = 4.0 * f64::EPSILON * larger;
    let within = tol.map_or_else(|| (1e-9 * larger).max(slack + steps), |tol| tol + steps);
    (a - b).abs() <= within
}

/// `a` against `b`, both by bar over the bars opening at `opens`. A bar
/// neither has a value on is counted nowhere.
fn compare(opens: &[i64], a: &Column, b: &Column, tol: Option<f64>) -> IndicatorCompared {
    let mut out = IndicatorCompared {
        compared: 0,
        same: 0,
        differ: Vec::new(),
        differing: 0,
        only_a: a.stray,
        only_b: b.stray,
        from: opens.first().copied().unwrap_or_default(),
    };
    let slack = a.slack.max(b.slack);
    for ((&at, &a), &b) in opens.iter().zip(&a.values).zip(&b.values).rev() {
        // JSON carries no infinity: it is no value, as NaN is.
        match (a.is_finite(), b.is_finite()) {
            (false, false) => {}
            (true, false) => out.only_a += 1,
            (false, true) => out.only_b += 1,
            (true, true) => {
                out.compared += 1;
                if agree(a, b, tol, slack) {
                    out.same += 1;
                    continue;
                }
                out.differing += 1;
                if out.differ.len() < LISTED {
                    out.differ.push(DifferingBar { at, a, b });
                }
            }
        }
    }
    out
}

/// What `ask` answers on `desk` at `now`, its bars read off `hub`. Blocking:
/// call it off the kernel's turn.
pub fn answer(
    ask: &IndicatorCompare,
    host: &IndicatorHost,
    desk: DeskId,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Reply {
    compared(ask, host, desk, hub, now)
        .map_or_else(|refused| refused, |compared| Reply::of(200, &compared))
}

fn compared(
    ask: &IndicatorCompare,
    host: &IndicatorHost,
    desk: DeskId,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<IndicatorCompared, Reply> {
    let timeframe = run::timeframe(&ask.timeframe).map_err(bad_ask)?;
    if ask.from >= ask.to {
        return Err(bad_ask(format!(
            "from {} is not before to {}",
            ask.from, ask.to
        )));
    }
    if ask.tol.is_some_and(|tol| !(tol.is_finite() && tol >= 0.0)) {
        return Err(bad_ask("tol is 0 or more"));
    }
    let given: usize = [&ask.a, &ask.b]
        .map(|side| match side {
            ComparedSide::Values(given) => given.values.len(),
            ComparedSide::Plot(_) => 0,
        })
        .into_iter()
        .sum();
    if given > MAX_GIVEN {
        return Err(bad_ask(format!(
            "{given} values given: {MAX_GIVEN} at most"
        )));
    }
    // Refused before any bar is read.
    let a = Side::of("a", &ask.a, host, desk)?;
    let b = Side::of("b", &ask.b, host, desk)?;

    let nothing = |why: String| Reply::refusal(Code::NothingToCompare, why);
    let key = SubscriptionKey::new(ask.symbol.clone(), timeframe);
    let read = run::hub_bars(hub, now)(&key, ask.from, ask.to)
        .map_err(|unread| nothing(format!("{} {}: {}", ask.symbol, ask.timeframe, unread.why)))?;
    let (mut bars, mut ends) = classified_on(&key, &read.ohlcv);
    let closed = ends.partition_point(|&end| end <= now);
    bars.truncate(closed);
    ends.truncate(closed);
    if bars.is_empty() {
        return Err(nothing(format!(
            "{} {}: no closed bar in the span",
            ask.symbol, ask.timeframe
        )));
    }

    let on = On {
        host,
        desk,
        key,
        opens: bars.iter().map(|bar| bar.time).collect(),
        bars,
        ends,
        lane: Lane::start(),
    };
    let (a, b) = (a.column(&on)?, b.column(&on)?);
    let compared = compare(&on.opens, &a, &b, ask.tol);
    if compared.compared == 0 {
        return Err(nothing(format!(
            "no bar has a value on both sides: only a has one on {}, only b on {}",
            compared.only_a, compared.only_b
        )));
    }
    Ok(compared)
}

/// The bars both sides are read over, and what computes a plot on them.
struct On<'a> {
    host: &'a IndicatorHost,
    desk: DeskId,
    key: SubscriptionKey,
    bars: Vec<Bar>,
    opens: Vec<i64>,
    ends: Vec<i64>,
    lane: Lane,
}

/// A side checked, under its name in the ask.
struct Side<'a> {
    name: &'static str,
    reads: Reads<'a>,
}

enum Reads<'a> {
    Given(&'a [GivenValue]),
    Plot {
        /// The version its definition names now.
        pinned: String,
        params: Value,
        plot: String,
    },
}

impl<'a> Side<'a> {
    /// # Errors
    /// 400 for an indicator, parameter or plot an alert would refuse, or no
    /// plot named where there are several; 422 for a version held uncompiled.
    fn of(
        name: &'static str,
        side: &'a ComparedSide,
        host: &IndicatorHost,
        desk: DeskId,
    ) -> Result<Self, Reply> {
        let asked = match side {
            ComparedSide::Values(given) => {
                return Ok(Self {
                    name,
                    reads: Reads::Given(&given.values),
                });
            }
            ComparedSide::Plot(asked) => asked,
        };
        if let Ok(Found::Script(_, version)) = host.resolve(Some(desk), &asked.definition)
            && version.manifest.is_none()
        {
            return Err(fault(name, uncompiled(&version)));
        }
        let params = json!(asked.params);
        let (pinned, plots) = crate::watches::plotted(&asked.definition, &params, host, desk)
            .map_err(|why| bad_ask(format!("side {name}: {why}")))?;
        let plot = match (&asked.plot, plots.as_slice()) {
            (Some(plot), plots) if plots.contains(plot) => plot.clone(),
            (None, [only]) => only.clone(),
            _ => {
                return Err(bad_ask(format!(
                    "side {name}: plot is one of {}",
                    plots.join(", ")
                )));
            }
        };
        Ok(Self {
            name,
            reads: Reads::Plot {
                pinned,
                params,
                plot,
            },
        })
    }

    /// # Errors
    /// 400 for two given values on one bar, 409 for an indicator that reads
    /// more than its own bars, 422 for one that faults.
    fn column(&self, on: &On) -> Result<Column, Reply> {
        let name = self.name;
        let (pinned, params, plot) = match &self.reads {
            Reads::Given(values) => {
                return Column::given(values, &on.opens, !on.key.timeframe.is_intraday())
                    .map_err(|why| bad_ask(format!("side {name}: {why}")));
            }
            Reads::Plot {
                pinned,
                params,
                plot,
            } => (pinned, params, plot),
        };
        let plots = series(
            on.host,
            Some(on.desk),
            pinned,
            params,
            &on.key,
            &on.bars,
            &on.ends,
            &on.lane,
        )
        .map_err(|why| {
            if why != NOT_YET {
                return fault(name, why);
            }
            Reply::refusal(
                Code::NotComparable,
                format!(
                    "side {name}: {pinned} reads more than this chart's own bars (another plot, \
                     a data product, an event or time anchor, daily bars, or a calc or origin \
                     setting), which a comparison does not compute yet"
                ),
            )
        })?;
        (plots.into_iter())
            .find(|(drawn, _)| drawn == plot)
            .map(|(_, values)| Column::computed(values))
            .ok_or_else(|| fault(name, format!("{pinned} drew no plot {plot}")))
    }
}

fn bad_ask(why: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::BadAsk, why)
}

fn fault(side: &str, why: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::Fault, format!("side {side}: {why}"))
}

#[cfg(test)]
mod tests {
    use taji_indicators::defs;
    use taji_indicators_host::customs::Version;
    use taji_types::OHLCV;

    use super::*;

    const DAY: i64 = 86_400;
    /// Monday 2024-01-01, midnight UTC.
    const MONDAY: i64 = 1_704_067_200;

    fn opens(n: i64) -> Vec<i64> {
        (0..n).map(|i| MONDAY + i * 60).collect()
    }

    fn given(rows: &[(i64, &str)]) -> Vec<GivenValue> {
        (rows.iter())
            .map(|&(at, value)| GivenValue {
                at,
                value: value.parse().expect("a decimal"),
            })
            .collect()
    }

    fn computed(values: &[f64]) -> Column {
        Column::computed(values.to_vec())
    }

    /// `a` against `b`, one bar a value.
    fn against(a: &Column, b: &Column, tol: Option<f64>) -> IndicatorCompared {
        compare(&opens(a.values.len() as i64), a, b, tol)
    }

    #[test]
    fn a_bar_counts_once_on_the_sides_that_have_it_and_the_newest_apart_are_listed() {
        let (none, inf) = (f64::NAN, f64::INFINITY);
        let apart = |bar: i64, a: f64, b: f64| DifferingBar {
            at: MONDAY + bar * 60,
            a,
            b,
        };
        for (case, a, b, [compared, same, differing, only_a, only_b], differ) in [
            (
                "equal",
                &[1.0, 2.0, 0.0][..],
                &[1.0, 2.0, 0.0][..],
                [3, 3, 0, 0, 0],
                Vec::new(),
            ),
            (
                "one bar apart",
                &[1.0, 2.0, 3.0],
                &[1.0, 2.5, 3.0],
                [3, 2, 1, 0, 0],
                vec![apart(1, 2.0, 2.5)],
            ),
            (
                "a bar one side lacks is that side's alone, one both lack no one's",
                &[none, 1.0, 1.0, none, inf],
                &[none, none, 1.0, 1.0, 1.0],
                [1, 1, 0, 1, 2],
                Vec::new(),
            ),
            (
                "sixty apart, the newest fifty listed, newest first",
                &[1.0; 60],
                &[2.0; 60],
                [60, 0, 60, 0, 0],
                (10..60).rev().map(|bar| apart(bar, 1.0, 2.0)).collect(),
            ),
        ] {
            assert_eq!(
                against(&computed(a), &computed(b), None),
                IndicatorCompared {
                    compared,
                    same,
                    differ,
                    differing,
                    only_a,
                    only_b,
                    from: MONDAY,
                },
                "{case}"
            );
        }

        // A given value is matched by its bar's open, on a daily bar by date.
        let bars = [MONDAY, MONDAY + DAY];
        let values = given(&[(MONDAY + DAY + 57_600, "2"), (MONDAY - 1, "1")]);
        let daily = Column::given(&values, &bars, true).unwrap();
        assert!(daily.values[0].is_nan());
        assert_eq!((daily.values[1], daily.stray), (2.0, 1));
        assert_eq!(Column::given(&values, &bars, false).unwrap().stray, 2);
        let twice = given(&[(MONDAY, "1"), (MONDAY + 60, "1")]);
        assert!(Column::given(&twice, &bars, true).is_err());
    }

    /// The coarser side's last digit, where both sides are given.
    #[test]
    fn values_agree_to_a_billionth_of_the_larger_or_half_the_finest_digit_given() {
        let digits = |values: &[&str]| {
            let opens = opens(values.len() as i64);
            let rows: Vec<(i64, &str)> =
                opens.iter().copied().zip(values.iter().copied()).collect();
            Column::given(&given(&rows), &opens, false).unwrap()
        };
        let third = 100.0 / 3.0;
        for (a, b, tol, agreed) in [
            (
                computed(&[1e6, 1e6]),
                computed(&[1e6 + 0.000_9, 1e6 + 0.001_1]),
                None,
                (1, 1),
            ),
            (
                computed(&[1.0, 1.0]),
                computed(&[1.5, 1.75]),
                Some(0.5),
                (1, 1),
            ),
            (
                computed(&[1.0]),
                computed(&[1.0 + 1e-12]),
                Some(0.0),
                (0, 1),
            ),
            // Exactly `tol` off, whatever a float makes of either.
            (computed(&[1.51]), digits(&["1.50"]), Some(0.01), (1, 0)),
            (computed(&[100.2]), digits(&["100.10"]), Some(0.1), (1, 0)),
            (computed(&[1.5101]), digits(&["1.50"]), Some(0.01), (0, 1)),
            (computed(&[31.404]), digits(&["31.40"]), None, (1, 0)),
            (computed(&[31.405]), digits(&["31.40"]), None, (1, 0)),
            (computed(&[31.406]), digits(&["31.40"]), None, (0, 1)),
            (computed(&[31.44]), digits(&["31.4"]), None, (1, 0)),
            (computed(&[49.6]), digits(&["50"]), None, (1, 0)),
            (computed(&[49.6]), digits(&["50.0"]), None, (0, 1)),
            (computed(&[31.404]), digits(&["-31.40"]), None, (0, 1)),
            // A number that lost its trailing zero is held to the digits beside it.
            (
                computed(&[31.404, 31.42]),
                digits(&["31.4", "31.42"]),
                None,
                (2, 0),
            ),
            (
                computed(&[31.44, 31.42]),
                digits(&["31.4", "31.42"]),
                None,
                (1, 1),
            ),
            // Full float precision: a billionth is the wider.
            (
                computed(&[third]),
                digits(&["33.33333333433333"]),
                None,
                (1, 0),
            ),
            (
                computed(&[third]),
                digits(&["33.33333343333333"]),
                None,
                (0, 1),
            ),
            (digits(&["31.4"]), digits(&["31.44"]), None, (1, 0)),
            (digits(&["31.44"]), digits(&["31.4"]), None, (1, 0)),
            (digits(&["31.40"]), digits(&["31.44"]), None, (0, 1)),
        ] {
            let got = against(&a, &b, tol);
            assert_eq!((got.same, got.differing), agreed, "{a:?}, {b:?}, {tol:?}");
        }
    }

    /// Sixty weekday bars, bar `i` closing at 100 + `i`: an `sma` of 20 is
    /// 90.5 + `i` from bar 19, of 21 90 + `i` from bar 20.
    fn daily() -> Vec<OHLCV> {
        (0..60)
            .map(|i| {
                let close = Decimal::from(100 + i);
                OHLCV {
                    time: MONDAY + (i / 5 * 7 + i % 5) * DAY,
                    open: close,
                    high: close,
                    low: close,
                    close,
                    volume: Decimal::from(1_000),
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    /// A plane serving [`daily`] for every symbol.
    struct Served;

    #[async_trait::async_trait]
    impl HistoryPlane for Served {
        async fn get(
            &self,
            ask: &taji_brokerage::Get,
            _: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let bars: Vec<OHLCV> = (daily().into_iter())
                .filter(|bar| ask.from.is_none_or(|from| bar.time >= from) && bar.time < ask.to)
                .collect();
            Ok(Ok(taji_trading::hub::bars_answer(ask, None, &bars)))
        }
    }

    /// The status and body `a` against `b` over [`daily`] answers at `now`,
    /// on a Desk holding `kept`, a version that never compiled.
    fn asked_at(a: &Value, b: &Value, now: i64) -> (u16, Value) {
        let (host, desk) = (IndicatorHost::of(defs::DEFS), DeskId::new());
        host.customs.insert(
            Some(desk),
            Version {
                name: "kept".into(),
                n: 1,
                source: "".into(),
                manifest: None,
                held: Some("written for an older Taji".into()),
            },
        );
        let ask = serde_json::from_value(json!({
            "symbol": "equity:SIMA", "timeframe": "D", "from": 0, "to": now, "a": a, "b": b,
        }))
        .expect("an ask");
        let reply = answer(&ask, &host, desk, &Served, now);
        let body = serde_json::from_slice(&reply.body).expect("json");
        (reply.status, body)
    }

    fn asked(a: &Value, b: &Value) -> (u16, Value) {
        asked_at(a, b, daily()[59].time + 2 * DAY)
    }

    fn sma(period: u32) -> Value {
        json!({"definition": "sma", "params": {"period": period}, "plot": "sma"})
    }

    /// `body`'s compared, same, differing, `only_a` and `only_b`.
    fn counts(body: &Value) -> [u64; 5] {
        ["compared", "same", "differing", "only_a", "only_b"].map(|key| {
            body[key]
                .as_u64()
                .unwrap_or_else(|| panic!("{key}: {body}"))
        })
    }

    #[test]
    fn an_indicator_is_compared_on_each_closed_bar_it_is_drawn_on() {
        let bars = daily();
        let last = bars[59].time;
        let values: Vec<Value> = (19..60)
            .map(|i| {
                let value = 90.5 + i as f64 + if i == 30 { 1.0 } else { 0.0 };
                json!({"at": bars[i].time + 57_600, "value": format!("{value:.2}")})
            })
            .collect();
        for (case, b, now, of, listed) in [
            ("itself", sma(20), last + 2 * DAY, [41, 41, 0, 0, 0], vec![]),
            // 15:00Z on the last bar's Friday: its session closes at 20:00Z.
            (
                "itself, the last bar still forming",
                sma(20),
                last + 15 * 3_600,
                [40, 40, 0, 0, 0],
                vec![],
            ),
            (
                "a length one apart",
                sma(21),
                last + 2 * DAY,
                [40, 0, 40, 1, 0],
                vec![("at", json!(last))],
            ),
            (
                "values given, one of them wrong",
                json!({ "values": values }),
                last + 2 * DAY,
                [41, 40, 1, 0, 0],
                vec![("at", json!(bars[30].time)), ("b", json!(121.5))],
            ),
        ] {
            let (status, body) = asked_at(&sma(20), &b, now);
            assert_eq!(status, 200, "{case}: {body}");
            assert_eq!(counts(&body), of, "{case}");
            assert_eq!(body["from"], json!(MONDAY), "{case}");
            let differ = body["differ"].as_array().expect("a list");
            assert_eq!(differ.len() as u64, of[2], "{case}: {body}");
            for (member, value) in listed {
                assert_eq!(differ[0][member], value, "{case}: {body}");
            }
        }
        // Its only plot needs no name.
        let wma = json!({"definition": "wma", "params": {"period": 3}});
        assert_eq!(asked(&wma, &wma).0, 200);
    }

    #[test]
    fn a_side_that_cannot_be_compared_is_refused_by_name() {
        let mut weekly = sma(20);
        weekly["params"]["calc"] = json!("W");
        let far = json!({"values": [{"at": 60, "value": 1}]});
        let twice = json!({"values": [{"at": MONDAY, "value": 1}, {"at": MONDAY, "value": 1}]});
        let many: Vec<Value> = vec![json!({"at": 0, "value": 1}); MAX_GIVEN + 1];
        for (b, status, code, says) in [
            (weekly, 409, "not_comparable", "side b"),
            (far, 409, "nothing_to_compare", "only a has one on 41"),
            (json!({"definition": "kept"}), 422, "fault", "side b"),
            (
                json!({"definition": "sma", "plot": "smb"}),
                400,
                "bad_ask",
                "side b: plot is one of sma, ma,",
            ),
            (
                json!({"definition": "sma"}),
                400,
                "bad_ask",
                "side b: plot is one of sma, ma,",
            ),
            (json!({"definition": "smaa"}), 400, "bad_ask", "side b"),
            (twice, 400, "bad_ask", "side b: two values"),
            (json!({ "values": many }), 400, "bad_ask", "50000 at most"),
        ] {
            let (got, body) = asked(&sma(20), &b);
            assert_eq!((got, &body["error"]), (status, &json!(code)), "{body}");
            let reason = body["reason"].as_str().unwrap_or_default();
            assert!(reason.contains(says), "{body}");
        }

        // A member of the other kind, or of none, is refused as the ask is read.
        for (side, member) in [
            (json!({"values": [], "plot": "sma"}), "`plot`"),
            (json!({"definition": "sma", "extra": 1}), "`extra`"),
        ] {
            let why = serde_json::from_value::<ComparedSide>(side).expect_err(member);
            assert!(why.to_string().contains(member), "{why}");
        }
    }
}
