//! The helpers a source reads its ask and its vendor's rows with: the ask's
//! words and its instant, a count, a text field, a row's item, a venue's word,
//! and the curated indices and futures roots a vendor's spelling is mapped off.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::data_request::continuous_rank;
use taji_brokerage::reference::FundamentalKind;
use taji_brokerage::{DataProduct, EquitySession, InstrumentClass, Subject};
use taji_types::{Timeframe, bar_start, px};

use super::chain::ChainWindow;
use super::{Unit, VendorError};

/// The refusal for a fundamentals `kind` word that is none of the kinds a source serves.
pub const KIND_REFUSAL: &str =
    "kind: one of income balance cash_flow ratios analyst short_interest short_volume float";

/// The curated indices, `symbol,financedatabase,name`: Taji's spelling, the
/// ticker FinanceDatabase lists it under, its name.
pub const INDICES: &str = include_str!("../../listings/indices.csv");
/// The curated futures roots, `root,name,exchange,months,tick,point_value`.
pub const FUTURES: &str = include_str!("../../listings/futures_roots.csv");

/// The `market` a hotlist ask means without one: every US listing,
/// the US exchanges; else an exchange as its pill names it.
pub const EVERY_US: &str = "US";

/// The ask word a roster pull carries, its value the venue's asset class.
pub const ROSTER: &str = "roster";

/// The zone every session bound is named in.
const NEW_YORK: &str = "America/New_York";

/// The keys of the items a listing's `symbols` word names (`equity:KO`),
/// upper-cased; the wire refuses text that is no item.
pub fn listed_keys(ask: &Unit) -> Option<Vec<String>> {
    ask.words.get("symbols").map(|v| {
        v.split(',')
            .filter_map(|s| s.trim().parse::<Subject>().ok())
            .map(|item| item.key().to_ascii_uppercase())
            .collect()
    })
}

/// A listing row for a member the venue or `listings` names.
pub fn member(symbol: &Value, exchange: &Value, name: &Value) -> Value {
    json!({
        "symbol": symbol,
        "exchange": exchange,
        "name": name,
        "tradable": true,
        "expiry": null,
        "facts": {},
    })
}

/// A row's item off the type its vendor states, `word` its vendor's own:
/// `class`'s item of `symbol`, else `<word>:<symbol>`, which names no kind
/// Taji has, so the hub drops the row.
#[must_use]
pub fn stated_item(class: Option<InstrumentClass>, word: &str, symbol: &str) -> String {
    class
        .and_then(|class| Subject::of_row(class, symbol).ok())
        .map_or_else(
            || format!("{}:{symbol}", word.to_ascii_lowercase()),
            |item| item.to_string(),
        )
}

/// A `Stated::Filings` candidate's word the kernel's statements join adds,
/// never a wire one: the earliest period end, `YYYY-MM-DD`, a spine row can
/// take.
pub const PERIODS_FROM: &str = "periods_from";

/// How far before the read's clock an instant still asks about now: a `to`
/// the wire defaulted to its own clock arrives a moment old.
pub const NOW_SLACK: i64 = 60;

/// The past instant `ask` reads at: its `to` where that is no tail's, more
/// than [`NOW_SLACK`] before `now`; `None` is a read at now.
#[must_use]
pub fn unit_at(ask: &Unit, now: i64) -> Option<i64> {
    let tail = ask.product == DataProduct::Bars && ask.from.is_none() && ask.limit.is_some();
    ask.to.filter(|at| !tail && *at < now - NOW_SLACK)
}

/// The ask's `kind`. The hub's client parse (`fundamental_kind`) has checked it,
/// so a refusal here is a path that skipped the parse.
pub fn kind(ask: &Unit) -> Result<FundamentalKind, VendorError> {
    ask.words
        .get("kind")
        .and_then(|kind| FundamentalKind::of_word(kind))
        .ok_or_else(|| VendorError::Ask(KIND_REFUSAL.into()))
}

/// The ask's `word`, `default` where absent; a value outside `words` is the
/// ask's 400.
pub fn one_of<'a>(
    ask: &'a Unit,
    word: &str,
    default: &'a str,
    words: &[&str],
) -> Result<&'a str, VendorError> {
    let value = ask.words.get(word).map_or(default, String::as_str);
    if words.contains(&value) {
        return Ok(value);
    }
    Err(VendorError::Ask(format!(
        "{word} {value}: one of {}",
        words.join(" ")
    )))
}

/// A chain ask's underlying, what a source spells: bare (`SPX`, `AAPL`,
/// `ESZ26`) and its class (an index, an equity, a dated future).
///
/// # Errors
/// [`VendorError::Vendor`] off a `chains` ask naming none, as a symbol-less
/// read of any product is.
pub fn underlying(ask: &Unit) -> Result<(String, InstrumentClass), VendorError> {
    let asked =
        (ask.asked.as_ref()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?;
    let class = asked
        .class()
        .ok_or_else(|| VendorError::Ask(format!("{asked} is no chain underlying")))?;
    Ok((taji_brokerage::chain::bare_underlying(&asked.key()), class))
}

/// The symbology other than a raw symbol `item` is read by, a source's
/// `symbology` word: `continuous` for a `.c.` roll (`ES.c.0`), `parent` for a
/// root's every contract; `None` for an item one raw symbol names.
#[must_use]
pub fn symbology(item: &Subject) -> Option<&'static str> {
    match item {
        Subject::Continuous { spelling } if spelling.to_ascii_lowercase().contains(".c.") => {
            Some("continuous")
        }
        Subject::Parent { .. } => Some("parent"),
        _ => None,
    }
}

/// What a point ask buys: the UTC day of the New York date of `ask.to`, else
/// of `now`.
#[must_use]
pub fn point_span(ask: &Unit, now: i64) -> (i64, i64) {
    let at = ask.to.unwrap_or(now);
    let day = jiff::Timestamp::from_second(at)
        .ok()
        .and_then(|ts| ts.in_tz("America/New_York").ok())
        .and_then(|zoned| zoned.date().to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
        .map_or(at - at.rem_euclid(86_400), |day| {
            day.timestamp().as_second()
        });
    (day, day + 86_400)
}

/// [`ChainWindow`] off `ask`'s words at `now` (its `to` where it names one):
/// [`super::chain::chain_window`].
///
/// # Errors
/// [`VendorError::Ask`] for a malformed word, or an `expiry*` word beside a
/// `dte*` one.
pub fn chain_window(ask: &Unit, now: i64) -> Result<ChainWindow, VendorError> {
    super::chain::chain_window(&ask.words, ask.to, now).map_err(VendorError::Ask)
}

/// A vendor's contract count: a JSON number or its text; `Ok(None)` where it
/// states none, or a negative.
///
/// # Errors
/// A fraction, which is no whole contract count: the row's parse error.
pub fn count(v: &Value) -> Result<Option<u64>, String> {
    whole_count(px::from_json(v))
}

/// [`count`] of a figure already read.
///
/// # Errors
/// As [`count`].
pub fn whole_count(n: Option<rust_decimal::Decimal>) -> Result<Option<u64>, String> {
    use rust_decimal::prelude::ToPrimitive;
    match n.filter(|n| !n.is_sign_negative()) {
        None => Ok(None),
        Some(n) if n.fract().is_zero() => Ok(n.to_u64()),
        Some(n) => Err(format!("count {n} is no whole count")),
    }
}

/// A non-empty trimmed string.
pub fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// A vendor's HTML story as plain text, or `None` where nothing is left:
/// tags dropped (a `script` or `style` with its content), a block end a blank
/// line, `<br>` a line break, entities decoded once.
pub fn html_text(value: &Value) -> Option<String> {
    const BLOCKS: [&str; 17] = [
        "p",
        "div",
        "li",
        "ul",
        "ol",
        "tr",
        "table",
        "blockquote",
        "section",
        "article",
        "pre",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
    ];
    let html = value.as_str()?;
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find(['<', '&']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('&') {
            let entity = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
                let c = entity_char(&rest[1..end])?;
                Some((c, end + 1))
            });
            if let Some((c, len)) = entity {
                out.push(c);
                rest = &rest[len..];
            } else {
                out.push('&');
                rest = &rest[1..];
            }
        } else if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
        } else if let Some(end) = rest.find('>') {
            let tag = &rest[1..end];
            let name = tag
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            rest = &rest[end + 1..];
            if !tag.starts_with('/') && matches!(name.as_str(), "script" | "style") {
                let close = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&close).map_or("", |at| {
                    rest[at..].find('>').map_or("", |end| &rest[at + end + 1..])
                });
            } else if name == "br" {
                out.push('\n');
            } else if BLOCKS.contains(&name.as_str()) {
                out.push_str("\n\n");
            }
        } else {
            out.push('<');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in out.split('\n').chain([""]) {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line.trim());
        }
    }
    (!paragraphs.is_empty()).then(|| paragraphs.join("\n\n"))
}

/// The character a named or numeric HTML entity (`amp`, `#38`, `#x26`) means.
fn entity_char(name: &str) -> Option<char> {
    if let Some(digits) = name.strip_prefix('#') {
        let code = match digits.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => digits.parse().ok()?,
        };
        return char::from_u32(code).map(|c| if c == '\u{a0}' { ' ' } else { c });
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "hellip" => '\u{2026}',
        _ => return None,
    })
}

/// `city, state`, either alone where the other is missing.
pub fn place(city: &Value, state: &Value) -> Option<String> {
    match (text(city), text(state)) {
        (Some(city), Some(state)) => Some(format!("{city}, {state}")),
        (city, state) => city.or(state),
    }
}

/// Each listing venue's ISO 10383 MIC and every spelling a source gives it,
/// the first the window's word: a brokerage's asset `exchange` enum, a gateway
/// venue's primary exchange and futures exchange, a brokerage's exchange table,
/// another's `NYSE Arca`, a futures venue's exchange names, the listings' words,
/// and a data source's MICs. `PAXOS`, a gateway venue's crypto venue, has no MIC.
pub const VENUES: &[(&str, &[&str])] = &[
    ("XNAS", &["NASDAQ"]),
    ("XNYS", &["NYSE"]),
    ("ARCX", &["ARCA", "NYSEARCA", "NYSE Arca"]),
    ("XASE", &["AMEX"]),
    ("BATS", &["BATS"]),
    ("IEXG", &["IEX"]),
    ("OTCM", &["OTC", "PINK"]),
    ("XCME", &["CME"]),
    ("XCBT", &["CBOT"]),
    ("XNYM", &["NYMEX"]),
    ("XCEC", &["COMEX"]),
    ("IFUS", &["NYBOT"]),
    ("XCBO", &["CBOE"]),
    ("XCBF", &["CFE"]),
];

/// The window's word for `mic`, `None` for a MIC [`VENUES`] lacks.
#[must_use]
pub fn exchange_name(mic: &str) -> Option<&'static str> {
    VENUES
        .iter()
        .find(|(m, _)| m.eq_ignore_ascii_case(mic))
        .map(|(_, words)| words[0])
}

/// `now`'s New York date, as the table's `expiry` compares.
pub fn today(now: i64) -> String {
    jiff::Timestamp::from_second(now)
        .ok()
        .and_then(|at| at.in_tz("America/New_York").ok())
        .map_or_else(String::new, |at| at.date().to_string())
}

/// Whether an `instrument` read takes `item`: a continuous future only at
/// its front rank, the only one that trades.
///
/// # Errors
/// Why, for a later rank (`NQ2!`, `NQ.c.1`) or a spelling of none.
pub fn front_only(item: &Subject) -> Result<(), String> {
    match item {
        Subject::Continuous { spelling } if continuous_rank(spelling) != Some(0) => Err(format!(
            "{item}: only the front contract trades; pick a dated contract"
        )),
        _ => Ok(()),
    }
}

/// The RTH session `now` (Unix seconds) falls in, as `(open, close)`. `None` on
/// a day the market does not trade.
///
/// The NYSE calendar, not a venue read: the bounds are a pure function of the
/// date, so nothing polls a venue for them.
#[must_use]
pub fn session_bounds(now: i64) -> Option<(i64, i64)> {
    let session = calendar::session_at(
        SessionCalendar::UsEquities,
        jiff::Timestamp::from_second(now).ok()?,
    )?;
    Some((session.open.as_second(), session.close.as_second()))
}

/// The 24/5 trading day `now` falls in ([`calendar::h24`]).
#[must_use]
pub fn h24_bounds(now: i64) -> Option<(i64, i64)> {
    let (open, close) =
        calendar::h24(calendar::h24_date(jiff::Timestamp::from_second(now).ok()?)?)?;
    Some((open.as_second(), close.as_second()))
}

/// Whether `ts` is inside its own day's RTH session.
#[must_use]
pub fn in_session(ts: jiff::Timestamp) -> bool {
    session_bounds(ts.as_second()).is_some_and(|(open, close)| {
        let secs = ts.as_second();
        (open..=close).contains(&secs)
    })
}

/// Whether `ts` is inside a US equities 24/5 trading day.
#[must_use]
pub fn in_h24(ts: jiff::Timestamp) -> bool {
    h24_bounds(ts.as_second()).is_some_and(|(open, close)| (open..close).contains(&ts.as_second()))
}

/// The extended session `now` falls in, as `(open, close)`: 04:00 ET to four
/// hours past the RTH close.
#[must_use]
pub fn extended_bounds(now: i64) -> Option<(i64, i64)> {
    let cal = SessionCalendar::UsEquities;
    let session = calendar::session_at(cal, jiff::Timestamp::from_second(now).ok()?)?;
    let (open, close) = calendar::extended(cal, session.date)?;
    Some((open.as_second(), close.as_second()))
}

/// Whether `ts` is inside its own day's extended session.
#[must_use]
pub fn in_extended(ts: jiff::Timestamp) -> bool {
    extended_bounds(ts.as_second())
        .is_some_and(|(open, close)| (open..close).contains(&ts.as_second()))
}

/// One trade session of an instrument class, `[open, close)` in Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// The session's open, in Unix seconds.
    pub open: i64,
    /// The session's close, in Unix seconds.
    pub close: i64,
    /// UTC midnight of the trade date, the daily bucket.
    pub date: i64,
}

/// The trade session of the `class` item `symbol` that `ts` falls in: NYSE regular hours for an
/// equity, an index's and an index or ETF option's to ten and fifteen minutes past
/// ([`calendar::close_lag`]), `None` on a closed day; for a future, its root's
/// Globex session ([`SessionCalendar::globex`], dated by its close; `None` in
/// the daily halt, a break, the weekend and a holiday CME closes; an early RTH
/// close halts Globex too); the UTC day for crypto; `None` for forex, whose
/// daily bar is the vendor's UTC day.
#[must_use]
pub fn trade_session(symbol: &str, class: InstrumentClass, ts: jiff::Timestamp) -> Option<Session> {
    match class {
        InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Index => {
            let us = calendar::us_session(class, symbol, ts.in_tz(NEW_YORK).ok()?.date())?;
            Some(Session {
                open: us.open.as_second(),
                close: us.close.as_second(),
                date: bar_start(us.open.as_second(), Timeframe::Daily),
            })
        }
        InstrumentClass::Future | InstrumentClass::FutureOption => {
            let cal = SessionCalendar::of_class(class, symbol)?;
            let (open, close) = calendar::globex_session(cal, ts)?;
            Some(Session {
                open: open.as_second(),
                close: close.as_second(),
                date: bar_start(close.as_second(), Timeframe::Daily),
            })
        }
        InstrumentClass::Crypto => {
            let open = bar_start(ts.as_second(), Timeframe::Daily);
            Some(Session {
                open,
                close: open + 86_400,
                date: open,
            })
        }
        InstrumentClass::Forex => None,
    }
}

/// Whether `symbol` trades at `ts` ([`calendar::trades_at`]): a crypto pair always, a forex
/// pair inside its [`calendar::forex_day`], a future inside its [`trade_session`], anything
/// else inside its extended session.
#[must_use]
pub fn trade_live(symbol: &str, class: InstrumentClass, ts: jiff::Timestamp) -> bool {
    calendar::trades_at(symbol, class, ts)
}

/// `body` with `number` replaced by `masked` in every string.
#[must_use]
pub fn mask(body: Value, number: &str, masked: &str) -> Value {
    match body {
        Value::String(s) => Value::String(s.replace(number, masked)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| mask(v, number, masked)).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(k, v)| (k, mask(v, number, masked)))
                .collect(),
        ),
        other => other,
    }
}

/// The New York session `date` as `[midnight, next midnight)` UTC seconds.
#[must_use]
pub fn ny_day(date: jiff::civil::Date) -> Option<(i64, i64)> {
    let tz = jiff::tz::TimeZone::get("America/New_York").ok()?;
    let start = |d: jiff::civil::Date| {
        d.to_zoned_datetime(tz.clone())
            .ok()
            .map(|z| z.timestamp().as_second())
    };
    Some((start(date)?, start(date.tomorrow().ok()?)?))
}

/// The ask's `session` word; absent is its [`default_session`].
#[must_use]
pub fn session(ask: &Unit) -> EquitySession {
    ask.words
        .get("session")
        .and_then(|word| EquitySession::of_wire(word))
        .unwrap_or_else(|| default_session(ask.class, &ask.words))
}

/// The session a unit of `class` with `words` and no `session` word reads:
/// [`EquitySession::default_for`] its `timeframe` word, daily where it has none.
#[must_use]
pub fn default_session(class: InstrumentClass, words: &BTreeMap<String, String>) -> EquitySession {
    let timeframe = words
        .get("timeframe")
        .and_then(|word| Timeframe::from_word(word));
    EquitySession::default_for(class, timeframe.unwrap_or(Timeframe::Daily))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_echoing_the_number_comes_back_masked() {
        let body = json!({"account_number": "TEST00001", "rows": [{"account": "TEST00001", "n": 1}],
                          "note": "TEST00001 and more"});
        assert_eq!(
            mask(body, "TEST00001", "****0001"),
            json!({"account_number": "****0001", "rows": [{"account": "****0001", "n": 1}],
                   "note": "****0001 and more"})
        );
    }

    #[test]
    fn html_becomes_plain_paragraphs() {
        let text = |html: &str| html_text(&json!(html));
        assert_eq!(
            text("<p>AT&amp;T</p><p>b</p><script>x</script>").as_deref(),
            Some("AT&T\n\nb")
        );
        assert_eq!(
            text("<div class=\"a\">One<br/>two &#8212; &#x41; &lt;i&gt; &amp;lt; &bogus;</div><STYLE>p{}</STYLE><!-- c -->")
                .as_deref(),
            Some("One\ntwo \u{2014} A <i> &lt; &bogus;")
        );
        assert_eq!(
            text("plain\n\ntext, a < b").as_deref(),
            Some("plain\n\ntext, a < b")
        );
        for none in ["", "  ", "<script>x</script>", "<p>&nbsp;</p>"] {
            assert_eq!(text(none), None, "{none:?}");
        }
        assert_eq!(html_text(&Value::Null), None);
    }
}
