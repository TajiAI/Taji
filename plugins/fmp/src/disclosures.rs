//! What insiders, members of Congress and companies disclose, and who an index
//! or a fund holds: `insider_trades`, `political_trades`, `executive_comp` and
//! `constituents`. A body is `{symbol, rows}`: the asked symbol, null for the
//! market or a person, and FMP's rows disclosed inside the ask's span.

use std::cmp::Reverse;
use std::collections::HashMap;

use chrono::{DateTime, Months, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{
    executive_comp, insider_trades, knowable, political_trades,
};
use taji_plugin::vendor::filings::{
    accepted_utc, disclosed_kind, holdings_change, insider_kind, person, untitled_role,
};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::source::{one_of, trading};
use crate::{Client, spell, stock};

/// The rows asked of a stock's or an insider's trades, a page.
const TRADES: u32 = 1_000;

/// How far back a stock's or an insider's trades are read without a `from`.
const TRADES_BACK_S: i64 = 365 * 86_400;

/// How many of the market's latest disclosures an ask naming no `limit` takes.
const LATEST: u32 = 100;

/// The most of a chamber's latest a page is asked for, the largest one seen
/// answered whole: a cut one would read as the last.
const CHAMBER_PAGE: u32 = 250;

/// How far back pay is read without a `from`.
const PAY_BACK: Months = Months::new(5 * 12);

/// Each index FMP lists the members of, and the route.
const INDICES: [(&str, &str); 3] = [
    ("$SPX", "/stable/sp500-constituent"),
    ("$NDX", "/stable/nasdaq-constituent"),
    ("$DJI", "/stable/dowjones-constituent"),
];

/// The New York days of a span, both inclusive: a disclosure states its day
/// alone.
struct Days {
    first: Option<NaiveDate>,
    last: Option<NaiveDate>,
}

impl Days {
    fn of(from: Option<i64>, to: Option<i64>) -> Self {
        let day = |at: i64| read::today(at).parse().ok();
        Self {
            first: from.and_then(day),
            last: to.and_then(|to| day(to - 1)),
        }
    }

    fn hold(&self, day: NaiveDate) -> bool {
        self.first.is_none_or(|first| first <= day) && self.last.is_none_or(|last| day <= last)
    }

    /// Whether `rows`, newest first by their `field`, go back past the first
    /// day; with none, any do.
    fn reached(&self, rows: &[Value], field: &str) -> bool {
        self.first.is_none_or(|first| {
            (rows.iter()).any(|row| date(&row[field]).is_some_and(|day| day < first))
        })
    }
}

/// FMP's rows, and the oldest day they state where it may hold older ones.
type Listed = (Vec<Value>, Option<NaiveDate>);

/// `rows`, dated by their `field`, `cut` where FMP may hold older ones.
fn listed((rows, cut): (Vec<Value>, bool), field: &str) -> Listed {
    let oldest = rows.iter().filter_map(|row| date(&row[field])).min();
    (rows, oldest.filter(|_| cut))
}

/// The body of those of the rows disclosed, by their `field`, in `days`. Rows
/// that stop short of its start say so under `error` where the ask states one,
/// and are `NoSource` where they stop short of all of it.
fn body(
    ask: &Unit,
    (mut rows, back): Listed,
    days: &Days,
    field: &str,
) -> Result<Value, VendorError> {
    rows.retain(|row| date(&row[field]).is_some_and(|day| days.hold(day)));
    let short = back.filter(|back| days.first.is_none_or(|first| first <= *back));
    let short = short.map(|back| format!("fmp: its latest pages go back to {back} alone"));
    let none = rows.is_empty();
    let mut body = json!({ "symbol": ask.symbol(), "rows": rows });
    match short {
        Some(why) if none => return Err(VendorError::NoSource(why)),
        Some(why) if ask.from.is_some() => body["error"] = why.into(),
        _ => {}
    }
    Ok(body)
}

/// The asked stock as a query names it, `None` for the market.
fn asked(ask: &Unit) -> Result<Option<(&'static str, String)>, VendorError> {
    let Some(item) = &ask.asked else {
        return Ok(None);
    };
    let symbol = spell(item)
        .ok_or_else(|| VendorError::NoSource(format!("fmp: no disclosures of {item}")))?;
    Ok(Some(("symbol", symbol)))
}

/// The market's latest an ask wants.
fn latest(ask: &Unit) -> u32 {
    (ask.limit.and_then(|limit| u32::try_from(limit).ok())).unwrap_or(LATEST)
}

/// The asked stock's insiders' trades, else the `insider`'s across issuers,
/// else the market's latest.
pub(crate) async fn insiders(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let insider = match ask.words.get("insider") {
        Some(cik) => Some(
            (cik.trim().parse::<u64>())
                .map_err(|_| VendorError::Ask(format!("insider is a CIK in digits: {cik}")))?,
        ),
        None => None,
    };
    let filed = "filingDate";
    let Some(who) = asked(ask)?.or(insider.map(|cik| ("reportingCik", format!("{cik:010}"))))
    else {
        let (route, want) = ("/stable/insider-trading/latest", latest(ask));
        let found = client.limited(route, &[], want).await.map_err(one_of)?;
        let cut = client.full(route, want, &found);
        let days = Days::of(ask.from, ask.to);
        return body(ask, listed((found, cut), filed), &days, filed);
    };
    let from = ask
        .from
        .unwrap_or_else(|| ask.to.unwrap_or_else(now) - TRADES_BACK_S);
    let days = Days::of(Some(from), ask.to);
    let route = "/stable/insider-trading/search";
    let found = (client.paged(route, &[who], TRADES, |rows| days.reached(rows, filed))).await;
    body(ask, listed(found.map_err(one_of)?, filed), &days, filed)
}

/// The day a member's trade was disclosed, by FMP's name of it.
const DISCLOSED: &str = "disclosureDate";

/// One chamber's routes: a stock's trades, a member's, and the latest.
struct Chamber {
    name: &'static str,
    stock: &'static str,
    member: &'static str,
    latest: &'static str,
}

const SENATE: Chamber = Chamber {
    name: "senate",
    stock: "/stable/senate-trades",
    member: "/stable/senate-trades-by-name",
    latest: "/stable/senate-latest",
};

const HOUSE: Chamber = Chamber {
    name: "house",
    stock: "/stable/house-trades",
    member: "/stable/house-trades-by-name",
    latest: "/stable/house-latest",
};

impl Chamber {
    /// The chamber's trades in the asked stock, else the `politician`'s by the
    /// last word of the name, else its latest, each stamped `chamber`.
    async fn read(&self, client: &Client, ask: &Unit, days: &Days) -> Result<Listed, VendorError> {
        let surname = (ask.words.get("politician")).and_then(|name| name.split_whitespace().last());
        let whole = |found: Result<(String, Vec<Value>), _>| found.map(|(_, rows)| (rows, false));
        let found = match (asked(ask)?, surname) {
            (Some(symbol), _) => whole(client.get(self.stock, &[symbol]).await),
            (None, Some(surname)) => {
                let name = ("name", surname.to_string());
                whole(client.get(self.member, &[name]).await)
            }
            (None, None) => {
                let reached = |rows: &[Value]| days.reached(rows, DISCLOSED);
                let page = latest(ask).min(CHAMBER_PAGE);
                client.paged(self.latest, &[], page, reached).await
            }
        };
        let (mut rows, back) = listed(found.map_err(one_of)?, DISCLOSED);
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            row.insert("chamber".into(), self.name.into());
        }
        Ok((rows, back))
    }
}

/// Both chambers' trades, the newest disclosure first; either's refusal is the
/// ask's.
pub(crate) async fn political(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let days = Days::of(ask.from, ask.to);
    let ((mut rows, senate), (more, house)) = tokio::try_join!(
        SENATE.read(client, ask, &days),
        HOUSE.read(client, ask, &days)
    )?;
    rows.extend(more);
    rows.sort_by_cached_key(|row| Reverse(date(&row[DISCLOSED])));
    body(ask, (rows, senate.max(house)), &days, DISCLOSED)
}

/// The asked stock's executives' pay, off the proxies known inside the span.
pub(crate) async fn comp(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let symbol =
        asked(ask)?.ok_or_else(|| VendorError::Ask("executive_comp needs symbols".into()))?;
    let route = "/stable/governance-executive-compensation";
    let (_, mut rows) = client.get(route, &[symbol]).await.map_err(trading)?;
    let now = now();
    let from = ask.from.or_else(|| {
        let to = DateTime::from_timestamp(ask.to.unwrap_or(now), 0)?;
        Some(to.checked_sub_months(PAY_BACK)?.timestamp())
    });
    rows.retain(|row| {
        let known = pay_known(row, now);
        from.is_none_or(|from| from <= known) && ask.to.is_none_or(|to| known < to)
    });
    Ok(json!({ "symbol": ask.symbol(), "rows": rows }))
}

/// The members of the asked index as they stand; FMP states no weight.
pub(crate) async fn constituents(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let index = ask.symbol().unwrap_or_default();
    let Some((_, route)) = INDICES.iter().find(|(symbol, _)| *symbol == index) else {
        let listed = INDICES.map(|(symbol, _)| symbol).join(", ");
        return Err(VendorError::NoSource(format!(
            "fmp lists the members of {listed}, not {index}"
        )));
    };
    let (_, found) = client.get(route, &[]).await.map_err(one_of)?;
    Ok(json!({ "rows": members(&found, "symbol") }))
}

/// The US-listed holdings of the asked fund as they stand; a stock is no fund,
/// so it holds none.
pub(crate) async fn fund(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let symbol =
        asked(ask)?.ok_or_else(|| VendorError::Ask("constituents needs symbols".into()))?;
    let route = "/stable/etf/holdings";
    let (_, found) = client.get(route, &[symbol]).await.map_err(one_of)?;
    let rows = members(&found, "asset");
    if rows.is_empty() {
        let fund = ask.symbol().unwrap_or_default();
        return Err(VendorError::NoSource(format!(
            "fmp lists no US-listed holding of {fund}"
        )));
    }
    Ok(json!({ "rows": rows }))
}

/// Each of `found` whose `field` is a US stock, known now; an index's state no
/// weight.
fn members(found: &[Value], field: &str) -> Vec<Value> {
    let now = now();
    (found.iter())
        .filter_map(|row| {
            Some(json!({
                "symbol": stock(&row[field])?,
                "name": read::text(&row["name"]),
                "weight": px::from_json(&row["weightPercentage"]),
                "knowable_utc": now,
            }))
        })
        .collect()
}

fn now() -> i64 {
    taji_plugin::clock::now().as_second()
}

fn date(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

fn body_rows(raw: &Value) -> impl Iterator<Item = &Value> {
    raw["rows"].as_array().into_iter().flatten()
}

/// The accession number of the filing whose index page `url` is
/// (`…/0000000000-26-000001-index.htm`).
fn accession(url: &Value) -> Option<String> {
    let (accession, _) = url.as_str()?.rsplit('/').next()?.split_once("-index")?;
    (!accession.is_empty()).then(|| accession.to_string())
}

/// A CIK without its padding.
fn cik(value: &Value) -> Option<String> {
    let cik = value.as_str()?.trim().trim_start_matches('0');
    (!cik.is_empty()).then(|| cik.to_string())
}

/// `value` as a figure, FMP's 0 being also its blank.
fn nonzero(value: &Value) -> Option<Decimal> {
    px::from_json(value).filter(|figure| !figure.is_zero())
}

/// What a `typeOfOwner` calls its insider and the title after `officer:` or
/// `other:`, which may hold commas: `director, officer: SVP, Chief of X`.
fn owner(stated: &str) -> (Vec<&str>, Option<&str>) {
    let mut called = Vec::new();
    let mut rest = stated.trim();
    while !rest.is_empty() {
        let officer = rest.strip_prefix("officer:");
        if officer.is_some() {
            called.push("officer");
        }
        if let Some(title) = officer.or_else(|| rest.strip_prefix("other:")) {
            return (called, Some(title.trim()).filter(|title| !title.is_empty()));
        }
        let (word, after) = rest.split_once(',').unwrap_or((rest, ""));
        called.push(word.trim());
        rest = after.trim_start();
    }
    (called, None)
}

/// Each [`insiders`] body row, a line of its filing, known at its filing day's
/// end, or when fetched if sooner. A disposal's shares and value are negative.
pub(crate) fn insider_rows(raw: &Value, seen: i64) -> Vec<insider_trades::Row> {
    let asked = read::text(&raw["symbol"]);
    let mut lines: HashMap<String, i64> = HashMap::new();
    body_rows(raw)
        .filter_map(|row| {
            let accession = accession(&row["url"])?;
            let line = lines.entry(accession.clone()).or_default();
            *line += 1;
            let filed = date(&row["filingDate"]);
            let stated = read::text(&row["typeOfOwner"]);
            let (called, title) = stated.as_deref().map(owner).unwrap_or_default();
            let is = |word: &str| stated.is_some().then(|| called.contains(&word));
            let (director, ten_percent) = (is("director"), is("10 percent owner"));
            let role = title.unwrap_or_else(|| untitled_role(director, ten_percent));
            let transaction = read::text(&row["transactionType"]).unwrap_or_default();
            let code = transaction.split('-').next().unwrap_or_default().trim();
            let disposed = row["acquisitionOrDisposition"] == "D";
            let shares = px::from_json(&row["securitiesTransacted"])
                .map(|shares| if disposed { -shares } else { shares });
            let price = nonzero(&row["price"]);
            let owned_after = px::from_json(&row["securitiesOwned"]);
            Some(insider_trades::Row {
                accession,
                line: *line,
                issuer_cik: cik(&row["companyCik"])?,
                symbol: asked.clone().or_else(|| stock(&row["symbol"])),
                knowable_utc: knowable(None, filed, seen).min(seen),
                filed,
                form: read::text(&row["formType"])?,
                insider_name: read::text(&row["reportingName"]).unwrap_or_default(),
                insider_cik: cik(&row["reportingCik"]),
                insider_role: Some(role.to_string()),
                director,
                officer: is("officer"),
                ten_percent,
                date: date(&row["transactionDate"]),
                code: code.to_string(),
                kind: Some(insider_kind(code).to_string()),
                security: read::text(&row["securityName"]),
                shares,
                price,
                value: shares.zip(price).map(|(shares, price)| shares * price),
                owned_after,
                direct: match row["directOrIndirect"].as_str() {
                    Some("D") => Some(true),
                    Some("I") => Some(false),
                    _ => None,
                },
                pct_holdings_change: (shares.zip(owned_after))
                    .and_then(|(shares, after)| holdings_change(shares, after)),
                url: read::text(&row["url"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The ends of a disclosed `amount`: `$1,001 - $15,000`, `Over $50,000,000`,
/// `$50,000,001 +` or one figure; neither for any other text.
fn amount(stated: &str) -> (Option<Decimal>, Option<Decimal>) {
    let figure = |text: &str| -> Option<Decimal> {
        let text = text.trim();
        (text.strip_prefix('$').unwrap_or(text).replace(',', ""))
            .parse()
            .ok()
    };
    let stated = stated.trim();
    if let Some((low, high)) = stated.split_once('-') {
        return figure(low).zip(figure(high)).unzip();
    }
    if let Some(low) = (stated.strip_prefix("Over")).or_else(|| stated.strip_suffix('+')) {
        return (figure(low), None);
    }
    (figure(stated), figure(stated))
}

/// Each [`political`] body row, known at its disclosure day's end, or when
/// fetched if sooner. FMP states no party.
pub(crate) fn political_rows(raw: &Value, seen: i64) -> Vec<political_trades::Row> {
    let asked = read::text(&raw["symbol"]);
    body_rows(raw)
        .filter_map(|row| {
            let name = ["firstName", "lastName"].map(|part| read::text(&row[part]));
            let filed = date(&row["disclosureDate"]);
            let (amount_min, amount_max) = row["amount"].as_str().map(amount).unwrap_or_default();
            Some(political_trades::Row {
                politician: (name.into_iter().flatten())
                    .reduce(|first, last| format!("{first} {last}"))?,
                chamber: read::text(&row["chamber"]),
                symbol: asked.clone().or_else(|| stock(&row["symbol"])),
                knowable_utc: knowable(None, filed, seen).min(seen),
                filed,
                date: date(&row["transactionDate"]),
                kind: read::text(&row["type"]).map(|kind| disclosed_kind(&kind).to_string()),
                asset: read::text(&row["assetType"]),
                amount_min,
                amount_max,
                source: read::text(&row["link"]),
                ..Default::default()
            })
        })
        .collect()
}

/// When a [`comp`] row was known: its proxy's acceptance, else its filing
/// day's end.
fn pay_known(row: &Value, seen: i64) -> i64 {
    let accepted = row["acceptedDate"].as_str().and_then(accepted_utc);
    knowable(accepted, date(&row["filingDate"]), seen)
}

/// Each [`comp`] body row; one naming no person apart from a title keeps its
/// whole text as the name.
pub(crate) fn comp_rows(raw: &Value, seen: i64) -> Vec<executive_comp::Row> {
    body_rows(raw)
        .filter_map(|row| {
            let stated = read::text(&row["nameAndPosition"])?;
            let (name, title) = person(&stated, None).unwrap_or((stated, None));
            let dollars = |key: &str| nonzero(&row[key]);
            Some(executive_comp::Row {
                accession: accession(&row["link"])?,
                symbol: read::text(&raw["symbol"])?,
                knowable_utc: pay_known(row, seen),
                filed: date(&row["filingDate"]),
                year: row["year"].as_i64(),
                name,
                title,
                salary: dollars("salary"),
                bonus: dollars("bonus"),
                stock_awards: dollars("stockAward"),
                option_awards: dollars("optionAward"),
                non_equity: dollars("incentivePlanCompensation"),
                other: dollars("allOtherCompensation"),
                total: dollars("total"),
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
