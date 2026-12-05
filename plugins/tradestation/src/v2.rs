//! The v2 paths v3 has no counterpart for: symbol search and suggest, tick
//! bars, and symbol lists (index membership and sectors; undocumented, probed
//! 2026-10-26). [`V2_PREFIXES`] is the whole allow-list; `TsClient::guard_v3` admits a
//! URL under one of them and refuses every other v2 URL, and `tests/no_v2.rs`
//! pins that no other file spells a v2 path.
//!
//! The OpenAPI types neither search response; rows pass through as the vendor
//! sent them (unmeasured).

pub const V2_PREFIXES: &[&str] = &[
    "/v2/data/symbols/search/",
    "/v2/data/symbols/suggest/",
    "/v2/stream/tickbars/",
    "/v2/data/symbollists/",
];

/// `GET /v2/data/symbols/search/{criteria}`: `criteria` is the vendor's
/// `key=value&key=value` filter (`N`, `C`, `Cnt`).
/// The rate op a v2 URL is ([`crate::ratelimit::op`]).
#[must_use]
pub fn op(url: &str) -> Option<&'static str> {
    let ops = ["search", "suggest", "stream-tickbars", "symbollists"];
    V2_PREFIXES
        .iter()
        .zip(ops)
        .find_map(|(prefix, op)| url.contains(prefix).then_some(op))
}

#[must_use]
pub fn search_url(base: &str, criteria: &str) -> String {
    format!("{base}{}{}", V2_PREFIXES[0], escape(criteria, b"&="))
}

/// `GET /v2/data/symbols/suggest/{text}`, with OData `$top` and `$filter` when
/// given.
#[must_use]
pub fn suggest_url(base: &str, text: &str, top: Option<u32>, filter: Option<&str>) -> String {
    let mut url = format!("{base}{}{}", V2_PREFIXES[1], escape(text, b""));
    let mut sep = '?';
    if let Some(top) = top {
        url.push_str(&format!("{sep}$top={top}"));
        sep = '&';
    }
    if let Some(filter) = filter {
        url.push_str(&format!("{sep}$filter={}", escape(filter, b"")));
    }
    url
}

/// `GET /v2/stream/tickbars/{symbol}/1/1`: one-tick bars, so each bar is one
/// trade, with one bar back.
#[must_use]
pub fn tickbars_url(base: &str, symbol: &str) -> String {
    format!("{base}{}{}/1/1", V2_PREFIXES[2], escape(symbol, b""))
}

/// `GET /v2/data/symbollists/`: every list, `{ID, RootCategory, Category,
/// Subcategory, Name, Path}`.
#[must_use]
pub fn symbollists_url(base: &str) -> String {
    format!("{base}{}", V2_PREFIXES[3])
}

/// `GET /v2/data/symbollists/{id}/symbols`: the list's `{Name, Description,
/// Exchange}` rows. Ids are case-blind and may hold `/` (`NDQ/100`), sent
/// `%2F`; an unknown id is 404 `Symbols not found`.
#[must_use]
pub fn symbollist_members_url(base: &str, id: &str) -> String {
    format!("{base}{}{}/symbols", V2_PREFIXES[3], escape(id, b""))
}

/// Percent-encodes every byte outside RFC 3986's unreserved set and `keep`;
/// the wire hands a word on decoded.
fn escape(text: &str, keep: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://api.tradestation.com";

    #[test]
    fn tickbars_is_one_tick_one_bar_back() {
        assert_eq!(
            tickbars_url(BASE, "AAPL"),
            format!("{BASE}{}AAPL/1/1", V2_PREFIXES[2])
        );
    }

    #[test]
    fn a_lists_members_url_escapes_its_id() {
        assert_eq!(symbollists_url(BASE), format!("{BASE}{}", V2_PREFIXES[3]));
        assert_eq!(
            symbollist_members_url(BASE, "NDQ/100"),
            format!("{BASE}{}NDQ%2F100/symbols", V2_PREFIXES[3])
        );
        assert_eq!(
            op(&symbollist_members_url(BASE, "SP500")),
            Some("symbollists")
        );
    }

    #[test]
    fn search_keeps_the_criteria_separators() {
        assert_eq!(
            search_url(BASE, "N=AAPL&C=Stock"),
            format!("{BASE}{}N=AAPL&C=Stock", V2_PREFIXES[0])
        );
        assert_eq!(
            search_url(BASE, "N=A B"),
            format!("{BASE}{}N=A%20B", V2_PREFIXES[0])
        );
    }

    #[test]
    fn suggest_carries_top_and_filter_when_given() {
        assert_eq!(
            suggest_url(BASE, "APP", Some(25), Some("Category eq 'Stock'")),
            format!(
                "{BASE}{}APP?$top=25&$filter=Category%20eq%20%27Stock%27",
                V2_PREFIXES[1]
            )
        );
        assert_eq!(
            suggest_url(BASE, "A&B", None, None),
            format!("{BASE}{}A%26B", V2_PREFIXES[1])
        );
        assert_eq!(
            suggest_url(BASE, "100%", None, Some("x")),
            format!("{BASE}{}100%25?$filter=x", V2_PREFIXES[1])
        );
    }

    #[test]
    fn an_index_search_is_the_v2_search_on_its_category() {
        let ask = |words: &[(&str, &str)]| taji_plugin::vendor::Unit {
            class: taji_plugin::vendor::brokerage::InstrumentClass::Index,
            product: taji_plugin::vendor::brokerage::DataProduct::Search,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            asked: None,
            from: None,
            to: None,
            limit: None,
            refresh: false,
        };
        let url = |words: &[(&str, &str)]| {
            crate::v2::search_url(
                "https://api.tradestation.com",
                &crate::source::index_criteria(&ask(words)),
            )
        };
        assert_eq!(
            url(&[("search", "SPX")]),
            "https://api.tradestation.com/v2/data/symbols/search/C=IDX&N=SPX"
        );
        assert!(url(&[]).ends_with("/search/C=IDX"));
        assert!(url(&[("criteria", "C=IDX&Cnt=US")]).ends_with("/search/C=IDX&Cnt=US"));
    }
}
