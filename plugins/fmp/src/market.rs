//! What is written of stocks and which of them stand out: news stories, the
//! day's movers off FMP's ranked lists, and its filtered stock screen.

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{self, new_york};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Hotlist, Unit, VendorError, read};

use crate::source::one_of;
use crate::{Client, FmpError, spell, stock};

/// The most stories one request asks for: an ask naming no `limit` carries the
/// wire's 5,000.
const STORIES: u32 = 250;

/// The rows a screen asks for, whatever the ask's `limit`: the hub keeps the
/// answer whole and cuts it as it serves it.
const SCREENED: u32 = 1_000;

/// Where FMP is asked a hotlist it ranks: beside Yahoo, after every provider
/// whose own feed ranks it; the volume leaders after Yahoo too, for FMP's rows
/// state no volume.
const HOTLIST_RANK: u8 = 4;

pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "gainers")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "losers")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK + 1,
        words: &[("scan", "most_actives")],
    },
];

const SCANS: [&str; 4] = ["gainers", "losers", "most_actives", "screen"];

/// The tags a screen's `filter` takes, FMP's own.
const TAGS: [&str; 16] = [
    "marketCapMoreThan",
    "marketCapLowerThan",
    "priceMoreThan",
    "priceLowerThan",
    "betaMoreThan",
    "betaLowerThan",
    "volumeMoreThan",
    "volumeLowerThan",
    "dividendMoreThan",
    "dividendLowerThan",
    "sector",
    "industry",
    "country",
    "exchange",
    "isEtf",
    "isFund",
];

/// The stories published inside the ask's span: a symbol's news and its press
/// releases, or the market's latest where the ask names none.
pub(crate) async fn news(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let want = (ask.limit.and_then(|limit| u32::try_from(limit).ok())).unwrap_or(STORIES);
    let want = want.min(STORIES);
    let mut query = Vec::new();
    query.extend(ask.from.map(|from| ("from", read::today(from))));
    query.extend(ask.to.map(|to| ("to", read::today(to - 1))));
    let mut rows = match &ask.asked {
        None => {
            let latest = client.limited("/stable/news/stock-latest", &query, want);
            latest.await.map_err(one_of)?
        }
        Some(item) => {
            let symbol = spell(item)
                .ok_or_else(|| VendorError::NoSource(format!("fmp has no news of {item}")))?;
            query.push(("symbols", symbol));
            let (stories, releases) = tokio::join!(
                client.limited("/stable/news/stock", &query, want),
                client.limited("/stable/news/press-releases", &query, want),
            );
            let mut stories = stories.map_err(one_of)?;
            match releases {
                Ok(releases) => stories.extend(releases),
                // The plan has the news without them.
                Err(FmpError::PlanRefused(_)) => {}
                Err(e) => return Err(one_of(e)),
            }
            stories
        }
    };
    // FMP takes whole days.
    rows.retain(|row| {
        published(row).is_some_and(|at| {
            ask.from.is_none_or(|from| from <= at) && ask.to.is_none_or(|to| at < to)
        })
    });
    Ok(json!({ "rows": rows }))
}

/// A story's `publishedDate`, New York time, in UTC seconds.
fn published(row: &Value) -> Option<i64> {
    let stated = row["publishedDate"].as_str()?;
    let at = chrono::NaiveDateTime::parse_from_str(stated, "%Y-%m-%d %H:%M:%S").ok()?;
    new_york(at.date(), at.time())
}

/// Each story of a [`news`] body, known when published. FMP repeats a story
/// for each symbol it names; the repeats are one row.
pub(crate) fn news_rows(raw: &Value, _seen: i64) -> Vec<reference::news::Row> {
    let mut stories: Vec<reference::news::Row> = Vec::new();
    for row in raw["rows"].as_array().into_iter().flatten() {
        let Some(next) = story(row) else { continue };
        match stories.iter_mut().find(|held| held.id == next.id) {
            Some(held) => {
                for symbol in next.symbols {
                    if !held.symbols.contains(&symbol) {
                        held.symbols.push(symbol);
                    }
                }
            }
            None => stories.push(next),
        }
    }
    stories
}

fn story(row: &Value) -> Option<reference::news::Row> {
    let published_utc = published(row)?;
    let url = read::text(&row["url"])?;
    Some(reference::news::Row {
        id: url.clone(),
        symbols: stock(&row["symbol"]).into_iter().collect(),
        knowable_utc: published_utc,
        published_utc,
        headline: read::text(&row["title"])?,
        summary: read::text(&row["text"]),
        url: Some(url),
        source: read::text(&row["publisher"]),
        image_url: read::text(&row["image"]),
        ..Default::default()
    })
}

/// The ask's `scan`: one of FMP's ranked lists, or `screen`, its stock screen
/// under the ask's `filter`.
pub(crate) async fn screener(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let scan = read::one_of(ask, "scan", "gainers", &SCANS)?;
    let mut query = tags(ask.words.get("filter").map_or("", String::as_str))?;
    if scan == "screen" {
        query.push(("isActivelyTrading", "true".to_string()));
        let screened = client.limited("/stable/company-screener", &query, SCREENED);
        let rows = screened.await.map_err(one_of)?;
        return Ok(json!({ "rows": rows }));
    }
    if !query.is_empty() {
        return Err(VendorError::NoSource(format!(
            "fmp filters scan=screen alone, not {scan}"
        )));
    }
    let route = match scan {
        "gainers" => "/stable/biggest-gainers",
        "losers" => "/stable/biggest-losers",
        _ => "/stable/most-actives",
    };
    let (_, rows) = client.get(route, &[]).await.map_err(one_of)?;
    let list = (HOTLISTS.iter())
        .find(|h| h.words.contains(&("scan", scan)))
        .map(|h| h.list);
    Ok(json!({ "list": list, "rows": rows }))
}

/// `tag=value;tag=value` as a screen's query. A tag not of [`TAGS`] is
/// `NoSource`: FMP ignores one it does not know and answers unfiltered.
fn tags(filter: &str) -> Result<Vec<(&'static str, String)>, VendorError> {
    (filter.split(';'))
        .filter(|pair| !pair.trim().is_empty())
        .map(|pair| {
            let (tag, value) = pair.split_once('=').ok_or_else(|| {
                VendorError::Ask(format!("filter {pair}: pairs are tag=value joined by ;"))
            })?;
            let tag = tag.trim();
            let known = (TAGS.into_iter())
                .find(|known| *known == tag)
                .ok_or_else(|| {
                    VendorError::NoSource(format!(
                        "fmp filters by no {tag}: one of {}",
                        TAGS.join(" ")
                    ))
                })?;
            Ok((known, value.trim().to_string()))
        })
        .collect()
}

/// Each US listing of a [`screener`] body in FMP's order, known when fetched.
/// A ranked list states the day's change, the screen its volume.
pub(crate) fn screener_rows(raw: &Value, seen: i64) -> Vec<reference::screener::Row> {
    let list = read::text(&raw["list"]);
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| Some((stock(&row["symbol"])?, row)))
        .zip(1_i64..)
        .map(|((symbol, row), rank)| reference::screener::Row {
            rank,
            symbol,
            knowable_utc: seen,
            name: read::text(&row["name"]).or_else(|| read::text(&row["companyName"])),
            last: px::from_json(&row["price"]),
            change: px::from_json(&row["change"]),
            change_pct: px::from_json(&row["changesPercentage"]),
            volume: px::from_json(&row["volume"]),
            list: list.clone(),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests;
