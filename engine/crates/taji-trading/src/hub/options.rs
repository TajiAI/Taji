//! A leg set's net quote: a `legs` read ([`super::read_net`]). The hub quotes
//! the legs, one listing each ([`listings`]), on the first option quoter that
//! prices them, and beside an index's option quoted while the index is shut the
//! other right at its strike ([`counterparts`]), which prices it; no chain is
//! read. Every row the hub answers is completed ([`option_model::complete_all`]):
//! a leg's at now, a chain's at its stamp ([`complete_chain`]).

use std::collections::BTreeMap;

use arrow::array::RecordBatch;
use rust_decimal::prelude::ToPrimitive;
use serde::Deserialize;
use serde_json::Value;
use taji_brokerage::chain::{Chain, ChainRow, underlying_of, with_atm};
use taji_brokerage::intent::{Instrument, Leg, OptionRight};
use taji_brokerage::option_model;
use taji_brokerage::read::{ChainMeta, chain_batch};
use taji_brokerage::{
    DataProduct, InstrumentClass, Part, ProviderId, ReadError, Rows, Source, Subject,
};

use super::store::Store;
use super::store::chain::{ChainKeep, chain_window, keep};
use super::store::db::price_places;

/// A `chains` body's rows completed together ([`option_model::complete_all`]), and its `spot` the
/// price their figures are at, as it was where they have none; a row of another shape is left as
/// it is.
pub(crate) fn complete_chain(body: &mut Value, now: jiff::Timestamp) {
    let spot = serde_json::from_value(body["spot"].clone()).ok().flatten();
    let Some(rows) = body["rows"].as_array_mut() else {
        return;
    };
    let (slots, mut typed): (Vec<&mut Value>, Vec<ChainRow>) = rows
        .iter_mut()
        .filter_map(|slot| {
            let row = ChainRow::deserialize(&*slot).ok()?;
            Some((slot, row))
        })
        .unzip();
    let priced = option_model::complete_all(&mut typed, spot, now).or(spot);
    for (slot, row) in slots.into_iter().zip(typed) {
        if let Ok(completed) = serde_json::to_value(row) {
            *slot = completed;
        }
    }
    if priced != spot
        && let Ok(priced) = serde_json::to_value(priced)
    {
        body["spot"] = priced;
    }
}

/// A `chains` part's body as a chain batch, the shape a replay's chain read
/// answers, its rows' IV and greeks [`model_places`]d. A vendor's chain is first held where a replay reads it
/// ([`Store::put_chain`]): read at now, when a row quotes a bid or ask; over
/// a `span` (`[from, to]` UTC seconds), whole. A failed write is logged,
/// never the read's refusal.
///
/// # Errors
/// `NotServed` for a body that is no `Chain`, or a span's chain stamped
/// outside it, so a source that ignores spans never answers a past ask with
/// now; a row no chain column carries.
pub(super) fn chain_part(
    mut part: Part,
    span: Option<(i64, i64)>,
    store: &Store,
    keep: &ChainKeep,
) -> Result<Part, ReadError> {
    let body = match std::mem::replace(&mut part.rows, Rows::Native(Vec::new())) {
        Rows::Native(mut bodies) if bodies.len() == 1 => bodies.remove(0),
        _ => Value::Null,
    };
    let not_served = |reason: String| ReadError::NotServed {
        tried: Vec::new(),
        product: DataProduct::Chains,
        class: part.class,
        skipped: Vec::new(),
        reason,
    };
    let mut chain: Chain = serde_json::from_value(body)
        .map_err(|e| not_served(format!("a chain body that is no Chain: {e}")))?;
    chain.rows.iter_mut().for_each(model_places);
    if span.is_some() && !holds(&chain, span) {
        let provider = part.provider.map_or("the source", ProviderId::wire);
        return Err(not_served(format!(
            "{provider} serves no chain as of the span"
        )));
    }
    if part.source == Source::Vendor
        && holds(&chain, span)
        && let Some(underlying) = &part.symbol
        && let Err(why) = store.put_chain(&chain, underlying)
    {
        log::warn!("hub: a {} chain was not held ({why})", chain.underlying);
    }
    let meta = ChainMeta {
        underlying: taji_brokerage::chain::bare_underlying(
            &part.symbol.as_ref().map(Subject::key).unwrap_or_default(),
        ),
        provider: part.provider,
        snapshot_dt: chain.ts.as_microsecond(),
        // The door's spot has always been the f64's shortest decimal.
        spot: chain
            .spot
            .and_then(|spot| spot.to_f64())
            .and_then(taji_types::px::from_f64),
        expiries: chain.expiries,
        feed: chain.feed,
    };
    let batch = batch(meta, chain.rows, keep)?;
    part.count = batch.num_rows();
    part.rows = Rows::Batch(batch);
    Ok(part)
}

/// Whether a vendor's `chain` is held: read at now, when a row quotes a bid or ask;
/// over a span, when stamped inside it.
fn holds(chain: &Chain, span: Option<(i64, i64)>) -> bool {
    match span {
        None => chain
            .rows
            .iter()
            .any(|r| r.bid.is_some() || r.ask.is_some()),
        Some((from, to)) => (from..=to).contains(&chain.ts.as_second()),
    }
}

/// What [`chain_part`] holds of a replayed `body`, the figures a live read's.
///
/// # Errors
/// A body that is no `Chain`.
pub(super) fn held_chain(
    mut body: Value,
    span: Option<(i64, i64)>,
) -> Result<Option<Chain>, String> {
    if span.is_none() {
        let stamp = stamp_of(&body);
        complete_chain(&mut body, stamp);
    }
    let mut chain: Chain = serde_json::from_value(body).map_err(|e| e.to_string())?;
    chain.rows.iter_mut().for_each(model_places);
    Ok(holds(&chain, span).then_some(chain))
}

/// The instant a chain `body` is stamped, what its figures are computed at so a
/// replay computes the same; now for a body with no stamp.
pub(crate) fn stamp_of(body: &Value) -> jiff::Timestamp {
    serde_json::from_value(body["ts"].clone()).unwrap_or_else(|_| taji_types::clock::now())
}

/// `row`'s IV and greeks, model outputs from every source, at the store's
/// places ([`price_places`]): a chain served fresh and the one held are the
/// same figures.
pub(super) fn model_places(row: &mut ChainRow) {
    for v in [
        &mut row.iv,
        &mut row.bid_iv,
        &mut row.ask_iv,
        &mut row.delta,
        &mut row.gamma,
        &mut row.theta,
        &mut row.vega,
        &mut row.rho,
    ] {
        *v = v.map(price_places);
    }
}

/// `keep` of an ask's `words`, so a bad word refuses before any vendor call.
///
/// # Errors
/// `BadAsk` for a malformed `strike_sd` or `spread_pct`.
pub fn keep_of(words: &BTreeMap<String, String>) -> Result<ChainKeep, ReadError> {
    chain_window(words, None, taji_types::clock::now().as_second())
        .map(|window| window.keep)
        .map_err(|reason| ReadError::BadAsk { reason })
}

/// The one seam every chain read crosses: `rows` [`keep`]-cut, `meta`'s
/// expiries given their `atm_strike`, then the chain batch.
///
/// # Errors
/// A row no chain column carries, as the vendor's data refused.
pub fn batch(
    mut meta: ChainMeta,
    rows: Vec<ChainRow>,
    keep_words: &ChainKeep,
) -> Result<RecordBatch, ReadError> {
    let rows = keep(rows, meta.spot, keep_words);
    meta.expiries = with_atm(meta.expiries, &rows, meta.spot);
    let provider = meta.provider;
    chain_batch(meta, &rows).map_err(|e| super::read::unpriced(provider, e))
}

/// Each leg's unquoted row, in leg order.
///
/// # Errors
/// `BadAsk` for a leg that is no option contract.
pub(crate) fn listings(legs: &[Leg]) -> Result<Vec<ChainRow>, ReadError> {
    legs.iter()
        .map(|leg| {
            let id = leg.instrument.id();
            let row = match &leg.instrument {
                Instrument::Option {
                    root: underlying, ..
                } => ChainRow::listing(underlying_of(underlying), &id),
                _ => None,
            };
            row.ok_or_else(|| ReadError::BadAsk {
                reason: format!("{id} is no option contract"),
            })
        })
        .collect()
}

/// The listing of the other right at the strike and expiry of each of `listed` a chain read at `now`
/// prices by parity ([`option_model::by_parity`]), none `listed` holds.
pub(crate) fn counterparts(listed: &[ChainRow], now: jiff::Timestamp) -> Vec<ChainRow> {
    let mut found: Vec<ChainRow> = Vec::new();
    for row in listed.iter().filter(|r| option_model::by_parity(r, now)) {
        let right = match row.right {
            OptionRight::Call => OptionRight::Put,
            OptionRight::Put => OptionRight::Call,
        };
        let other = Instrument::Option {
            root: row.root.clone(),
            expiry: row.expiry,
            strike: row.strike,
            right,
        };
        let contract = other.id();
        if (listed.iter().chain(&found)).all(|r| r.contract != contract) {
            found.push(ChainRow {
                contract,
                right,
                ..row.clone()
            });
        }
    }
    found
}

/// A leg set nothing prices, in `detail`'s words.
pub(crate) fn no_source(detail: String) -> ReadError {
    ReadError::NotServed {
        tried: Vec::new(),
        product: DataProduct::Quotes,
        class: Some(InstrumentClass::Option),
        skipped: Vec::new(),
        reason: detail,
    }
}

/// [`no_source`] naming the first leg with no row, bid, ask or `ts`.
pub(crate) fn unpriced(legs: &[Leg], rows: &[ChainRow]) -> ReadError {
    let id = legs.iter().map(|leg| leg.instrument.id()).find(|id| {
        rows.iter()
            .find(|r| &r.contract == id)
            .is_none_or(|r| r.bid.is_none() || r.ask.is_none())
    });
    no_source(id.map_or_else(
        || "no provider priced the legs".into(),
        |id| format!("no provider quotes a bid and ask for {id}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }
    use rust_decimal::Decimal;

    /// The model fills what the vendor left, names it, and touches nothing
    /// else; a row with no σ to read or solve stays bare.
    #[test]
    fn a_chain_row_is_completed_where_the_vendor_is_silent() {
        let d = |n: i64| Some(Decimal::new(n, 4));
        let mut greeked = ChainRow::listing("AAPL", "AAPL261120C00250000").unwrap();
        greeked.mid = Some(Decimal::new(1050, 2));
        (greeked.iv, greeked.delta, greeked.gamma) = (d(2500), d(5500), d(150));
        (greeked.theta, greeked.vega, greeked.rho) = (d(-1200), d(3100), d(1400));
        let mut full = greeked.clone();
        (full.theo, full.std_dev) = (d(105_000), d(120_000));
        full.breakeven = Some(Decimal::new(26_050, 2));
        full.probability = Some(taji_brokerage::chain::Probability {
            itm: d(5000),
            otm: d(5000),
            be: d(4000),
            itm_iv: d(5000),
            otm_iv: d(5000),
            be_iv: d(4000),
            be_short_iv: d(6000),
        });
        let bare = ChainRow::listing("AAPL", "AAPL261120P00250000").unwrap();
        let mut body = serde_json::json!({
            "spot": "250.00",
            "rows": [greeked, full, bare],
        });
        complete_chain(&mut body, "2026-10-10T15:00:00Z".parse().unwrap());
        let rows: Vec<ChainRow> = serde_json::from_value(body["rows"].clone()).unwrap();
        assert_eq!(
            rows[0].computed,
            ["theo", "std_dev", "probability", "breakeven"]
        );
        assert_eq!(
            (rows[0].iv, rows[0].delta, rows[0].gamma),
            (greeked.iv, greeked.delta, greeked.gamma)
        );
        assert_eq!(
            (rows[0].theta, rows[0].vega, rows[0].rho),
            (greeked.theta, greeked.vega, greeked.rho)
        );
        assert!(rows[0].theo.is_some() && rows[0].std_dev.is_some());
        let p = rows[0].probability.clone().unwrap();
        assert!(p.itm.is_none() && p.itm_iv.is_some() && p.be_iv.is_some());
        assert!(p.be_short_iv.is_some());
        assert_eq!(rows[1], full);
        assert!(rows[2].computed.is_empty());
        assert_eq!(rows[2].theo, None);
    }

    /// `contract` quoted a nickel either side of `mid` cents, its vendor's IV and delta stated.
    fn quoted(contract: &str, mid: i64) -> ChainRow {
        let mut row = ChainRow::listing("SPX", contract).unwrap();
        row.bid = Some(Decimal::new(mid - 5, 2));
        row.ask = Some(Decimal::new(mid + 5, 2));
        (row.iv, row.delta) = (Some(Decimal::new(63, 3)), Some(Decimal::new(795, 3)));
        row.with_mid()
    }

    /// `rows` completed at `now` off a spot of 7349.16, and the spot the chain then states.
    fn completed(rows: &[ChainRow], now: &str) -> (Vec<ChainRow>, Decimal) {
        let mut body = serde_json::json!({ "spot": "7349.16", "rows": rows });
        complete_chain(&mut body, now.parse().unwrap());
        (
            serde_json::from_value(body["rows"].clone()).unwrap(),
            serde_json::from_value(body["spot"].clone()).unwrap(),
        )
    }

    fn near(got: Option<Decimal>, want: f64, tol: f64) {
        let got = got.and_then(|v| v.to_f64()).expect("a figure");
        assert!((got - want).abs() < tol, "{got} vs {want}");
    }

    /// 03:11 ET, SPX shut at 7349.16 the evening before. The mids are Black-Scholes at 7332.75, σ
    /// 0.174, 4.34% and 12h49m, to the cent, and each delta N(d1) or N(d1) - 1 there. 7345's put
    /// is 3.00 rich, which moves that strike's parity and not the median.
    #[test]
    fn an_index_chain_quoted_while_the_index_is_shut_is_priced_at_the_parity_spot() {
        let strikes = [
            (7325, 2384, 1562, 0.5682),
            (7330, 2111, 1789, 0.5276),
            (7335, 1859, 2037, 0.4867),
            (7340, 1627, 2305, 0.4460),
            (7345, 1415, 2894, 0.4059),
        ];
        let rows: Vec<ChainRow> = (strikes.iter())
            .flat_map(|(k, call, put, _)| {
                [
                    quoted(&format!("SPXW261222C0{k}000"), *call),
                    quoted(&format!("SPXW261222P0{k}000"), *put),
                ]
            })
            .collect();
        let (rows, spot) = completed(&rows, "2026-12-22T08:11:00Z");
        near(Some(spot), 7332.75, 0.02);
        for (pair, (k, .., delta)) in rows.chunks(2).zip(strikes).take(4) {
            for (row, delta) in pair.iter().zip([delta, delta - 1.0]) {
                near(row.iv, 0.174, 0.0005);
                near(row.delta, delta, 0.001);
                for name in ["iv", "delta", "probability"] {
                    assert!(row.computed.contains(&name.to_string()), "{k} {name}");
                }
            }
        }
        // N(d2) of the 7335 call.
        let itm = rows[4].probability.as_ref().and_then(|p| p.itm_iv);
        near(itm, 0.4841, 0.001);
    }

    /// A call at one strike and a put at another imply no underlying price: no figure is served,
    /// the vendor's off the stale spot neither.
    #[test]
    fn an_index_chain_with_no_strike_quoted_both_ways_overnight_has_no_figures() {
        let rows = [
            quoted("SPXW261222C07335000", 1859),
            quoted("SPXW261222P07340000", 2305),
        ];
        let (rows, spot) = completed(&rows, "2026-12-22T08:11:00Z");
        assert_eq!(spot, Decimal::new(734_916, 2));
        for row in rows {
            assert_eq!((row.iv, row.bid_iv, row.delta), (None, None, None));
            assert_eq!((row.theo, row.std_dev, row.probability), (None, None, None));
            assert_eq!(row.computed, ["breakeven"]);
        }
    }

    /// The index's own print prices its options in session and those quoted by its 16:10 ET close,
    /// and a stock option's hours are its stock's: the vendor's figures and spot stand.
    #[test]
    fn a_chain_no_newer_than_its_underlyings_print_keeps_its_spot() {
        let pair = |contract: &str, ts: Option<&str>| {
            let of = |right: &str, mid| {
                let mut row = quoted(&contract.replace('_', right), mid);
                row.ts = ts.map(|ts| ts.parse().unwrap());
                row
            };
            [of("C", 1859), of("P", 2037)]
        };
        let night = "2026-12-22T08:11:00Z";
        for (rows, now) in [
            (pair("SPXW261222_07335000", None), "2026-12-22T15:00:00Z"),
            (
                pair("SPXW261222_07335000", Some("2026-12-21T21:09:00Z")),
                night,
            ),
            (pair("SPY261222_07335000", None), night),
        ] {
            let (after, spot) = completed(&rows, now);
            assert_eq!(spot, Decimal::new(734_916, 2));
            for (row, was) in after.iter().zip(&rows) {
                assert_eq!((row.iv, row.delta), (was.iv, was.delta), "{}", row.contract);
                assert!(row.theo.is_some(), "{}", row.contract);
            }
        }
        // VIX's options are priced off its futures, which trade then.
        let rows = pair("VIXW261222_00020000", None);
        let (after, spot) = completed(&rows, night);
        assert_eq!(spot, Decimal::new(734_916, 2));
        assert_eq!((after[0].iv, after[0].delta), (rows[0].iv, rows[0].delta));
    }

    /// A Schwab SPY chain part off `source` of one call, `rows` false none.
    fn spy_part(source: Source, rows: bool) -> Part {
        let row = ChainRow {
            bid: Some(Decimal::from(2)),
            ..ChainRow::listing("SPY", "SPY   240119C00470000").unwrap()
        };
        let chain = Chain {
            underlying: "SPY".into(),
            provider: taji_schwab::provider(),
            spot: Some(Decimal::from(470)),
            ts: jiff::Timestamp::from_second(1_704_207_600).unwrap(),
            expiries: Vec::new(),
            rows: if rows { vec![row] } else { Vec::new() },
            warnings: Vec::new(),
            feed: None,
        };
        Part {
            tried: Vec::new(),
            symbol: Some(spy()),
            class: Some(InstrumentClass::Option),
            provider: Some(taji_schwab::provider()),
            source,
            fetched_at_utc: None,
            through_utc: None,
            count: 1,
            clamped: false,
            rows: Rows::Native(vec![serde_json::to_value(chain).unwrap()]),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        }
    }

    /// The feed a vendor's chain body names rides the part's rows.
    #[test]
    fn a_chains_feed_rides_its_part() {
        let mut part = spy_part(Source::Store, true);
        if let Rows::Native(bodies) = &mut part.rows {
            bodies[0]["feed"] = "indicative".into();
        }
        let tmp = tempfile::tempdir().unwrap();
        let part = chain_part(
            part,
            None,
            &Store::new(tmp.path().to_path_buf()),
            &ChainKeep::default(),
        )
        .unwrap();
        let Rows::Batch(batch) = part.rows else {
            panic!("not a chain");
        };
        assert_eq!(
            taji_brokerage::read::meta::of(&batch, taji_brokerage::read::meta::FEED),
            Some("indicative")
        );
    }

    /// Whether `chain_part` of `part`, at now or over `span`, held a SPY day.
    fn holds(part: Part, span: Option<(i64, i64)>) -> Result<bool, ReadError> {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        chain_part(part, span, &store, &ChainKeep::default())?;
        store.settled().expect("landed");
        Ok(super::super::store::chain_day(&store.root, &spy(), "2024-01-02").is_some())
    }

    /// A vendor's chain answers its read while the writer is held: the hold of
    /// it queues behind the held write.
    #[test]
    fn a_chain_read_that_fetches_answers_while_a_write_is_held() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let release = crate::hub::fake::hold_writer(&store);
        let (done, answered) = std::sync::mpsc::channel();
        let reader = store.clone();
        let reading = std::thread::spawn(move || {
            let part = spy_part(Source::Vendor, true);
            let _ = done.send(chain_part(part, None, &reader, &ChainKeep::default()));
        });
        let read = answered
            .recv_timeout(crate::hub::fake::HANG)
            .expect("the read waited on the writer");
        release.send(()).expect("the writer waits");
        reading.join().expect("the reader");
        let part = read.expect("the chain answers");
        assert_eq!(part.count, 1);
        store.settled().expect("landed");
        assert!(super::super::store::chain_day(&store.root, &spy(), "2024-01-02").is_some());
    }

    /// `part` with its one row's bid dropped: a listing.
    fn unquoted(mut part: Part) -> Part {
        if let Rows::Native(bodies) = &mut part.rows {
            bodies[0]["rows"][0]["bid"] = Value::Null;
        }
        part
    }

    /// A chain read at now is held only off the vendor and quoted: never a
    /// stored answer read back, an empty chain, or a listing.
    #[test]
    fn a_now_chain_is_held_only_when_quoted() {
        let held = |part| holds(part, None).unwrap();
        assert!(held(spy_part(Source::Vendor, true)));
        assert!(!held(spy_part(Source::Store, true)));
        assert!(!held(spy_part(Source::Vendor, false)));
        assert!(!held(unquoted(spy_part(Source::Vendor, true))));
    }

    /// A span's chain is held whole, a listing too, when its `ts` lies in the
    /// span; stamped outside it, it is `NotServed`.
    #[test]
    fn a_spans_chain_is_held_whole_inside_it_and_refused_outside() {
        let ts = 1_704_207_600;
        let listing = || unquoted(spy_part(Source::Vendor, true));
        assert!(holds(listing(), Some((ts - 60, ts))).unwrap());
        let refused = holds(listing(), Some((ts + 1, ts + 86_400)));
        assert!(
            matches!(&refused, Err(ReadError::NotServed { reason, .. }) if reason == "schwab serves no chain as of the span"),
            "{refused:?}"
        );
    }

    /// A source's 16-place IV is served fresh at 9 places, half to even, as
    /// the store holds it.
    #[test]
    fn a_fresh_iv_is_the_held_one() {
        let mut part = spy_part(Source::Vendor, true);
        if let Rows::Native(bodies) = &mut part.rows {
            bodies[0]["rows"][0]["iv"] = "0.2500000004123456".into();
            bodies[0]["rows"][0]["delta"] = "-0.4999999996".into();
        }
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let part = chain_part(part, None, &store, &ChainKeep::default()).unwrap();
        let Rows::Batch(batch) = part.rows else {
            panic!("not a chain");
        };
        let fresh = taji_brokerage::read::chain_rows(&batch).unwrap();
        store.settled().expect("landed");
        let held = super::super::store::chain_day(&store.root, &spy(), "2024-01-02").unwrap();
        let held = super::super::store::read_chain(
            &store.root,
            &held.id,
            "2024-01-02",
            0,
            i64::MAX,
            i64::MAX,
        )
        .unwrap();
        assert_eq!(fresh[0].iv, Some(Decimal::new(250_000_000, 9)));
        assert_eq!(fresh[0].delta, Some(Decimal::new(-500_000_000, 9)));
        assert_eq!(
            (fresh[0].iv, fresh[0].delta),
            (held[0].2.row.iv, held[0].2.row.delta)
        );
    }

    /// A source answering a body that is no chain is `NotServed`.
    #[test]
    fn a_body_that_is_no_chain_is_not_served() {
        let mut part = spy_part(Source::Vendor, true);
        part.rows = Rows::Native(vec![serde_json::json!({"rows": [], "count": 0})]);
        let tmp = tempfile::tempdir().unwrap();
        let refused = chain_part(
            part,
            None,
            &Store::new(tmp.path().to_path_buf()),
            &ChainKeep::default(),
        );
        assert!(
            matches!(&refused, Err(ReadError::NotServed { reason, .. }) if reason.starts_with("a chain body that is no Chain")),
            "{refused:?}"
        );
    }
}
