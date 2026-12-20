//! `get_popular_watchlists` and `get_watchlist_items` as `screener` rows of
//! `list=robinhood-agentic:<slug>`. The tool names no slug: a list's is its
//! `display_name` kebab-cased ([`slug`]), mapped to its `id` on each read off
//! a fresh `get_popular_watchlists` ([`resolve`]); an item's `symbol` is the
//! one field the screener has a home for that the list states.

use serde_json::Value;
use taji_plugin::vendor::brokerage::reference::{self, screener};

use crate::mcp::calls::{DataCall, McpError, One, data_of, rows_of, text};
use crate::mcp::market::keep;
use crate::mcp::session::McpSession;
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_robinhood_reads::market::raw_of;

pub const FORMAT: &str = "robinhood.popular_list.v1";

const LISTS: &str = "get_popular_watchlists";
const ITEMS: &str = "get_watchlist_items";

/// The stock lists as read 2026-12-19, by [`slug`]; a renamed list is refused by name.
pub const NAMED_LISTS: &[&str] = &[
    "trending-stocks",
    "ipo-access",
    "100-most-popular",
    "daily-movers",
    "cannabis",
    "upcoming-earnings",
    "24-hour-market",
    "technology",
    "etfs",
    "tech-media-telecom",
    "energy",
    "pharma",
    "growth-value-etfs",
    "energy-water",
    "healthcare",
    "consumer-goods",
    "real-estate",
    "business",
    "software",
];

/// The slug of a `list` word that names one of this provider's lists
/// (`robinhood-agentic:<slug>`), else `None`.
#[must_use]
pub fn slug_of(list: Option<&str>) -> Option<&str> {
    list?.strip_prefix("robinhood-agentic:")
}

/// `name` lowercased ASCII, each run of any other character one `-`, trimmed.
#[must_use]
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

/// The `id` of the list `slug` names in a `get_popular_watchlists` frame; the
/// first where two names share a slug.
///
/// # Errors
/// [`McpError::Vendor`] naming `slug` where no list has it; [`McpError::Shape`]
/// for a frame that is not the tool's answer.
pub fn resolve(frame: &Value, slug_asked: &str) -> Result<String, McpError> {
    let data = data_of(LISTS, frame)?;
    for list in rows_of(LISTS, &data, "lists")? {
        if slug(&text(LISTS, &list, "display_name")?) == slug_asked {
            return text(LISTS, &list, "id");
        }
    }
    Err(McpError::Vendor(format!(
        "robinhood-agentic names no list {slug_asked}"
    )))
}

/// A `get_watchlist_items` frame's shape refusal, where it carries no `items`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn check(frame: &Value) -> Result<(), McpError> {
    rows_of(ITEMS, &data_of(ITEMS, frame)?, "items").map(drop)
}

/// The list `slug` names, read: the lists, then its items.
///
/// # Errors
/// The venue's refusal, or [`resolve`]'s.
pub async fn raw(session: &McpSession, slug_asked: &str) -> Result<Raw, McpError> {
    let mut raw = raw_of(FORMAT);
    let lists = keep(session, &mut raw, DataCall::PopularWatchlists).await?;
    let id = resolve(&lists, slug_asked)?;
    let items = keep(session, &mut raw, DataCall::WatchlistItems(One::list(&id))).await?;
    check(&items)?;
    Ok(raw)
}

/// One `get_watchlist_items` frame's equities as rows ranked in the list's
/// order; any other frame, and any item that is no instrument, yields none.
#[must_use]
pub fn rows(frame: &Value, seen: i64) -> Vec<screener::Row> {
    let Ok(data) = data_of(ITEMS, frame) else {
        return Vec::new();
    };
    let at = reference::knowable(None, None, seen);
    (data["items"].as_array().into_iter().flatten())
        .filter(|item| item["object_type"] == "instrument")
        .filter_map(|item| item["symbol"].as_str().filter(|s| !s.is_empty()))
        .zip(1_i64..)
        .map(|(symbol, rank)| screener::Row {
            rank,
            symbol: symbol.to_string(),
            knowable_utc: at,
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wrap(data: Value) -> Value {
        json!({"result": {"structuredContent": {"data": data}}})
    }

    fn lists() -> Value {
        wrap(json!({"lists": [
            {"id": "id-1", "display_name": "Synthetic Movers", "item_count": 3},
            {"id": "id-2", "display_name": "  Test & Co.: Top-100! ", "item_count": 1, "is_badged": true},
            {"id": "id-3", "display_name": "Synthetic   movers", "item_count": 2}
        ]}))
    }

    #[test]
    fn a_slug_is_the_kebab_cased_name() {
        for (name, said) in [
            ("Synthetic Movers", "synthetic-movers"),
            ("  Test & Co.: Top-100! ", "test-co-top-100"),
            ("100 Most Popular", "100-most-popular"),
            ("Élan Über", "lan-ber"),
            ("---", ""),
        ] {
            assert_eq!(slug(name), said, "{name}");
        }
    }

    #[test]
    fn every_stock_list_read_is_declared() {
        let names = [
            "Trending stocks",
            "IPO Access",
            "100 most popular",
            "Daily movers",
            "Cannabis",
            "Upcoming earnings",
            "24 Hour Market",
            "Technology",
            "ETFs",
            "Tech, media, & telecom",
            "Energy",
            "Pharma",
            "Growth & value ETFs",
            "Energy & water",
            "Healthcare",
            "Consumer goods",
            "Real estate",
            "Business",
            "Software",
        ];
        let slugs: Vec<_> = names.iter().map(|n| slug(n)).collect();
        assert_eq!(slugs, NAMED_LISTS);
    }

    #[test]
    fn popular_lists_resolve_a_slug_to_its_id() {
        let lists = lists();
        assert_eq!(resolve(&lists, "synthetic-movers").unwrap(), "id-1");
        assert_eq!(resolve(&lists, "test-co-top-100").unwrap(), "id-2");
    }

    #[test]
    fn popular_lists_refuse_an_unknown_slug_naming_it() {
        let said = resolve(&lists(), "synthetic-losers")
            .unwrap_err()
            .to_string();
        assert!(said.contains("synthetic-losers"), "{said}");
        assert!(resolve(&wrap(json!({})), "x").is_err());
    }

    #[test]
    fn popular_lists_rank_the_instruments_in_order() {
        let frame = wrap(json!({"items": [
            {"object_type": "instrument", "symbol": "SYNA"},
            {"object_type": "currency_pair", "object_id": "pair-1", "symbol": "SYN-USD"},
            {"object_type": "futures_product", "object_id": "fut-1", "symbol": "/SYNH27"},
            {"object_type": "instrument", "symbol": ""},
            {"object_type": "instrument", "symbol": "SYNB"}
        ]}));
        check(&frame).unwrap();
        let rows = rows(&frame, 99);
        assert_eq!(
            rows.iter()
                .map(|r| (r.rank, r.symbol.as_str()))
                .collect::<Vec<_>>(),
            [(1, "SYNA"), (2, "SYNB")]
        );
        assert_eq!(rows[0].knowable_utc, reference::knowable(None, None, 99));
        crate::source::tests::holds_but(
            taji_plugin::vendor::brokerage::InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::DataProduct::Screener,
            &rows,
            crate::source::tests::SCAN,
        );
        assert!(check(&wrap(json!({"watchlists": []}))).is_err());
        assert!(super::rows(&lists(), 1).is_empty());
    }
}
