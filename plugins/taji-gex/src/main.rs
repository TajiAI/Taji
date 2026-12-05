use std::collections::BTreeMap;
use std::time::Duration;

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};
use taji_gex::{
    Curve, CurveWords, Expiries, ExpiriesWords, Levels, LevelsWords, Priced, Strikes, StrikesWords,
    curve, expiries, levels, model, opts, price_batch, read_day, strikes,
};
use taji_sdk::hub::Chains;
use taji_sdk::{Ask, Cx, Item, Plugin, Refusal, Row, serve};

const NY: &str = "America/New_York";
/// `levels` and `expiries` take no `window_pct`; the model's default.
const WINDOW_PCT: f64 = 15.0;

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        register::<Levels>(
            p,
            |w: &LevelsWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, WINDOW_PCT, b),
            levels,
        );
        register::<Strikes>(
            p,
            |w: &StrikesWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, w.window_pct, b),
            strikes,
        );
        register::<Curve>(
            p,
            |w: &CurveWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, w.window_pct, b),
            curve,
        );
        register::<Expiries>(
            p,
            |w: &ExpiriesWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, WINDOW_PCT, b),
            expiries,
        );
    })
}

/// `history` and `live` of one product, `options` its words as the model's (`black76` on a future)
/// and `row` one priced snapshot as its row.
fn register<R: Row>(
    p: &mut Plugin,
    options: fn(&R::Words, bool) -> model::Opts,
    row: fn(&Priced) -> R,
) {
    p.product::<R>()
        .history(move |cx, ask| history(cx, ask, options, row))
        .live(move |cx, sub| {
            let opts = options(sub.words(), is_future(sub.item()));
            for batch in cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))? {
                if let Some(priced) = price_batch(&batch, &opts)
                    && sub.push(row(&priced)).is_err()
                {
                    break;
                }
            }
            Ok(())
        });
}

/// One row per held snapshot in `[from, to)`: each New York day's `chains` up to its end
/// answers that day's snapshots up to it, page by page; two held in one second keep the later. A day no file holds (`409 fetch_first`) has none.
fn history<R: Row>(
    cx: &Cx,
    ask: &Ask<R>,
    options: fn(&R::Words, bool) -> model::Opts,
    row: fn(&Priced) -> R,
) -> Result<Vec<R>, Refusal> {
    let (from, to) = (ask.from, ask.to);
    let limit = ask
        .limit
        .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let opts = options(&ask.words, is_future(&ask.item));
    let (first, last) = (ny_date(from)?, ny_date(to - 1)?);
    let mut rows = BTreeMap::new();
    let mut day = first;
    while day <= last && rows.len() < limit {
        let at = cut(day, to)?;
        let page = |at: i64, from: Option<i64>| {
            let q = Chains::of(&ask.item).at(at);
            cx.get(&from.map_or(q.clone(), |f| q.from(f)))
        };
        match read_day(at, page, &opts) {
            Ok(snapshots) => {
                for priced in snapshots {
                    if (from..to).contains(&priced.ts_utc) {
                        rows.insert(priced.ts_utc, row(&priced));
                    }
                }
            }
            Err(r) if r.status == 409 && r.error == "fetch_first" => {}
            Err(r) => return Err(r),
        }
        day = day.checked_add(1.day()).map_err(bad)?;
    }
    Ok(rows.into_values().take(limit).collect())
}

fn is_future(item: &Item) -> bool {
    item.class == "future"
}

fn ny_date(ts: i64) -> Result<Date, Refusal> {
    Ok(Timestamp::from_second(ts)
        .map_err(bad)?
        .in_tz(NY)
        .map_err(bad)?
        .date())
}

fn cut(day: Date, to: i64) -> Result<i64, Refusal> {
    let end = day
        .checked_add(1.day())
        .map_err(bad)?
        .at(0, 0, 0, 0)
        .in_tz(NY)
        .map_err(bad)?
        .timestamp()
        .as_second()
        - 1;
    // `at` cuts at its whole second: `to` itself reaches a snapshot inside `to - 1`'s.
    Ok(end.min(to))
}

fn bad(e: jiff::Error) -> Refusal {
    Refusal::new(400, "bad_ask", format!("the span is off the calendar: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(cut(day, next_day_noon).unwrap(), ny_ts(day, 23, 59, 59));
    }

    #[test]
    fn the_cut_reaches_a_snapshot_inside_the_spans_last_second() {
        let day = Date::constant(2026, 6, 15);
        let to = ny_ts(day, 21, 0, 0);
        let snapshot_us = (to - 1) * 1_000_000 + 500_000;
        assert!(snapshot_us <= cut(day, to).unwrap() * 1_000_000);
    }
}
