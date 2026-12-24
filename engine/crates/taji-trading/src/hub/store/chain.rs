//! A held chain's rows, the `chains` table: each snapshot's rows as
//! `taji_brokerage::read::chain_fields()` carries them under `ts_us` and
//! `knowable_us`, and the window a `chains` ask's words cut from them.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, RecordBatch};
use arrow::datatypes::Schema;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use taji_brokerage::OptionRight;
use taji_brokerage::chain::{Chain, ChainRow, Expiry, figures};
use taji_brokerage::facts::Facts;
use taji_brokerage::option_model;
use taji_brokerage::read::{ChainColumns, ChainLine, chain_fields};
pub use taji_plugin::vendor::chain::{
    ChainKeep, ChainWindow, PERIODS, SpreadBand, StrikeBand, chain_window, period,
};

/// One held chain row: `(ts_us, knowable_us, line)`.
pub type StampedRow = (i64, i64, ChainLine);

/// A `chains` decimal column's store width.
pub(super) fn width(column: &str) -> (u8, i8) {
    match column {
        "volume" | "open_interest" | "bid_size" | "ask_size" | "last_size" => super::db::COUNT,
        _ => super::db::PRICE,
    }
}

/// The rows of the held chain `id` on the New York session `date`
/// (`YYYY-MM-DD`) stamped inside `[from_us, to_us]` and knowable by
/// `cut_us`, in write order.
///
/// # Errors
/// DuckDB's words, or a row no chain column carries.
pub fn read_chain(
    root: &Path,
    id: &str,
    date: &str,
    from_us: i64,
    to_us: i64,
    cut_us: i64,
) -> Result<Vec<StampedRow>, String> {
    let (id, date) = (id.to_string(), date.to_string());
    super::db::read(root, move |c| {
        chain_rows(c, &id, &date, from_us, to_us, cut_us)
    })
}

/// The feed of each snapshot of the held chain `id` on the New York session `date` that names
/// one, by its `ts_us`.
///
/// # Errors
/// DuckDB's words.
pub fn read_chain_feeds(
    root: &Path,
    id: &str,
    date: &str,
) -> Result<std::collections::HashMap<i64, String>, String> {
    let (dataset, date) = (super::layout::dataset_id(id), date.to_string());
    super::db::read(root, move |c| {
        let mut feeds = c
            .prepare(
                "SELECT ts_us, feed FROM chain_feeds WHERE dataset = ? AND day = CAST(? AS DATE)",
            )
            .map_err(|e| e.to_string())?;
        let rows = feeds
            .query_map(duckdb::params![dataset, date], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    })
}

fn chain_rows(
    c: &duckdb::Connection,
    id: &str,
    date: &str,
    from_us: i64,
    to_us: i64,
    cut_us: i64,
) -> Result<Vec<StampedRow>, String> {
    let fields = chain_fields();
    let names: Vec<String> = fields.iter().map(|f| format!("\"{}\"", f.name())).collect();
    let batches = super::db::query(
        c,
        &format!(
            "SELECT ts_us, knowable_us, {} FROM chains WHERE dataset = ? AND day = CAST(? AS DATE) \
             AND ts_us BETWEEN ? AND ? AND knowable_us <= ? ORDER BY seq",
            names.join(", ")
        ),
        duckdb::params![super::layout::dataset_id(id), date, from_us, to_us, cut_us],
    )?;
    let schema = Arc::new(Schema::new(fields.clone()));
    let mut rows = Vec::new();
    for batch in batches {
        let stamps = |k: usize| {
            batch
                .column(k)
                .as_any()
                .downcast_ref::<arrow::array::Int64Array>()
                .cloned()
                .ok_or_else(|| format!("{id}: chain column {k} is no instant"))
        };
        let (ts, knowable) = (stamps(0)?, stamps(1)?);
        // The store keeps `ts` as µs; the reader takes chain_fields()' own types.
        let columns = fields
            .iter()
            .enumerate()
            .map(|(k, f)| arrow::compute::cast(batch.column(k + 2), f.data_type()))
            .collect::<Result<Vec<ArrayRef>, _>>()
            .map_err(|e| format!("{id}: {e}"))?;
        let typed =
            RecordBatch::try_new(schema.clone(), columns).map_err(|e| format!("{id}: {e}"))?;
        let held = ChainColumns::of(&typed).map_err(|e| format!("{id}: {e}"))?;
        for i in 0..typed.num_rows() {
            rows.push((
                ts.value(i),
                knowable.value(i),
                ChainLine {
                    row: held.row(i),
                    listed: held.listed.value(i),
                    spot: held.dec("spot", i),
                },
            ));
        }
    }
    Ok(rows)
}

/// `row`'s missing `iv`, `delta`, `theo` and `std_dev` off
/// `option_model::complete` at its own `spot` and `knowable`, its facts stated
/// as live's, so a replay reads the figures live fills for a vendor that sends
/// none. A row with no spot is left as it is.
fn modelled(row: &mut StampedRow) {
    let line = &mut row.2;
    if [line.row.iv, line.row.delta, line.row.theo, line.row.std_dev]
        .iter()
        .all(Option::is_some)
    {
        return;
    }
    let (Some(spot), Ok(now)) = (line.spot, jiff::Timestamp::from_microsecond(row.1)) else {
        return;
    };
    let mut c = line.row.clone().with_mid();
    c.facts = Facts::table(&c.instrument()).stated(c.facts);
    option_model::complete(&mut c, Some(spot), now);
    line.row.iv = line.row.iv.or(c.iv);
    line.row.delta = line.row.delta.or(c.delta);
    line.row.theo = line.row.theo.or(c.theo);
    line.row.std_dev = line.row.std_dev.or(c.std_dev);
    line.row.breakeven = line.row.breakeven.or(c.breakeven);
}

/// `rows` after `keep`: a row with no spread leaves when `spread` is set; a
/// `(expiry, root)` group keeps the strikes within `strike_sd` × `spot` ×
/// its ATM `std_dev` (the call's, else the put's) of the spot, whole where it
/// has no spot or ATM `std_dev`.
#[must_use]
pub fn keep(rows: Vec<ChainRow>, spot: Option<Decimal>, keep: &ChainKeep) -> Vec<ChainRow> {
    let spot = spot.filter(|s| *s > Decimal::ZERO);
    let reach = |row: &ChainRow, sd: Decimal, spot: Decimal| (row.strike - spot).abs() <= sd * spot;
    let widths: BTreeMap<(jiff::civil::Date, String), Option<Decimal>> =
        match (keep.strike_sd, spot) {
            (Some(n), Some(spot)) => {
                let mut atm: BTreeMap<(jiff::civil::Date, String), Decimal> = BTreeMap::new();
                for r in &rows {
                    let at = atm.entry((r.expiry, r.root.clone())).or_insert(r.strike);
                    let (a, b) = ((*at - spot).abs(), (r.strike - spot).abs());
                    if b < a || (b == a && r.strike < *at) {
                        *at = r.strike;
                    }
                }
                atm.into_iter()
                    .map(|(group, strike)| {
                        let at = |right| {
                            rows.iter().find(|r| {
                                (r.expiry, &r.root) == (group.0, &group.1)
                                    && r.strike == strike
                                    && r.right == right
                            })
                        };
                        let sd = at(OptionRight::Call)
                            .and_then(|r| r.std_dev)
                            .or_else(|| at(OptionRight::Put).and_then(|r| r.std_dev));
                        (group, sd.map(|sd| sd * n))
                    })
                    .collect()
            }
            _ => BTreeMap::new(),
        };
    rows.into_iter()
        .filter(|r| {
            keep.spread.is_none_or(|band| {
                figures(r, spot, None)
                    .spread_pct
                    .is_some_and(|pct| band.keeps(pct))
            }) && match (spot, widths.get(&(r.expiry, r.root.clone()))) {
                (Some(spot), Some(Some(sd))) => reach(r, *sd, spot),
                _ => true,
            }
        })
        .collect()
}

/// The rows of a held chain a chain input reads: those of
/// the expiries, root and right of `window_at(knowable)`'s window as of their
/// own `knowable` ET date, `listed` for each instant's `strikes` per
/// `(expiry, root)` inside its `band` nearest that instant's `spot` (its
/// first, without one) and not for the rest, which price a held leg the
/// window has left; a missing `iv` or `delta` the model's ([`modelled`]).
/// In `rows`' order.
///
/// # Errors
/// `window_at`'s.
pub fn listed(
    rows: Vec<StampedRow>,
    mut window_at: impl FnMut(i64) -> Result<ChainWindow, String>,
) -> Result<Vec<StampedRow>, String> {
    let et = |at: i64| {
        jiff::Timestamp::from_second(at)
            .ok()
            .and_then(|t| t.in_tz("America/New_York").ok())
            .map(|z| z.date())
    };
    let mut windows: BTreeMap<jiff::civil::Date, ChainWindow> = BTreeMap::new();
    let mut kept = Vec::with_capacity(rows.len());
    // Per (knowable, expiry, root): the strikes listed, and the spot.
    type Group = (Vec<Decimal>, Option<Decimal>);
    let mut listed: BTreeMap<(i64, jiff::civil::Date, String), Group> = BTreeMap::new();
    for row in rows {
        let at = row.1.div_euclid(1_000_000);
        let Some(day) = et(at) else { continue };
        if let std::collections::btree_map::Entry::Vacant(e) = windows.entry(day) {
            e.insert(window_at(at)?);
        }
        let w = &windows[&day];
        let (r, spot) = (&row.2.row, row.2.spot);
        if (w.from..=w.to).contains(&r.expiry)
            && w.root.as_deref().is_none_or(|root| r.root == root)
            && w.right.is_none_or(|right| right == r.right)
        {
            let banded = w.band.keeps(
                r.strike.to_f64().unwrap_or(f64::NAN),
                spot.and_then(|s| s.to_f64()),
            );
            let group = listed
                .entry((row.1, r.expiry, r.root.clone()))
                .or_insert_with(|| (Vec::new(), spot));
            if banded {
                group.0.push(r.strike);
            }
            kept.push((row, w.strikes, banded));
        }
    }
    for (strikes, spot) in listed.values_mut() {
        strikes.sort();
        strikes.dedup();
        if let Some(spot) = *spot {
            strikes.sort_by(|a, b| (*a - spot).abs().cmp(&(*b - spot).abs()).then(a.cmp(b)));
        }
    }
    Ok(kept
        .into_iter()
        .map(|(mut row, n, banded)| {
            let r = &row.2.row;
            row.2.listed = banded
                && n.is_none_or(|n| {
                    listed
                        .get(&(row.1, r.expiry, r.root.clone()))
                        .is_some_and(|(s, _)| s[..n.min(s.len())].contains(&r.strike))
                });
            modelled(&mut row);
            row
        })
        .collect())
}

/// The chain `window` cuts from `rows`: the rows [`listed`]
/// lists under it, in (expiry, root, strike, right) order, and their
/// expiries as of `window.today`.
#[must_use]
pub fn window(rows: Vec<StampedRow>, window: &ChainWindow) -> (Vec<Expiry>, Vec<ChainRow>) {
    let mut rows: Vec<ChainRow> = listed(rows, |_| Ok(window.clone()))
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.2.listed)
        .map(|r| r.2.row)
        .collect();
    rows.sort_by(|a, b| {
        (a.expiry, &a.root, a.strike, a.right).cmp(&(b.expiry, &b.root, b.strike, b.right))
    });
    (Chain::expiries_of(&rows, window.today), rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `dte`, and `period` as the finder's words do, resolve against the ask's New
    /// York date; no word is the next 60 days and 20 strikes; the `expiry*`,
    /// `dte*` and `period` words do not mix.
    #[test]
    fn a_chain_window_reads_its_words() {
        type Words = &'static [(&'static str, &'static str)];
        let day = jiff::civil::date;
        let today = day(2026, 10, 7);
        let read: [(Words, _, _, Option<usize>); 6] = [
            (&[], today, day(2026, 12, 6), Some(20)),
            (&[("dte", "0"), ("strikes", "all")], today, today, None),
            (&[("strikes", "0")], today, day(2026, 12, 6), Some(0)),
            (
                &[("period", "this_week")],
                today,
                day(2026, 10, 11),
                Some(20),
            ),
            (
                &[("period", "next_month")],
                day(2026, 11, 1),
                day(2026, 11, 30),
                Some(20),
            ),
            (
                &[("period", "next_quarter")],
                day(2027, 1, 1),
                day(2027, 3, 31),
                Some(20),
            ),
        ];
        for (asked, from, to, strikes) in read {
            let window = chain_window(&words(asked), None, NOW).unwrap();
            assert_eq!(
                (window.today, window.from, window.to, window.strikes),
                (today, from, to, strikes),
                "{asked:?}"
            );
        }
        let refused: [Words; 7] = [
            &[("dte", "0"), ("expiry", "2026-10-17")],
            &[("strikes", "-1")],
            &[("right", "both")],
            &[("expiry", "2026-10-17"), ("expiry_to", "2026-10-30")],
            &[("period", "this_week"), ("dte", "3")],
            &[("period", "this_week"), ("expiry_to", "2026-10-30")],
            &[("period", "someday")],
        ];
        for bad in refused {
            assert!(chain_window(&words(bad), None, NOW).is_err(), "{bad:?}");
        }
    }

    /// A row the store holds no `iv`/`delta` for reads the model's at its
    /// own `knowable` and `spot`, its root's settlement stated (`SPX` AM,
    /// `SPXW` PM), as live completes a silent vendor's; a held figure and a
    /// row with no spot are left as they are, a held row's `theo` and `std_dev`
    /// the model's.
    #[test]
    fn a_stored_chain_without_figures_reads_live_figures() {
        // 2024-01-02 15:00 UTC is 10:00 ET.
        let knowable = 1_704_207_600_000_000;
        let d = |v: &str| Some(v.parse::<Decimal>().unwrap());
        let row = |contract: &str, iv: Option<Decimal>, delta, spot| {
            let mut row = ChainRow::listing("SPX", contract).unwrap();
            row.facts.multiplier = d("100");
            row.bid = d("9.8");
            row.ask = d("10.2");
            row.iv = iv;
            row.delta = delta;
            let line = ChainLine {
                row,
                listed: true,
                spot,
            };
            (knowable, knowable, line)
        };
        let spot = d("4750");
        let rows = vec![
            row("SPXW  240102C04760000", None, None, spot),
            row("SPX   240119C04760000", None, None, spot),
            row("SPXW  240119C04760000", None, None, spot),
            row("SPXW  240102C04760000", d("0.15"), d("0.33"), spot),
            row("SPXW  240102C04760000", None, d("0.33"), spot),
            row("SPXW  240102C04760000", None, None, None),
            row("SPXW  240119C04760000", d("0.15"), d("0.4"), spot),
        ];
        let all = |_| {
            chain_window(
                &BTreeMap::from([
                    ("expiry_to".to_string(), "2024-01-31".to_string()),
                    ("strikes".to_string(), "all".to_string()),
                ]),
                None,
                1_704_207_600,
            )
        };
        let out = listed(rows.clone(), all).unwrap();
        let live = |r: &StampedRow| {
            let mut c = r.2.row.clone().with_mid();
            c.facts = Facts::table(&c.instrument()).stated(c.facts);
            option_model::complete(
                &mut c,
                r.2.spot,
                jiff::Timestamp::from_microsecond(r.1).unwrap(),
            );
            (c.iv, c.delta)
        };
        let figures = |r: &StampedRow| (r.2.row.iv, r.2.row.delta);
        for k in 0..3 {
            assert_eq!(figures(&out[k]), live(&rows[k]), "row {k}");
            let delta = out[k].2.row.delta.unwrap();
            assert!(
                delta > Decimal::ZERO && delta < Decimal::ONE,
                "{:?}",
                out[k]
            );
        }
        assert_ne!(
            figures(&out[1]),
            figures(&out[2]),
            "SPX settles AM, SPXW PM"
        );
        assert_eq!(
            figures(&out[3]),
            (d("0.15"), d("0.33")),
            "held figures stand"
        );
        assert_eq!(out[4].2.row.delta, d("0.33"), "a held delta stands");
        assert!(out[4].2.row.iv.is_some(), "its iv is solved");
        assert_eq!(figures(&out[5]), (None, None), "no spot");
        let held = &out[6].2.row;
        assert!(
            held.theo.is_some() && held.std_dev.is_some(),
            "held figures leave theo and std_dev to the model"
        );
        assert_eq!((held.iv, held.delta), (d("0.15"), d("0.4")));
    }

    /// 2026-10-08 01:00Z: Wednesday the 7th in New York.
    const NOW: i64 = 1_791_421_200;

    fn words(words: &[(&str, &str)]) -> BTreeMap<String, String> {
        words
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    /// `strike_min`, `strike_max` and `strike_pct`, one percent or `below:above`,
    /// read into the band, which keeps a strike inside all three and every strike
    /// with no spot; `strike_sd` makes the strikes default all; `spread_pct` reads
    /// `[!]lo:hi`.
    #[test]
    fn the_figure_words_read() {
        let window = |w: &[(&str, &str)]| chain_window(&words(w), None, NOW);
        let even = window(&[("strike_min", "90"), ("strike_pct", "5")])
            .unwrap()
            .band;
        assert_eq!(
            (even.min, even.max, even.pct),
            (Some(90.0), None, Some((5.0, 5.0)))
        );
        let split = window(&[("strike_pct", "10:5")]).unwrap().band;
        for (band, strike, spot, kept) in [
            (even, 104.0, Some(100.0), true),
            (even, 106.0, Some(100.0), false),
            (even, 89.0, None, false),
            (even, 200.0, None, true),
            (split, 90.0, Some(100.0), true),
            (split, 89.0, Some(100.0), false),
            (split, 105.0, Some(100.0), true),
            (split, 106.0, Some(100.0), false),
        ] {
            assert_eq!(
                band.keeps(strike, spot),
                kept,
                "{strike} of {spot:?} in {band:?}"
            );
        }
        let sd = window(&[("strike_sd", "1.5")]).unwrap();
        assert_eq!(
            (sd.strikes, sd.keep.strike_sd),
            (None, Some(Decimal::new(15, 1)))
        );
        assert_eq!(window(&[]).unwrap().strikes, Some(20));
        let spread = window(&[("spread_pct", "!1:3")])
            .unwrap()
            .keep
            .spread
            .unwrap();
        assert!(spread.outside && !spread.keeps(Decimal::new(2, 0)));
        assert!(spread.keeps(Decimal::new(35, 1)) && spread.keeps(Decimal::new(5, 1)));
        let open = window(&[("spread_pct", ":3")])
            .unwrap()
            .keep
            .spread
            .unwrap();
        assert!(open.keeps(Decimal::ZERO) && open.keeps(Decimal::new(3, 0)));
        assert!(!open.keeps(Decimal::new(31, 1)));
        for bad in [
            ("spread_pct", "3"),
            ("spread_pct", "a:2"),
            ("strike_sd", "0"),
            ("strike_pct", "5:x"),
            ("strike_pct", "-1"),
        ] {
            assert!(window(&[bad]).is_err(), "{bad:?}");
        }
    }

    fn quoted(strike: i64, right: char, bid: i64, ask: i64, std_dev: Option<i64>) -> ChainRow {
        let mut row =
            ChainRow::listing("SPY", &format!("SPY261016{right}{:08}", strike * 1000)).unwrap();
        row.bid = Some(Decimal::new(bid, 2));
        row.ask = Some(Decimal::new(ask, 2));
        row.std_dev = std_dev.map(|s| Decimal::new(s, 2));
        row.with_mid()
    }

    /// `spread_pct=!1:3` keeps both tails and drops a row with no spread;
    /// `strike_sd` keeps |K−S| ≤ n·S·std_dev of the ATM call, else its put, and a
    /// group with no spot or ATM `std_dev` whole.
    #[test]
    fn a_kept_chain_is_the_rows_inside_its_spread_and_strike_sd() {
        let spreads = vec![
            quoted(100, 'C', 998, 1002, None),
            quoted(101, 'C', 99, 101, None),
            quoted(102, 'C', 95, 105, None),
            quoted(103, 'C', 1, 2, None),
            ChainRow::listing("SPY", "SPY261016C00104000").unwrap(),
        ];
        let around = |atm_call: Option<i64>, atm_put: Option<i64>| {
            let mut rows: Vec<ChainRow> =
                (96..=104).map(|k| quoted(k, 'C', 100, 110, None)).collect();
            rows.push(quoted(100, 'P', 100, 110, atm_put));
            rows[4].std_dev = atm_call.map(|s| Decimal::new(s, 2));
            rows
        };
        let spread = chain_window(&words(&[("spread_pct", "!1:3")]), None, NOW)
            .unwrap()
            .keep;
        let sd = ChainKeep {
            strike_sd: Some(Decimal::ONE),
            spread: None,
        };
        let spot = Some(Decimal::from(100));
        let calls = |strikes: &[i64]| -> Vec<(Decimal, OptionRight)> {
            (strikes.iter())
                .map(|k| (Decimal::from(*k), OptionRight::Call))
                .collect()
        };
        let and_put = |strikes: &[i64]| {
            let mut kept = calls(strikes);
            kept.push((Decimal::from(100), OptionRight::Put));
            kept
        };
        // 100 × 0.02: 98 to 102 and the put at 100.
        let near = and_put(&[98, 99, 100, 101, 102]);
        let whole = and_put(&[96, 97, 98, 99, 100, 101, 102, 103, 104]);
        for (case, rows, spot, by, want) in [
            // 0.08%, 2%, 10%, 66%: the 2% sits inside the band.
            ("spreads", spreads, spot, spread, calls(&[100, 102, 103])),
            (
                "the ATM call's std_dev",
                around(Some(2), None),
                spot,
                sd,
                near.clone(),
            ),
            (
                "the ATM put's std_dev",
                around(None, Some(2)),
                spot,
                sd,
                near,
            ),
            (
                "no ATM std_dev",
                around(None, None),
                spot,
                sd,
                whole.clone(),
            ),
            ("no spot", around(Some(2), None), None, sd, whole),
        ] {
            let kept: Vec<_> = keep(rows, spot, &by)
                .iter()
                .map(|r| (r.strike, r.right))
                .collect();
            assert_eq!(kept, want, "{case}");
        }
    }
}
