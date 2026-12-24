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
    fn a_v2_url_is_its_allow_listed_prefix_and_its_words_escaped() {
        let [search, suggest, tickbars, lists] = V2_PREFIXES else {
            panic!("four prefixes: {V2_PREFIXES:?}")
        };
        for (case, url, path) in [
            (
                "one tick, one bar back",
                tickbars_url(BASE, "AAPL"),
                format!("{tickbars}AAPL/1/1"),
            ),
            ("the lists", symbollists_url(BASE), (*lists).to_string()),
            (
                "a list's members, a slash in its id",
                symbollist_members_url(BASE, "NDQ/100"),
                format!("{lists}NDQ%2F100/symbols"),
            ),
            (
                "a search keeps its criteria's separators",
                search_url(BASE, "N=AAPL&C=Stock"),
                format!("{search}N=AAPL&C=Stock"),
            ),
            (
                "a search escapes a space",
                search_url(BASE, "N=A B"),
                format!("{search}N=A%20B"),
            ),
            (
                "a suggest with top and filter",
                suggest_url(BASE, "APP", Some(25), Some("Category eq 'Stock'")),
                format!("{suggest}APP?$top=25&$filter=Category%20eq%20%27Stock%27"),
            ),
            (
                "a suggest alone, an ampersand in its text",
                suggest_url(BASE, "A&B", None, None),
                format!("{suggest}A%26B"),
            ),
            (
                "a suggest with a filter alone",
                suggest_url(BASE, "100%", None, Some("x")),
                format!("{suggest}100%25?$filter=x"),
            ),
        ] {
            assert_eq!(url, format!("{BASE}{path}"), "{case}");
        }
        assert_eq!(
            op(&symbollist_members_url(BASE, "SP500")),
            Some("symbollists")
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
