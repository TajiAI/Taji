//! Decoders for the bodies Legend's Snapshot widget loads (the dora feed, the earnings list, forex
//! fundamentals), captured off the tap. Pure: a field that is missing or the wrong type decodes as `None`.

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::reference;

/// A string that is not empty.
fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// A JSON number or numeric string as a decimal.
fn dec(v: &Value) -> Option<Decimal> {
    match v {
        Value::String(s) => s.trim().parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

/// An RFC 3339 instant as UTC seconds, a fraction rounded up: a floored second would be knowable before it was.
fn instant(v: &Value) -> Option<i64> {
    let at: jiff::Timestamp = v.as_str()?.parse().ok()?;
    Some(at.as_second() + i64::from(at.subsec_nanosecond() > 0))
}

/// Each `results[].contents[]` story of a dora feed body as a `news` row, knowable when published (the feed
/// states no update instant); a story without an id, headline or publish time is dropped. `symbols` are the
/// instruments and assets it names, `category` its group's.
pub(crate) fn news_rows(body: &Value) -> Vec<reference::news::Row> {
    let mut out = Vec::new();
    for group in body["results"].as_array().into_iter().flatten() {
        for content in group["contents"].as_array().into_iter().flatten() {
            let data = &content["data"];
            let (Some(id), Some(headline), Some(published_utc)) = (
                text(&content["id"]),
                text(&data["title"]),
                instant(&data["published_at"]),
            ) else {
                continue;
            };
            let mut symbols: Vec<String> = Vec::new();
            for symbol in ["related_instruments", "related_assets"]
                .iter()
                .flat_map(|k| data[k].as_array().into_iter().flatten())
                .filter_map(|r| text(&r["symbol"]))
            {
                if !symbols.contains(&symbol) {
                    symbols.push(symbol);
                }
            }
            out.push(reference::news::Row {
                id,
                symbols,
                knowable_utc: published_utc,
                published_utc,
                headline,
                summary: text(&data["preview_text"]),
                url: text(&data["url"]),
                author: text(&data["authors"]),
                source: text(&data["source"]),
                image_url: text(&data["media"]["url"]),
                category: text(&group["category"]),
                kind: text(&content["content_type"]),
                popularity: dec(&data["popularity"]),
                reactions: data["feedback"]["positive_count"].as_i64(),
                ..Default::default()
            });
        }
    }
    out
}

/// `feed` cut to its `limit` newest stories ([`news_rows`]'), a tie kept in feed order, a story listed under two
/// groups kept once.
pub(crate) fn keep_newest(feed: &mut Value, limit: usize) {
    let mut rows = news_rows(feed);
    if rows.len() <= limit {
        return;
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.published_utc));
    let mut kept: Vec<String> = Vec::new();
    for row in rows {
        if kept.len() < limit && !kept.contains(&row.id) {
            kept.push(row.id);
        }
    }
    for group in feed["results"].as_array_mut().into_iter().flatten() {
        if let Some(contents) = group["contents"].as_array_mut() {
            contents.retain(|c| {
                c["id"]
                    .as_str()
                    .and_then(|id| kept.iter().position(|k| k == id))
                    .map(|at| kept.remove(at))
                    .is_some()
            });
        }
    }
}

/// One quarter's earnings call and report time off a `/marketdata/earnings/` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) year: i64,
    pub(crate) quarter: i64,
    pub(crate) call_utc: Option<i64>,
    /// `broadcast_url` alone: `replay_url` is not read.
    pub(crate) call_url: Option<String>,
    pub(crate) report_time: Option<String>,
}

/// Each `results[]` quarter of an earnings body, in body order; a row without a year and quarter is dropped.
pub(crate) fn earnings_call(body: &Value) -> Vec<Call> {
    body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(Call {
                year: row["year"].as_i64()?,
                quarter: row["quarter"].as_i64()?,
                call_utc: instant(&row["call"]["datetime"]),
                call_url: text(&row["call"]["broadcast_url"]),
                report_time: text(&row["report"]["time"]),
            })
        })
        .collect()
}

/// A pair's `details` columns off its forex fundamentals body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CryptoDetails {
    pub(crate) market_cap: Option<Decimal>,
    pub(crate) high_52w: Option<Decimal>,
    pub(crate) low_52w: Option<Decimal>,
    pub(crate) description: Option<String>,
}

pub(crate) fn crypto_details(body: &Value) -> CryptoDetails {
    CryptoDetails {
        market_cap: dec(&body["market_cap"]),
        high_52w: dec(&body["high_52_weeks"]),
        low_52w: dec(&body["low_52_weeks"]),
        description: text(&body["description"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feed() -> Value {
        json!({"next": null, "previous": null, "results": [
            {"category": "news", "contents": [
                {"id": "s1", "content_type": "article", "data": {
                    "source": "Wire", "title": "Headline one", "published_at": "2026-12-01T14:30:00.250000Z",
                    "url": "https://example.test/a", "preview_text": "Preview one", "authors": "A. Writer",
                    "media": {"url": "https://example.test/a.png", "width": 1, "height": 1},
                    "popularity": 12.5, "feedback": {"positive_count": 3},
                    "related_instruments": [{"symbol": "AAA"}, {"symbol": "BBB"}],
                    "related_assets": [{"symbol": "AAA"}, {"symbol": "CCC"}]}},
                {"id": "s2", "content_type": "video", "data": {
                    "source": "Wire", "title": "Headline two", "published_at": "2026-12-02T09:00:00Z",
                    "preview_text": null, "popularity": "7"}},
            ]},
            {"category": "earnings", "contents": [
                {"id": "s3", "content_type": "article", "data": {"title": "Headline three", "published_at": "2026-12-03T00:00:00Z"}},
                {"id": "s4", "data": {"title": "No time"}},
                {"data": {"title": "No id", "published_at": "2026-12-03T00:00:00Z"}},
            ]},
        ]})
    }

    /// Bodies with no story and no quarter to read.
    fn malformed() -> [Value; 4] {
        [
            json!(null),
            json!([]),
            json!({"results": "x"}),
            json!({"results": [{"contents": 3}, 4]}),
        ]
    }

    #[test]
    fn news_maps_every_story_a_missing_field_none_and_a_malformed_body_empty() {
        let rows = news_rows(&feed());
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["s1", "s2", "s3"]);
        let a = &rows[0];
        assert_eq!(a.headline, "Headline one");
        assert_eq!(a.summary.as_deref(), Some("Preview one"));
        assert_eq!(a.author.as_deref(), Some("A. Writer"));
        assert_eq!(a.source.as_deref(), Some("Wire"));
        assert_eq!(a.url.as_deref(), Some("https://example.test/a"));
        assert_eq!(a.image_url.as_deref(), Some("https://example.test/a.png"));
        assert_eq!(a.category.as_deref(), Some("news"));
        assert_eq!(a.kind.as_deref(), Some("article"));
        assert_eq!(a.popularity, Some(Decimal::new(125, 1)));
        assert_eq!(a.reactions, Some(3));
        assert_eq!(a.symbols, ["AAA", "BBB", "CCC"]);
        assert_eq!(a.published_utc, 1_796_135_401);
        assert_eq!(a.knowable_utc, a.published_utc);

        let b = &rows[1];
        assert_eq!(b.summary, None);
        assert_eq!(b.author, None);
        assert_eq!(b.image_url, None);
        assert_eq!(b.reactions, None);
        assert_eq!(b.popularity, Some(Decimal::from(7)));
        assert!(b.symbols.is_empty());
        assert_eq!(rows[2].kind.as_deref(), Some("article"));

        for body in malformed() {
            assert!(news_rows(&body).is_empty(), "{body}");
        }
        let wrong = json!({"results": [{"contents": [{"id": 1, "data": {"title": 2, "published_at": 3}}]}]});
        assert!(news_rows(&wrong).is_empty(), "each field of a wrong type");
    }

    /// A story the feed lists under two groups is one story: the limit counts it once.
    #[test]
    fn a_limit_keeps_the_newest_stories_one_listed_twice_counted_once() {
        let kept =
            |feed: &Value| -> Vec<String> { news_rows(feed).into_iter().map(|r| r.id).collect() };
        let mut cut = feed();
        keep_newest(&mut cut, 2);
        assert_eq!(kept(&cut), ["s2", "s3"]);
        let mut whole = feed();
        keep_newest(&mut whole, 3);
        assert_eq!(whole, feed());

        let story =
            |id: &str, at: &str| json!({"id": id, "data": {"title": id, "published_at": at}});
        let mut twice = json!({"results": [
            {"category": "news", "contents": [story("a", "2026-12-03T00:00:00Z"), story("b", "2026-12-02T00:00:00Z")]},
            {"category": "earnings", "contents": [story("a", "2026-12-03T00:00:00Z")]},
        ]});
        keep_newest(&mut twice, 1);
        assert_eq!(kept(&twice), ["a"]);
    }

    fn earnings() -> Value {
        json!({"results": [
            {"symbol": "AAA", "year": 2026, "quarter": 3,
             "report": {"date": "2026-10-30", "time": "16:30:00", "timing": "amc", "verified": true},
             "call": {"datetime": "2026-10-30T21:00:00Z", "broadcast_url": "https://example.test/live",
                      "replay_url": "https://example.test/replay"}},
            {"symbol": "AAA", "year": 2026, "quarter": 2,
             "report": {"date": "2026-07-30", "time": "bad", "timing": "amc", "verified": true},
             "call": {"datetime": "2026-07-30T21:00:00Z", "broadcast_url": null, "replay_url": "https://example.test/r2"}},
            {"symbol": "AAA", "year": 2026, "quarter": 4, "report": {}, "call": null},
            {"symbol": "AAA", "quarter": 1},
        ]})
    }

    #[test]
    fn earnings_call_is_per_quarter_leaves_replay_and_reads_a_malformed_body_empty() {
        let calls = earnings_call(&earnings());
        assert_eq!(calls.len(), 3);
        assert_eq!(
            calls[0],
            Call {
                year: 2026,
                quarter: 3,
                call_utc: Some(1_793_394_000),
                call_url: Some("https://example.test/live".into()),
                report_time: Some("16:30:00".into()),
            }
        );
        assert_eq!(calls[1].call_url, None);
        assert_eq!(calls[1].call_utc, Some(1_785_445_200));
        assert_eq!(
            (
                calls[2].call_utc,
                calls[2].call_url.as_deref(),
                calls[2].report_time.as_deref()
            ),
            (None, None, None)
        );
        for body in malformed() {
            assert!(earnings_call(&body).is_empty(), "{body}");
        }
    }

    #[test]
    fn crypto_details_reads_number_and_strings_and_any_other_as_none() {
        let d = crypto_details(&json!({
            "market_cap": 1_250_000_000_000_i64, "high_52_weeks": "125000.50", "low_52_weeks": "60000",
            "description": "A synthetic coin.", "volume": 5
        }));
        assert_eq!(d.market_cap, Some(Decimal::from(1_250_000_000_000_i64)));
        assert_eq!(d.high_52w, Some(Decimal::new(12_500_050, 2)));
        assert_eq!(d.low_52w, Some(Decimal::from(60_000)));
        assert_eq!(d.description.as_deref(), Some("A synthetic coin."));
        let bad =
            crypto_details(&json!({"market_cap": "x", "high_52_weeks": [], "description": ""}));
        assert_eq!(bad, CryptoDetails::default());
        assert_eq!(crypto_details(&json!(null)), CryptoDetails::default());
    }
}
