//! The figures the kernel computes off an `insider_trades` part's rows
//! ([`answered`]): each row's `cluster` and `return_since`, the ask's words,
//! and a symbol's `summary` after the read's cut.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::reference::insider_trades::Row;
use taji_brokerage::{DataProduct, ProviderId};

/// `at`'s New York date.
fn new_york_day(at: i64) -> Option<NaiveDate> {
    let d = jiff::Timestamp::from_second(at)
        .ok()?
        .in_tz("America/New_York")
        .ok()?
        .date();
    NaiveDate::from_ymd_opt(
        i32::from(d.year()),
        u32::from(d.month().unsigned_abs()),
        u32::from(d.day().unsigned_abs()),
    )
}

/// The rows `body` holds as `provider`'s mapper reads them, first seen at
/// `seen`.
fn rows_of(body: &Value, provider: Option<ProviderId>, seen: i64) -> Vec<Row> {
    super::picked(
        provider,
        DataProduct::InsiderTrades,
        std::slice::from_ref(body),
        seen,
    )
}

/// An open-market buy or sell: Table I's `P` or `S`.
fn open_market(r: &Row) -> bool {
    r.derivative != Some(true) && matches!(r.code.as_str(), "P" | "S")
}

fn who(r: &Row) -> &str {
    r.insider_cik.as_deref().unwrap_or(&r.insider_name)
}

/// An open-market buy: its issuer, date, insider and `knowable_utc`.
type Buy = (String, NaiveDate, String, i64);

fn buys(rows: &[Row]) -> Vec<Buy> {
    rows.iter()
        .filter(|r| open_market(r) && r.code == "P")
        .filter_map(|r| {
            Some((
                r.issuer_cik.clone(),
                r.date?,
                who(r).to_string(),
                r.knowable_utc,
            ))
        })
        .collect()
}

/// On an open-market buy, the distinct insiders who bought its issuer in the
/// 30 days ending on its date, counting only buys knowable at its own
/// `knowable_utc`; 0 on every other row.
fn buyers(buys: &[Buy], r: &Row) -> usize {
    let Some(day) = r.date.filter(|_| open_market(r) && r.code == "P") else {
        return 0;
    };
    let first = day - chrono::Duration::days(29);
    buys.iter()
        .filter(|(issuer, d, _, k)| {
            *issuer == r.issuer_cik && (first..=day).contains(d) && *k <= r.knowable_utc
        })
        .map(|(_, _, w, _)| w.as_str())
        .collect::<HashSet<&str>>()
        .len()
}

/// Each row's `cluster`: whether at least three insiders are its
/// [`buyers`], so a later-filed Form 4 never marks an earlier row.
fn cluster(rows: &mut [Row]) {
    let buys = buys(rows);
    for r in rows.iter_mut() {
        r.cluster = Some(buyers(&buys, r) >= 3);
    }
}

/// Each priced row's `return_since`: the percent from its price to its
/// symbol's daily close in `closes`, null without either.
fn return_since(rows: &mut [Row], closes: &HashMap<String, Decimal>) {
    for r in rows.iter_mut() {
        let close = r.symbol.as_ref().and_then(|s| closes.get(s));
        r.return_since = close
            .zip(r.price.filter(|p| !p.is_zero()))
            .map(|(c, p)| ((c / p - Decimal::ONE) * Decimal::ONE_HUNDRED).round_dp(10));
    }
}

/// `rows` kept by the ask's words: `kinds` and `roles` comma lists, a row
/// kept by any; `min_value` on the value's magnitude; `insider` a CIK.
fn kept(rows: Vec<Row>, words: &BTreeMap<String, String>) -> Vec<Row> {
    let list = |word: &str| {
        words.get(word).map(|v| {
            v.split(',')
                .map(str::trim)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
    };
    let (kinds, roles) = (list("kinds"), list("roles"));
    let min_value = words
        .get("min_value")
        .and_then(|v| v.parse::<Decimal>().ok());
    let insider = words
        .get("insider")
        .map(|v| v.trim().trim_start_matches('0').to_string());
    rows.into_iter()
        .filter(|r| {
            kinds
                .as_ref()
                .is_none_or(|k| r.kind.as_ref().is_some_and(|w| k.contains(w)))
        })
        .filter(|r| {
            roles.as_ref().is_none_or(|roles| {
                roles.iter().any(|role| match role.as_str() {
                    "officer" => r.officer == Some(true),
                    "director" => r.director == Some(true),
                    "ten_percent" => r.ten_percent == Some(true),
                    _ => false,
                })
            })
        })
        .filter(|r| min_value.is_none_or(|m| r.value.is_some_and(|v| v.abs() >= m)))
        .filter(|r| {
            insider
                .as_ref()
                .is_none_or(|i| r.insider_cik.as_ref() == Some(i))
        })
        .collect()
}

/// Open-market buys and sells' figures: their values' sum (a sell negative),
/// shares' sum, buy and sell values, distinct buyers and sellers.
fn figures<'a>(rows: impl Iterator<Item = &'a Row>) -> Value {
    let (mut buys, mut sells, mut net_shares) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    let (mut buyers, mut sellers) = (HashSet::new(), HashSet::new());
    for r in rows {
        let value = r.value.unwrap_or_default();
        net_shares += r.shares.unwrap_or_default();
        if r.code == "P" {
            buys += value;
            buyers.insert(who(r));
        } else {
            sells += value;
            sellers.insert(who(r));
        }
    }
    json!({ "buys": buys.to_string(), "sells": sells.to_string(), "net_shares": net_shares.to_string(),
        "net_value": (buys + sells).to_string(), "buyers": buyers.len(), "sellers": sellers.len() })
}

/// A symbol's `summary` off its rows cut at `at`: the net open-market value
/// over the 3, 6 and 12 months to `at`'s New York date, the 12 months'
/// distinct buyers and sellers, `cluster_buyers` (the most [`buyers`] of a
/// cluster buy of the last 30 days, 0 without one), and the last 8 calendar
/// quarters' figures, oldest first.
fn summary(rows: &[Row], at: i64) -> Value {
    let Some(today) = new_york_day(at) else {
        return Value::Null;
    };
    let open: Vec<&Row> = rows
        .iter()
        .filter(|r| open_market(r) && r.date.is_some())
        .collect();
    let since = |months: u32| today.checked_sub_months(Months::new(months));
    let within = |months: u32| {
        let first = since(months);
        open.iter()
            .copied()
            .filter(move |r| r.date > first && r.date <= Some(today))
    };
    let net = |months| figures(within(months))["net_value"].clone();
    let year = figures(within(12));
    let recent = today - chrono::Duration::days(30);
    let all_buys = buys(rows);
    let quarters: Vec<Value> = (0..8)
        .rev()
        .filter_map(|back: u32| {
            let start = NaiveDate::from_ymd_opt(today.year(), (today.month0() / 3) * 3 + 1, 1)?
                .checked_sub_months(Months::new(back * 3))?;
            let end = start.checked_add_months(Months::new(3))?;
            let mut q = figures(
                open.iter()
                    .copied()
                    .filter(|r| r.date.is_some_and(|d| d >= start && d < end)),
            );
            q["quarter"] = format!("{}Q{}", start.year(), start.month0() / 3 + 1).into();
            Some(q)
        })
        .collect();
    json!({
        "net_value_3m": net(3), "net_value_6m": net(6), "net_value_12m": year["net_value"],
        "buyers_12m": year["buyers"], "sellers_12m": year["sellers"],
        "cluster_buyers": open.iter()
            .filter(|r| r.cluster == Some(true) && r.date > Some(recent))
            .map(|r| buyers(&all_buys, r))
            .max()
            .unwrap_or(0),
        "quarters": quarters,
    })
}

/// `body`'s rows off `provider` cut at `cut`, with their `cluster`, their
/// `return_since` off `closes` (each symbol's daily close knowable at
/// `cut`), and kept by `words`; a symbol's read adds its [`summary`], over
/// every cut row.
pub(super) fn answered(
    body: &Value,
    provider: Option<ProviderId>,
    cut: i64,
    closes: &HashMap<String, Decimal>,
    words: &BTreeMap<String, String>,
) -> (Vec<Row>, Option<Value>) {
    let seen = body["fetched_at_utc"].as_i64().unwrap_or(cut);
    let mut rows: Vec<Row> = rows_of(body, provider, seen)
        .into_iter()
        .filter(|r| r.knowable_utc <= cut)
        .collect();
    cluster(&mut rows);
    return_since(&mut rows, closes);
    let summary = body["symbol"].is_string().then(|| summary(&rows, cut));
    (kept(rows, words), summary)
}

/// The symbols of `body`'s priced rows off `provider`, whose closes
/// [`answered`] reads.
pub(super) fn priced_symbols(body: &Value, provider: Option<ProviderId>) -> Vec<String> {
    let rows = rows_of(body, provider, 0);
    let mut symbols: Vec<String> = rows
        .into_iter()
        .filter(|r| r.price.is_some())
        .filter_map(|r| r.symbol)
        .collect();
    symbols.sort();
    symbols.dedup();
    symbols
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The source whose mapper reads these bodies.
    fn filer() -> Option<ProviderId> {
        Some(taji_edgar::provider())
    }

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// One filing's values as an `insider_trades` source answers them.
    fn filing(accession: &str, accepted: &str, owner: (&str, &str), lines: Value) -> Value {
        json!({ "accession": accession, "form": "4", "filed": &accepted[..10],
            "url": format!("https://www.sec.gov/{accession}"), "accepted": accepted, "issuer_cik": "100000",
            "issuer_name": "Apple Inc.", "symbol": "aapl", "plan_10b5_1": true,
            "owner": { "cik": owner.0, "name": owner.1, "director": false, "officer": true,
                       "ten_percent": false, "title": null },
            "lines": lines })
    }

    fn line(
        date: &str,
        code: &str,
        shares: &str,
        disposed: bool,
        price: Option<&str>,
        after: &str,
    ) -> Value {
        json!({ "derivative": false, "security": "Common Stock", "date": date, "code": code, "shares": shares,
            "acquired_disposed": if disposed { "D" } else { "A" }, "price": price, "owned_after": after,
            "direct": true })
    }

    /// Three insiders' buys within 30 days: accepted in order, the third
    /// marks its buy a cluster and the earlier two are not; the same buys
    /// with the first trader accepted last mark no row known before that
    /// acceptance, nor its own (its 30 days end before the others traded).
    #[test]
    fn a_cluster_counts_only_buys_known_by_the_row() {
        let buy = |who: &str, date: &str, accepted: &str| {
            let lines = json!([line(date, "P", "10", false, Some("1"), "20")]);
            filing(&format!("{who}{date}"), accepted, (who, who), lines)
        };
        let rows_of = |filings: Vec<Value>| {
            let body = json!({ "symbol": "AAPL", "filings": filings });
            let mut rows = rows_of(&body, filer(), 1);
            cluster(&mut rows);
            rows
        };
        let ordered = rows_of(vec![
            buy("1", "2026-09-01", "2026-09-02 17:00:00"),
            buy("2", "2026-09-10", "2026-09-11 17:00:00"),
            buy("3", "2026-09-20", "2026-09-21 17:00:00"),
        ]);
        let marks: Vec<_> = ordered.iter().map(|r| r.cluster).collect();
        assert_eq!(marks, [Some(false), Some(false), Some(true)]);
        let late = rows_of(vec![
            buy("1", "2026-09-01", "2026-09-25 17:00:00"),
            buy("2", "2026-09-10", "2026-09-11 17:00:00"),
            buy("3", "2026-09-20", "2026-09-21 17:00:00"),
        ]);
        let last = late.iter().map(|r| r.knowable_utc).max().unwrap();
        assert!(
            late.iter()
                .filter(|r| r.knowable_utc < last)
                .all(|r| r.cluster == Some(false))
        );
        assert!(late.iter().all(|r| r.cluster == Some(false)));
        // Two buys by one insider are one buyer.
        let one = rows_of(vec![
            buy("1", "2026-09-01", "2026-09-02 17:00:00"),
            buy("1", "2026-09-10", "2026-09-11 17:00:00"),
            buy("3", "2026-09-20", "2026-09-21 17:00:00"),
        ]);
        assert!(one.iter().all(|r| r.cluster == Some(false)));
    }

    /// Four insiders' buys within 30 days: the summary counts the cluster's
    /// buyers; three a month before `at` are no cluster of the last 30 days.
    #[test]
    fn the_summary_counts_a_clusters_buyers() {
        let buy = |who: &str, date: &str, accepted: &str| {
            let lines = json!([line(date, "P", "10", false, Some("1"), "20")]);
            filing(&format!("{who}{date}"), accepted, (who, who), lines)
        };
        let summary_at = |filings: Vec<Value>, at: &str| {
            let body = json!({ "symbol": "AAPL", "filings": filings });
            let at = taji_plugin::vendor::filings::accepted_utc(at).unwrap();
            answered(&body, filer(), at, &HashMap::new(), &BTreeMap::new())
                .1
                .expect("a symbol's")
        };
        let four = summary_at(
            vec![
                buy("1", "2026-09-01", "2026-09-02 17:00:00"),
                buy("2", "2026-09-05", "2026-09-06 17:00:00"),
                buy("3", "2026-09-10", "2026-09-11 17:00:00"),
                buy("4", "2026-09-12", "2026-09-13 17:00:00"),
            ],
            "2026-09-20 12:00:00",
        );
        assert_eq!(four["cluster_buyers"], 4);
        let old = summary_at(
            vec![
                buy("1", "2026-07-01", "2026-07-02 17:00:00"),
                buy("2", "2026-07-05", "2026-07-06 17:00:00"),
                buy("3", "2026-07-10", "2026-07-11 17:00:00"),
            ],
            "2026-09-20 12:00:00",
        );
        assert_eq!(old["cluster_buyers"], 0);
    }

    /// The summary's nets are buys less sells by date to `at`, its quarters
    /// the last eight to `at`'s; the words keep kinds, roles and values.
    #[test]
    fn the_summary_and_the_words_are_the_kernels() {
        let one = |accession: &str, accepted: &str, owner, l: Value| {
            filing(accession, accepted, owner, json!([l]))
        };
        let body = json!({ "symbol": "AAPL", "filings": [
            one("b", "2026-09-02 17:00:00", ("1", "One"), line("2026-09-01", "P", "100", false, Some("10"), "200")),
            one("s", "2026-05-02 17:00:00", ("2", "Two"), line("2026-05-01", "S", "50", true, Some("20"), "50")),
            one("o", "2025-01-02 17:00:00", ("3", "Three"), line("2025-01-01", "S", "10", true, Some("5"), "5")),
            one("a", "2026-09-03 17:00:00", ("1", "One"), line("2026-09-02", "A", "7", false, None, "207")),
        ]});
        let at = taji_plugin::vendor::filings::accepted_utc("2026-10-01 12:00:00").unwrap();
        let closes = HashMap::from([("AAPL".to_string(), dec("12"))]);
        let (rows, summary) = answered(&body, filer(), at, &closes, &BTreeMap::new());
        let summary = summary.expect("a symbol's");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].return_since, Some(dec("20")));
        assert_eq!(rows[3].return_since, None);
        assert_eq!(summary["net_value_3m"], "1000");
        assert_eq!(summary["net_value_6m"], "0");
        assert_eq!(summary["net_value_12m"], "0");
        assert_eq!(
            (
                summary["buyers_12m"].as_u64(),
                summary["sellers_12m"].as_u64()
            ),
            (Some(1), Some(1))
        );
        assert_eq!(summary["cluster_buyers"], 0);
        let quarters = summary["quarters"].as_array().unwrap();
        assert_eq!(quarters.len(), 8);
        assert_eq!(
            (
                quarters[0]["quarter"].as_str(),
                quarters[7]["quarter"].as_str()
            ),
            (Some("2025Q1"), Some("2026Q4"))
        );
        assert_eq!(quarters[0]["sells"], "-50");
        assert_eq!(quarters[5]["sells"], "-1000");
        assert_eq!(quarters[6]["buys"], "1000");
        assert_eq!(quarters[6]["net_shares"], "100");
        // Before the buy's acceptance, it is not in the rows or the summary.
        let early = taji_plugin::vendor::filings::accepted_utc("2026-09-02 12:00:00").unwrap();
        let (before, summary) = answered(&body, filer(), early, &closes, &BTreeMap::new());
        assert_eq!(before.len(), 2);
        assert_eq!(summary.unwrap()["net_value_3m"], "0");
        let kept_of = |pairs: &[(&str, &str)]| {
            let words = pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            let (rows, _) = answered(&body, filer(), at, &closes, &words);
            rows.into_iter().map(|r| r.accession).collect::<Vec<_>>()
        };
        assert_eq!(kept_of(&[("kinds", "sell")]), ["s", "o"]);
        assert_eq!(kept_of(&[("kinds", "buy,award")]), ["b", "a"]);
        assert_eq!(kept_of(&[("min_value", "1000")]), ["b", "s"]);
        assert!(kept_of(&[("roles", "director")]).is_empty());
        assert_eq!(kept_of(&[("roles", "officer"), ("insider", "2")]), ["s"]);
        let feed = json!({ "symbol": null, "filings": [] });
        assert!(
            answered(&feed, filer(), at, &closes, &BTreeMap::new())
                .1
                .is_none()
        );
    }
}
