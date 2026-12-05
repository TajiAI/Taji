//! `taji-gex`: dealer exposure from the hub's `chains`, as four feature products
//! (`levels`, `strikes`, `curve`, `expiries`). [`model`] holds every figure; this
//! module turns a batch of chain rows into [`model::Contract`]s and a [`model::Snapshot`]
//! into each product's row.

pub mod model;

use std::collections::BTreeMap;

use jiff::civil::Date;
use taji_sdk::hub::{Batch, Chain, Chains};
use taji_sdk::{Decimal, Refusal};

taji_sdk::products!();

/// One priced chain snapshot.
pub struct Priced {
    pub ts_utc: i64,
    pub spot: Decimal,
    pub snapshot: model::Snapshot,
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
        oi: f64::try_from(c.open_interest?).ok()?,
        multiplier: c
            .multiplier
            .map_or(Some(100.0), |m| f64::try_from(m).ok())?,
    })
}

/// The snapshot `rows` make at `ts_utc`, `spot` the batch's where no row states one;
/// `None` with no spot or no priced contract.
#[must_use]
pub fn price(
    rows: &[&Chain],
    spot: Option<Decimal>,
    ts_utc: i64,
    opts: &model::Opts,
) -> Option<Priced> {
    let spot = rows.iter().find_map(|c| c.spot).or(spot)?;
    let contracts: Vec<_> = rows.iter().filter_map(|c| contract(c)).collect();
    let snapshot = model::snapshot(&contracts, f64::try_from(spot).ok()?, ts_utc, opts)?;
    Some(Priced {
        ts_utc,
        spot,
        snapshot,
    })
}

/// A live batch is one snapshot, knowable at its `knowable_utc`.
#[must_use]
pub fn price_batch(batch: &Batch<Chains>, opts: &model::Opts) -> Option<Priced> {
    let rows: Vec<&Chain> = batch.rows.iter().collect();
    price(&rows, batch.spot, batch.knowable_utc, opts)
}

/// A read's batch is the held snapshots of a day (its `knowable_utc` is the kernel's
/// clock, not theirs): one per `snapshot_dt` microsecond, ascending, each at its own rows' spot,
/// or where they state none at `spot_at` its second. Two held in one second are two, stamped alike.
///
/// # Errors
/// The first refusal `spot_at` answers.
pub fn price_snapshots(
    batch: &Batch<Chains>,
    spot_at: impl Fn(i64) -> Result<Option<Decimal>, Refusal>,
    opts: &model::Opts,
) -> Result<Vec<Priced>, Refusal> {
    let mut by_snapshot: BTreeMap<i64, Vec<&Chain>> = BTreeMap::new();
    for c in &batch.rows {
        by_snapshot.entry(c.snapshot_dt).or_default().push(c);
    }
    let mut priced = Vec::new();
    for (us, rows) in by_snapshot {
        let ts_utc = us.div_euclid(1_000_000);
        let spot = if rows.iter().any(|c| c.spot.is_some()) {
            None
        } else {
            spot_at(ts_utc)?
        };
        priced.extend(price(&rows, spot, ts_utc, opts));
    }
    Ok(priced)
}

/// Every snapshot of one day up to `at`, `get(at, from)` asked for its page from `from` (`None`: the
/// day's start). An answer is one page, so it asks again from the last snapshot's second + 1 until one
/// is empty or that `from` is not before `at`. A snapshot whose rows state
/// no spot is priced at the spot a read at its own second states, the one knowable then, as its live
/// frame was; the page's own spot is the one knowable at `at`.
///
/// # Errors
/// The first refusal `get` answers.
pub fn read_day(
    at: i64,
    get: impl Fn(i64, Option<i64>) -> Result<Batch<Chains>, Refusal>,
    opts: &model::Opts,
) -> Result<Vec<Priced>, Refusal> {
    let mut priced = Vec::new();
    let mut from = None;
    loop {
        let batch = get(at, from)?;
        let Some(last) = batch.rows.iter().map(|c| c.snapshot_dt).max() else {
            return Ok(priced);
        };
        priced.extend(price_snapshots(
            &batch,
            |second| Ok(get(second, None)?.spot),
            opts,
        )?);
        let next = last.div_euclid(1_000_000) + 1;
        if next >= at {
            return Ok(priced);
        }
        from = Some(next);
    }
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
    }
}

#[must_use]
pub fn curve(p: &Priced) -> Curve {
    Curve {
        ts_utc: p.ts_utc,
        price: p.snapshot.curve.iter().map(|(s, _)| dec(*s)).collect(),
        value: p.snapshot.curve.iter().map(|(_, v)| *v).collect(),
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: i64 = 1_796_168_618;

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
    fn a_snapshot_stating_no_spot_is_priced_at_the_spot_a_read_at_its_second_states() {
        let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
        let (older, newer) = (AT - 120, AT - 60);
        let spot = |s: &str| Some(s.parse::<Decimal>().unwrap());
        let get = |at: i64, from: Option<i64>| {
            let rows = match (at, from) {
                (AT, None) => vec![priced_row(older, None), priced_row(newer, Some("6020"))],
                (AT, Some(_)) => vec![],
                (t, None) if t == older => vec![priced_row(older, None)],
                asked => panic!("no read {asked:?}"),
            };
            let spot = if at == older {
                spot("6000")
            } else {
                spot("6030")
            };
            Ok(Batch {
                rows,
                knowable_utc: at,
                knowable_ms: at * 1000,
                symbol: None,
                shut: None,
                gap: None,
                spot,
                scope: None,
            })
        };
        let priced = read_day(AT, get, &o).unwrap();
        let spots: Vec<_> = priced.iter().map(|p| (p.ts_utc, Some(p.spot))).collect();
        assert_eq!(spots, [(older, spot("6000")), (newer, spot("6020"))]);
    }

    /// The kernel refuses a `from` not before the read's `at`, as `get/chains` does.
    #[test]
    fn a_day_whose_newest_snapshot_is_in_the_reads_last_second_asks_no_empty_span() {
        let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
        for newest in [AT, AT - 1] {
            let get = |_, from: Option<i64>| match from {
                Some(f) if f >= AT => Err(Refusal::new(
                    400,
                    "bad_ask",
                    format!("from {f} is not before to {AT}"),
                )),
                _ => Ok(page(newest)),
            };
            read_day(AT, get, &o).unwrap_or_else(|r| panic!("{}: {}", r.error, r.reason));
        }
    }
}
