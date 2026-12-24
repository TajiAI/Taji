//! Robinhood's reads, shared by both of its transports, agentic's tool calls
//! and web's REST `GET`s, which answer the same bodies: the tool frame's
//! vocabulary and error ([`frame`]), the body decoders ([`market`],
//! [`earnings`]), the row mappers ([`reference_rows`] and the point quotes
//! below) and one chain read composed over either ([`chain`]). It registers
//! nothing and does no I/O of its own.

#![forbid(unsafe_code)]

pub mod chain;
pub mod earnings;
pub mod frame;
pub mod market;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference;
use taji_plugin::vendor::brokerage::{
    DataProduct, InstrumentClass, ProviderId, QuoteTick, Subject,
};
use taji_plugin::vendor::ticks as stream;
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Pair, VendorError};

/// The reads its `details_rows` maps.
pub const DETAILS_FROM: &[DataProduct] = &[
    DataProduct::Instrument,
    DataProduct::Fundamentals,
    DataProduct::Earnings,
];

/// `item` as robinhood-agentic's tools name it: its key, a crypto pair
/// dashed (`BTC-USD`); `None` for an item of no instrument class.
pub fn spell(item: &Subject) -> Option<String> {
    match item.class()? {
        InstrumentClass::Crypto => Some(item.key().replace('/', "-")),
        _ => Some(item.key()),
    }
}

/// One point or polled quote row (`market::*_quote`, the poll's) as `symbol`'s
/// pair off `provider` taken at `now`: a stock's or a pair's a [`quote_row`]; an option's book, no print,
/// at its `ts_utc` (`updated_at`), a `0` side no side, with its previous close
/// but an interpolated one, which no trade set; an index's `value` its print at
/// its `ts_utc` (`venue_timestamp`), no book.
pub fn point_row(
    (symbol, class, provider): (&str, InstrumentClass, ProviderId),
    row: &Value,
    now: i64,
) -> Pair {
    let num = |key: &str| px::from_json(&row[key]);
    let of = (symbol, class, provider);
    let times = (row["ts_utc"].as_i64().map(|s| s * 1_000_000_000), now);
    match class {
        InstrumentClass::Option => {
            let side = |key| num(key).filter(|p| !p.is_zero());
            let book = [side("bid"), side("ask"), num("bid_size"), num("ask_size")];
            let quote = stream::quote_tick(of, book, times, None)
                .filter(|q| q.bid_price.is_some() || q.ask_price.is_some())
                .and_then(|quote| {
                    let close = num("previous_close")
                        .filter(|_| row["previous_close_interpolated"] != true);
                    QuoteTick::with_day(Some(quote), of, [close, None, None], now, None)
                });
            (quote, None)
        }
        InstrumentClass::Index => {
            let trade =
                num("value").and_then(|price| stream::trade_tick(of, (price, None), times, None));
            (None, trade)
        }
        _ => quote_row(of, row, now),
    }
}

/// One polled quote row (`market::equity_quote_row`, `crypto_quote_row`) as
/// `symbol`'s pair off `provider` taken at `now`: the last trade at its venue time (the
/// regular or the extended last, whichever is newer), the book at the later of
/// its bid and ask times, with its previous close. One a split or dividend
/// has since moved (`adjusted_previous_close` differs) is no base for today's
/// change and is left out.
pub fn quote_row(
    (symbol, class, provider): (&str, InstrumentClass, ProviderId),
    row: &Value,
    now: i64,
) -> Pair {
    let num = |key: &str| px::from_json(&row[key]);
    let ns = |at: Option<i64>| at.map(|s| s * 1_000_000_000);
    let of = (symbol, class, provider);
    let quoted = row["bid_at_utc"].as_i64().max(row["ask_at_utc"].as_i64());
    let book = [num("bid"), num("ask"), None, None];
    let close = num("previous_close")
        .filter(|close| num("adjusted_previous_close").is_none_or(|adjusted| adjusted == *close));
    let day = [close, None, None];
    let quote = stream::quote_tick(of, book, (ns(quoted), now), None);
    let quote = QuoteTick::with_day(quote, of, day, now, None);
    let (regular, extended) = (
        (num("last_trade_price"), row["last_trade_at_utc"].as_i64()),
        (
            num("last_extended_price"),
            row["last_extended_at_utc"].as_i64(),
        ),
    );
    let (price, at) = match (regular, extended) {
        ((_, regular_at), (Some(price), Some(at))) if Some(at) > regular_at => {
            (Some(price), Some(at))
        }
        _ => regular,
    };
    let trade = price.and_then(|price| stream::trade_tick(of, (price, None), (ns(at), now), None));
    (quote, trade)
}

/// `get/earnings`' rows: the quarters with an announcement date, ascending,
/// EPS as the decoded decimal's text.
pub fn earnings_json(answer: &earnings::EarningsAnswer) -> Vec<Value> {
    let mut rows: Vec<Value> = answer
        .rows
        .iter()
        .filter_map(|row| {
            let report = row.report.as_ref()?;
            let day = report
                .date
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .ok()?;
            Some(json!({
                "ts_utc": day.timestamp().as_second(),
                "symbol": row.symbol,
                "year": row.year,
                "quarter": row.quarter,
                "date": report.date.to_string(),
                "timing": report.timing,
                "verified": report.verified,
                "eps_estimate": row.eps_estimate.map(|eps| eps.to_string()),
                "eps_actual": row.eps_actual.map(|eps| eps.to_string()),
            }))
        })
        .collect();
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    rows
}

/// Where [`earnings_json`]'s `rows` reach back to when `from` precedes them:
/// Robinhood answers its last 8 quarters whatever the span, so the first one's
/// date is the start of what it can hold (`reach_utc`, before which
/// [`crate::hub::products::serve_range`] claims nothing).
///
/// # Errors
/// [`VendorError::NoSource`] where the symbol has no dated quarter.
pub fn earnings_reach(rows: &[Value], from: Option<i64>) -> Result<Option<i64>, VendorError> {
    let first = rows.first().and_then(|first| first["ts_utc"].as_i64());
    match (from, first) {
        (None, _) => Ok(None),
        (Some(from), Some(first)) => Ok((from < first).then_some(first)),
        (Some(_), None) => Err(VendorError::NoSource(
            "robinhood holds no earnings for this symbol".into(),
        )),
    }
}

// Pure mappers from the vendor's tool frame (`result.structuredContent.data`)
// to `reference` rows, each figure read off decimal text. Every figure here
// but `earnings` is a now answer, so `knowable_utc` is `first_seen`;
// `earnings_rows` reads [`earnings_json`]'s rows.

pub mod reference_rows {
    use super::{
        DataProduct, Decimal, InstrumentClass, NaiveDate, ProviderId, Subject, Value, json,
        reference,
    };

    /// A tool frame's `data`, else the value itself: web's REST body is that
    /// `data`.
    fn frame_data(frame: &Value) -> &Value {
        frame
            .pointer("/result/structuredContent/data")
            .unwrap_or(frame)
    }

    fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
        v[key].as_array().map_or(&[], Vec::as_slice)
    }

    fn word(v: &Value) -> Option<String> {
        v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
    }

    fn dec(v: &Value) -> Option<Decimal> {
        match v {
            Value::String(s) => s.parse().ok(),
            Value::Number(n) => n
                .as_i64()
                .map(Decimal::from)
                .or_else(|| n.as_u64().map(Decimal::from)),
            _ => None,
        }
    }

    /// A figure the venue prints as a string, `1.0186e+08` included.
    fn scientific(v: &Value) -> Option<Decimal> {
        let s = v.as_str()?;
        s.parse().or_else(|_| Decimal::from_scientific(s)).ok()
    }

    use super::market::equity_tradable;

    /// A stated halt ([`super::market::halt_stated`]), inside its start and
    /// end where the venue states them; a missing bound is open on that side.
    fn equity_halted(r: &Value, now: i64) -> bool {
        let second = |key: &str| {
            r[key]
                .as_str()?
                .parse::<jiff::Timestamp>()
                .ok()
                .map(jiff::Timestamp::as_second)
        };
        super::market::halt_stated(r)
            && second("internal_halt_start_time").is_none_or(|s| s <= now)
            && second("internal_halt_end_time").is_none_or(|e| now < e)
    }

    fn day(v: &Value) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(v.as_str()?, "%Y-%m-%d").ok()
    }

    fn whole(v: &Value) -> Option<i64> {
        v.as_i64()
    }

    /// `get_equity_tradability` or `get_currency_pairs` results as `instrument`
    /// rows; a row without a symbol is dropped. A pair is the item its asset
    /// and quote codes name (`BTC/USD`), since its symbol (`BTC-USD`) is no
    /// crypto item.
    pub fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
        let at = reference::knowable(None, None, first_seen);
        list(frame_data(raw), "results")
            .iter()
            .filter_map(|r| {
                let symbol = word(&r["symbol"])?;
                let row = reference::instrument::Row {
                    symbol,
                    knowable_utc: at,
                    ..Default::default()
                };
                Some(if r.get("asset_currency").is_some() {
                    let codes = (r["asset_currency"]["code"].as_str())
                        .zip(r["quote_currency"]["code"].as_str());
                    reference::instrument::Row {
                        item: codes
                            .and_then(|(asset, quote)| {
                                Subject::of_row(
                                    InstrumentClass::Crypto,
                                    &format!("{asset}/{quote}"),
                                )
                                .ok()
                            })
                            .map(|item| item.to_string())
                            .unwrap_or_default(),
                        class: Some("crypto".into()),
                        currency: word(&r["quote_currency"]["code"]),
                        tick_size: dec(&r["min_order_price_increment"]),
                        quantity_step: dec(&r["min_order_quantity_increment"]),
                        min_quantity: dec(&r["min_order_size"]),
                        halted: super::market::pair_halted(r),
                        tradable: r["tradability"].as_str().map(|t| {
                            t == "tradable" && super::market::pair_halted(r) != Some(true)
                        }),
                        ..row
                    }
                } else {
                    let tradable = |key: &str| r[key].as_str().map(|t| t == "tradable");
                    reference::instrument::Row {
                        class: Some("equity".into()),
                        tradable: equity_tradable(r),
                        shortable: tradable("short_selling_tradability"),
                        fractionable: tradable("fractional_tradability"),
                        halted: Some(equity_halted(r, first_seen)),
                        ..row
                    }
                })
            })
            .collect()
    }

    /// `search`'s three lists as `provider`'s `search` rows.
    pub fn search_rows(
        raw: &Value,
        first_seen: i64,
        provider: ProviderId,
    ) -> Vec<reference::search::Row> {
        let at = reference::knowable(None, None, first_seen);
        let data = frame_data(raw);
        [
            ("results", "equity"),
            ("currency_pairs", "crypto"),
            ("market_indexes", "index"),
        ]
        .into_iter()
        .flat_map(|(key, class)| list(data, key).iter().map(move |r| (class, r)))
        .filter_map(|(class, r)| {
            Some(reference::search::Row {
                symbol: word(&r["symbol"])?,
                knowable_utc: at,
                provider: Some(provider.wire().into()),
                name: word(&r["name"]),
                class: Some(class.into()),
                ..Default::default()
            })
        })
        .collect()
    }

    fn slot(rows: &mut Vec<reference::details::Row>, symbol: String, knowable_utc: i64) -> usize {
        rows.iter()
            .position(|r| r.symbol == symbol)
            .unwrap_or_else(|| {
                let row = reference::details::Row {
                    symbol,
                    knowable_utc,
                    ..Default::default()
                };
                rows.push(row);
                rows.len() - 1
            })
    }

    /// The tool frames a stored `product` body carries, as the mappers read
    /// them: an `instrument` body's rows' `raw` as one `results` frame, any
    /// other's frames under `vendor`.
    pub fn frames(product: DataProduct, body: &Value) -> Vec<Value> {
        if product == DataProduct::Instrument {
            let raws: Vec<Value> = (body["rows"].as_array().into_iter().flatten())
                .map(|row| row["raw"].clone())
                .collect();
            return vec![json!({ "results": raws })];
        }
        body["vendor"].as_array().cloned().unwrap_or_default()
    }

    /// [`details_rows`] off stored bodies, each `(product, body)` of
    /// [`super::DETAILS_FROM`]: each product's first frame ([`frames`]) at
    /// once, known from `first_seen`.
    pub fn details_of(
        answered: &[(DataProduct, Value)],
        first_seen: i64,
    ) -> Vec<reference::details::Row> {
        let first = |product: DataProduct| {
            (answered.iter())
                .filter(|(p, _)| *p == product)
                .flat_map(|(_, body)| frames(product, body))
                .next()
                .unwrap_or_default()
        };
        let frame = json!({
            "tradability": first(DataProduct::Instrument),
            "fundamentals": first(DataProduct::Fundamentals),
            "earnings": first(DataProduct::Earnings),
        });
        details_rows(&frame, first_seen)
    }

    /// One `details` row per symbol over `{tradability, fundamentals, earnings}`,
    /// each the tool's frame and any one absent. `next_earnings` is the first
    /// report on or after `first_seen`'s New York date.
    pub fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
        let at = reference::knowable(None, None, first_seen);
        let mut rows: Vec<reference::details::Row> = Vec::new();
        for r in list(frame_data(&raw["tradability"]), "results") {
            let Some(symbol) = word(&r["symbol"]) else {
                continue;
            };
            let i = slot(&mut rows, symbol, at);
            let tradable = |key: &str| r[key].as_str().map(|t| t == "tradable");
            let row = &mut rows[i];
            row.name = word(&r["name"]);
            row.country = word(&r["country"]);
            row.tradable = equity_tradable(r);
            row.shortable = tradable("short_selling_tradability");
            row.fractionable = tradable("fractional_tradability");
        }
        for r in list(frame_data(&raw["fundamentals"]), "results") {
            let Some(symbol) = word(&r["symbol"]) else {
                continue;
            };
            let i = slot(&mut rows, symbol, at);
            let row = &mut rows[i];
            row.sector = word(&r["sector"]);
            row.industry = word(&r["industry"]);
            row.description = word(&r["description"]);
            row.ceo = word(&r["ceo"]);
            row.headquarters = match (
                word(&r["headquarters_city"]),
                word(&r["headquarters_state"]),
            ) {
                (Some(city), Some(state)) => Some(format!("{city}, {state}")),
                (one, other) => one.or(other),
            };
            row.employees = whole(&r["num_employees"]);
            row.founded_year = whole(&r["year_founded"]);
            row.market_cap = dec(&r["market_cap"]);
            row.pe = dec(&r["pe_ratio"]);
            row.pb = dec(&r["pb_ratio"]);
            row.shares_outstanding = dec(&r["shares_outstanding"]);
            row.float = dec(&r["float"]);
            row.high_52w = dec(&r["high_52_weeks"]);
            row.low_52w = dec(&r["low_52_weeks"]);
            row.high_52w_date = day(&r["high_52_weeks_date"]);
            row.low_52w_date = day(&r["low_52_weeks_date"]);
            row.avg_volume_2w = dec(&r["average_volume_2_weeks"]);
            row.avg_volume_30d = dec(&r["average_volume_30_days"]);
            row.dividend_yield = dec(&r["dividend_yield"]);
            row.dividend_per_share = dec(&r["dividend_per_share"]);
            row.ex_dividend_date = day(&r["ex_dividend_date"]);
        }
        let today = jiff::tz::TimeZone::get("America/New_York")
            .ok()
            .zip(jiff::Timestamp::from_second(first_seen).ok())
            .map(|(tz, t)| t.to_zoned_datetime(tz).date());
        if let (Some(today), Ok(answer)) =
            (today, crate::earnings::decode_earnings(&raw["earnings"]))
        {
            for row in &mut rows {
                let next = answer
                    .rows
                    .iter()
                    .filter(|e| e.symbol == row.symbol)
                    .filter_map(|e| e.report.as_ref())
                    .map(|report| report.date)
                    .filter(|date| *date >= today)
                    .min();
                row.next_earnings = next.and_then(|d| {
                    NaiveDate::from_ymd_opt(
                        d.year().into(),
                        u32::try_from(d.month()).ok()?,
                        u32::try_from(d.day()).ok()?,
                    )
                });
            }
        }
        rows
    }

    /// A ratings frame (`get_equity_analyst_ratings`) as `analyst` rows per
    /// symbol: the mean, high and low target and the buy, hold and sell
    /// counts, knowable at the ratings' `updated_at`; an equity fundamentals frame as one `float` row per
    /// symbol, knowable when fetched. `shares_outstanding` is not float. A
    /// financials frame (`get_financials`) as `income` rows, a revenue, gross
    /// profit and net income line per fiscal period, knowable when fetched (it
    /// states no filing date); its `net_margin` is the kernel's to derive.
    pub fn fundamentals_rows(raw: &Value, first_seen: i64) -> Vec<reference::fundamentals::Row> {
        use reference::{FundamentalKind, Line, Period};
        let mut out = Vec::new();
        for result in list(frame_data(raw), "results") {
            let Some(symbol) = word(&result["symbol"]) else {
                continue;
            };
            let row = |kind, line: Line, value, at| reference::fundamentals::Row {
                symbol: symbol.clone(),
                knowable_utc: at,
                kind: Some(kind),
                period: Some(Period::Snapshot),
                line: Some(line),
                value: Some(value),
                unit: Some(line.unit()),
                ..Default::default()
            };
            let ratings = &result["ratings"];
            let stated = ratings["updated_at"]
                .as_str()
                .and_then(|t| t.parse::<jiff::Timestamp>().ok())
                .map(jiff::Timestamp::as_second);
            for (key, line) in [
                ("mean_price_target", Line::TargetPrice),
                ("high_price_target", Line::TargetHigh),
                ("low_price_target", Line::TargetLow),
                ("num_buy_ratings", Line::AnalystBuy),
                ("num_hold_ratings", Line::AnalystHold),
                ("num_sell_ratings", Line::AnalystSell),
            ] {
                if let Some(value) = dec(&ratings[key]) {
                    out.push(row(
                        FundamentalKind::Analyst,
                        line,
                        value,
                        reference::knowable(stated, None, first_seen),
                    ));
                }
            }
            if let Some(float) = dec(&result["float"]) {
                out.push(row(
                    FundamentalKind::Float,
                    Line::Float,
                    float,
                    reference::knowable(None, None, first_seen),
                ));
            }
            let period = match result["period"].as_str() {
                Some("annual") => Period::Annual,
                Some("quarterly") => Period::Quarterly,
                _ => continue,
            };
            for fin in list(result, "financials") {
                for (key, line) in [
                    ("revenue", Line::Revenue),
                    ("gross_profit", Line::GrossProfit),
                    ("net_income", Line::NetIncome),
                ] {
                    let Some(value) = dec(&fin[key]) else {
                        continue;
                    };
                    out.push(reference::fundamentals::Row {
                        period: Some(period),
                        period_end_date: day(&fin["period_end_date"]),
                        fiscal_year: whole(&fin["fiscal_year"]),
                        fiscal_quarter: whole(&fin["fiscal_quarter"]),
                        ..row(
                            FundamentalKind::Income,
                            line,
                            value,
                            reference::knowable(None, None, first_seen),
                        )
                    });
                }
            }
        }
        out
    }

    /// `run_scan`'s matches as `screener` rows ranked in the venue's order. A
    /// row's figures sit in its `columns`, each a string keyed by the scan
    /// column's display name; the default names read here (`Name`, `Last`,
    /// `Net change`, `% Change` a ratio, `Volume`), each null where the scan
    /// lacks it, so a renamed column is missed. A row whose `ticker` is
    /// empty (the guide: the scan shows no Symbol column) is named by its
    /// `instrument_id`; one with no `ticker` key is dropped.
    pub fn screener_rows(raw: &Value, first_seen: i64) -> Vec<reference::screener::Row> {
        let at = reference::knowable(None, None, first_seen);
        let result = &frame_data(raw)["result"];
        list(result, "results")
            .iter()
            .filter_map(|r| {
                let symbol = match r["ticker"].as_str()? {
                    "" => word(&r["instrument_id"])?,
                    ticker => ticker.to_string(),
                };
                Some((symbol, r))
            })
            .zip(1_i64..)
            .map(|((symbol, r), rank)| {
                let column = |name: &str| &r["columns"][name];
                reference::screener::Row {
                    rank,
                    symbol,
                    knowable_utc: at,
                    name: word(column("Name")),
                    last: scientific(column("Last")),
                    change: scientific(column("Net change")),
                    change_pct: scientific(column("% Change"))
                        .map(|ratio| ratio * Decimal::ONE_HUNDRED),
                    volume: scientific(column("Volume")),
                    ..Default::default()
                }
            })
            .collect()
    }

    /// `get_equity_price_book` as `depth` rows, one per level, best first, levels
    /// from 0. The venue states no count.
    pub fn depth_rows(raw: &Value, first_seen: i64) -> Vec<reference::depth::Row> {
        list(frame_data(raw), "books")
            .iter()
            .flat_map(|book| book_rows(book, first_seen))
            .collect()
    }

    /// One `books[]` object as [`depth_rows`] shapes it.
    pub fn book_rows(book: &Value, first_seen: i64) -> Vec<reference::depth::Row> {
        let ts_init = first_seen.saturating_mul(1_000_000_000);
        let (Some(symbol), Some(ts_event)) = (
            word(&book["symbol"]),
            book["updated_at"]
                .as_str()
                .and_then(|t| t.parse::<jiff::Timestamp>().ok())
                .and_then(|t| i64::try_from(t.as_nanosecond()).ok()),
        ) else {
            return Vec::new();
        };
        [("bid", "bids"), ("ask", "asks")]
            .into_iter()
            .flat_map(|(side, key)| {
                let symbol = symbol.clone();
                list(book, key)
                    .iter()
                    .filter_map(|l| Some((dec(&l["price"])?, l)))
                    .zip(0_i64..)
                    .map(move |((price, l), level)| reference::depth::Row {
                        symbol: symbol.clone(),
                        ts_event,
                        ts_init,
                        side: Some(side.into()),
                        level,
                        price: Some(price),
                        size: dec(&l["quantity"]),
                        ..Default::default()
                    })
            })
            .collect()
    }

    /// Each [`earnings_json`] row, known at its report instant (`am` 09:30 New
    /// York on its date, else the date's end) or when fetched if sooner: a
    /// quarter not yet reported is known as scheduled. `call_utc`, `call_url`
    /// and `report_time` are what robinhood-agentic merges off Legend's body.
    pub fn earnings_rows(raw: &Value, first_seen: i64) -> Vec<reference::earnings::Row> {
        list(raw, "rows")
            .iter()
            .filter_map(|row| {
                let report_date = day(&row["date"])?;
                let timing = match row["timing"].as_str() {
                    Some("am") => Some("bmo"),
                    Some("pm") => Some("amc"),
                    _ => None,
                };
                let stated = (timing == Some("bmo"))
                    .then(|| {
                        reference::new_york(report_date, chrono::NaiveTime::from_hms_opt(9, 30, 0)?)
                    })
                    .flatten();
                Some(reference::earnings::Row {
                    symbol: word(&row["symbol"])?,
                    knowable_utc: reference::knowable(stated, Some(report_date), first_seen)
                        .min(first_seen),
                    report_date: Some(report_date),
                    timing: timing.map(str::to_string),
                    fiscal_year: whole(&row["year"]),
                    fiscal_period: whole(&row["quarter"]).map(|q| format!("Q{q}")),
                    eps_estimate: dec(&row["eps_estimate"]),
                    eps_actual: dec(&row["eps_actual"]),
                    verified: row["verified"].as_bool(),
                    call_utc: whole(&row["call_utc"]),
                    call_url: word(&row["call_url"]),
                    report_time: word(&row["report_time"]),
                    ..Default::default()
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The morning of a 4-for-1 split: 400 is no base for a price of 100.
    #[test]
    fn a_previous_close_a_split_has_moved_is_not_stated() {
        let of = |adjusted: Value| {
            let row = json!({"bid": 100.0, "ask": 100.2, "bid_at_utc": 1_791_469_700,
                "previous_close": 400.0, "adjusted_previous_close": adjusted});
            let named = ("AAA", InstrumentClass::Equity, ProviderId::SYNTHETIC);
            let (quote, _) = quote_row(named, &row, 1_791_469_800_000_000_000);
            quote
                .and_then(|quote| quote.day)
                .and_then(|day| day.prev_close)
        };
        assert_eq!(of(json!(100.0)), None);
        assert_eq!(of(json!(400.0)), Some(Decimal::from(400)));
        assert_eq!(of(Value::Null), Some(Decimal::from(400)));
    }

    /// `average_volume` names no horizon and measured equal to the 2-week figure on
    /// AAPL, MSFT, TSLA and SPY: it is no 1-year average, so the typed column stays
    /// null.
    #[test]
    fn average_volume_is_not_a_one_year_average() {
        let raw = json!({"fundamentals": {"results": [{
            "symbol": "AAPL",
            "average_volume": "50000000",
            "average_volume_2_weeks": "50000000",
            "average_volume_30_days": "60000000",
        }]}});
        let rows = reference_rows::details_rows(&raw, 1_791_469_800);
        let row = &rows[0];
        assert_eq!(row.avg_volume_1y, None);
        assert_eq!(row.avg_volume_2w, Some(Decimal::from(50_000_000)));
        assert_eq!(row.avg_volume_30d, Some(Decimal::from(60_000_000)));
    }

    /// A scan's figures are strings in `columns` under its display names; a
    /// `% Change` is a ratio and a volume may be in scientific notation. A row
    /// is named by its ticker, by its instrument id where the ticker is empty,
    /// and one with neither is dropped.
    #[test]
    fn a_scan_row_reads_its_columns_by_display_name_and_is_named_by_ticker_or_instrument_id() {
        let raw = json!({"result": {"scan_id": "s-1", "results": [{
            "ticker": "AAA", "instrument_id": "i-1", "instrument_type": "EQUITY",
            "columns": {"Symbol": "AAA", "Name": "Aaa Corp", "Last": "123.45",
                "Net change": "0.19", "% Change": "0.0026", "Volume": "1.0186e+08"}},
            {"ticker": "BBB", "columns": {"Last": "n/a"}}]}});
        let rows = reference_rows::screener_rows(&raw, 1_791_469_800);
        let d = |s: &str| Some(s.parse::<Decimal>().unwrap());
        let a = &rows[0];
        assert_eq!(
            (a.name.as_deref(), a.last, a.change, a.change_pct, a.volume),
            (
                Some("Aaa Corp"),
                d("123.45"),
                d("0.19"),
                d("0.26"),
                d("101860000")
            )
        );
        assert_eq!(
            (rows[1].last, rows[1].volume, rows[1].name.clone()),
            (None, None, None)
        );

        let raw = json!({"result": {
            "scan_id": "s-1", "scan_title": "All", "total_items": 303,
            "results": [
                {"ticker": "AAPL", "instrument_id": "i-1"},
                {"instrument_id": "i-9"},
                {"ticker": "", "instrument_id": "i-2"},
                {"ticker": "", "instrument_id": ""},
            ],
        }});
        let rows = reference_rows::screener_rows(&raw, 1_791_469_800);
        let named: Vec<_> = rows.iter().map(|r| (r.rank, r.symbol.as_str())).collect();
        assert_eq!(named, [(1, "AAPL"), (2, "i-2")]);
    }

    #[test]
    fn a_crypto_pair_halted_in_a_region_reads_halted() {
        let pair = |regions: Value| {
            json!({"results": [{
                "symbol": "XDC-USD", "asset_currency": {"code": "XDC"}, "quote_currency": {"code": "USD"},
                "tradability": "tradable", "halted": false, "halted_regions": regions,
                "market_orders_only": true,
            }]})
        };
        let row = &reference_rows::instrument_rows(&pair(json!(["NY"])), 1_791_469_800)[0];
        assert_eq!((row.halted, row.tradable), (Some(false), Some(true)));

        let global = &reference_rows::instrument_rows(&pair(json!(["ALL"])), 1_791_469_800)[0];
        assert_eq!((global.halted, global.tradable), (Some(true), Some(false)));
    }
}
