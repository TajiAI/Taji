//! Kraken's live suite (the contract: `taji-live`'s header): `cargo test -p
//! taji-kraken --test live -- --ignored --test-threads=1`. Public, no key, no
//! order; the socket is dialled through the crate's own `stream::run`. A run that
//! cannot reach `ws.kraken.com` prints SKIP.

use std::time::Duration;

use arrow::array::AsArray;
use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use taji_kraken::stream;
use taji_plugin::vendor::brokerage::read::dec_at;
use taji_plugin::vendor::brokerage::{Aggressor, DataProduct};
use taji_plugin::vendor::{TickEvent, TickRx, tick_channel};
use tokio_tungstenite::tungstenite::Message;

const SYMBOL: &str = "BTC/USD";

async fn reached(word: &str) -> bool {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect((taji_kraken::HOST, 443)),
    )
    .await;
    let up = matches!(open, Ok(Ok(_)));
    if !up {
        taji_live::cell("kraken", "crypto", word, "SKIP ws.kraken.com unreachable");
    }
    up
}

/// One whole-book frame: its row count and best bid and ask (level 0).
struct Book {
    rows: usize,
    bid: Decimal,
    ask: Decimal,
}

fn book_of(event: TickEvent) -> Book {
    let TickEvent::Batch(batch) = event else {
        panic!("a depth frame, got {event:?}");
    };
    let sides = batch.column_by_name("side").unwrap().as_string::<i32>();
    let levels = batch.column_by_name("level").unwrap();
    let prices = batch.column_by_name("price").unwrap();
    let (mut bid, mut ask) = (None, None);
    for i in 0..batch.num_rows() {
        let level = levels
            .as_primitive::<arrow::datatypes::Int64Type>()
            .value(i);
        if level != 0 {
            continue;
        }
        let price = dec_at(prices.as_any().downcast_ref().unwrap(), i);
        match sides.value(i) {
            "bid" => bid = price,
            _ => ask = price,
        }
    }
    Book {
        rows: batch.num_rows(),
        bid: bid.expect("a best bid"),
        ask: ask.expect("a best ask"),
    }
}

/// Depth frames and trades of `SYMBOL` for `secs`; each trade with the latest
/// book received before it.
async fn stream_for(
    secs: u64,
) -> (
    Vec<Book>,
    Vec<(
        taji_plugin::vendor::brokerage::TradeTick,
        Option<(Decimal, Decimal)>,
    )>,
) {
    let ((dtx, mut depth), (ttx, mut trades)): ((_, TickRx), (_, TickRx)) =
        (tick_channel(4096), tick_channel(4096));
    let tasks = [
        tokio::spawn(stream::run(DataProduct::Depth, SYMBOL.into(), dtx)),
        tokio::spawn(stream::run(DataProduct::Trades, SYMBOL.into(), ttx)),
    ];
    let (mut books, mut prints): (Vec<Book>, Vec<_>) = (Vec::new(), Vec::new());
    let mut last = None;
    let end = tokio::time::sleep(Duration::from_secs(secs));
    tokio::pin!(end);
    loop {
        tokio::select! {
            () = &mut end => break,
            event = depth.recv() => {
                let book = book_of(event.expect("a depth frame"));
                last = Some((book.bid, book.ask));
                books.push(book);
            }
            event = trades.recv() => match event.expect("a trade") {
                TickEvent::Trade(t) => prints.push((t, last)),
                other => panic!("a trade, got {other:?}"),
            },
        }
    }
    tasks.iter().for_each(tokio::task::JoinHandle::abort);
    (books, prints)
}

/// Ten seconds of `BTC/USD`: a whole book on each emission, at most one per
/// 100 ms, uncrossed, a side up to 1,000 levels.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads ws.kraken.com"]
async fn depth_and_trades() {
    if !reached("depth").await {
        return;
    }
    let (books, prints) = stream_for(10).await;
    assert!(!books.is_empty(), "no book in 10 s");
    assert!(books.len() <= 101, "{} books in 10 s", books.len());
    assert!(books.iter().all(|b| b.bid < b.ask), "a crossed book");
    let rows = books.iter().map(|b| b.rows).max().unwrap();
    assert!((1000..=2000).contains(&rows), "{rows} rows");
    taji_live::cell(
        "kraken",
        "crypto",
        "depth",
        &format!(
            "PASS {} books, {rows} rows, {} trades in 10 s",
            books.len(),
            prints.len()
        ),
    );
}

/// The aggressor probe. Kraken documents a trade's `side` as the taker's. For
/// 60 s of `BTC/USD`, each trade is set against the latest book before it: a
/// taker buy prints at or above the book's mid, a taker sell at or below it. If
/// `side` were the maker's, those shares would be near zero, not near one; a
/// share short of one is the book it is set against already holding the fill
/// (the book is emitted every 100 ms), so the bar is not every trade.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads ws.kraken.com"]
async fn trade_side_is_the_taker() {
    if !reached("trades").await {
        return;
    }
    let (_, prints) = stream_for(60).await;
    let (mut buys, mut buys_at_mid, mut buys_at_ask) = (0, 0, 0);
    let (mut sells, mut sells_at_mid, mut sells_at_bid) = (0, 0, 0);
    for (t, book) in &prints {
        let Some((bid, ask)) = book else { continue };
        let mid = (bid + ask) / Decimal::TWO;
        match t.aggressor {
            Some(Aggressor::Buy) => {
                buys += 1;
                buys_at_mid += i32::from(t.price >= mid);
                buys_at_ask += i32::from(t.price >= *ask);
            }
            Some(Aggressor::Sell) => {
                sells += 1;
                sells_at_mid += i32::from(t.price <= mid);
                sells_at_bid += i32::from(t.price <= *bid);
            }
            None => panic!("a trade with no side: {t:?}"),
        }
    }
    let line = format!(
        "{} trades: buys {buys}, at or above mid {buys_at_mid}, at or above the ask {buys_at_ask}; \
         sells {sells}, at or below mid {sells_at_mid}, at or below the bid {sells_at_bid}",
        prints.len()
    );
    taji_live::note(&format!("PROBE kraken {SYMBOL} 60 s: {line}"));
    let (sided, agreeing) = (buys + sells, buys_at_mid + sells_at_mid);
    assert!(sided >= 20, "too few trades to tell: {line}");
    assert!(agreeing * 4 >= sided * 3, "{line}");
    taji_live::cell("kraken", "crypto", "trades", "PASS");
}

/// The keyless REST prints of XBT/USD: oldest first from `since`, at most 1,000.
const REST: &str = "https://api.kraken.com/0/public/Trades";

/// One REST print: `[price, volume, time, "b"|"s", "m"|"l", misc, trade_id]`.
type Row = (String, String, f64, String, String, String, u64);

/// One REST page: its rows and `last` (the next `since`), else the refusal's words.
async fn page(http: &reqwest::Client, since: &str) -> Result<(Vec<Row>, String, usize), String> {
    let ask = http
        .get(REST)
        .query(&[("pair", "XBTUSD"), ("since", since)]);
    let answer = ask.send().await.expect("a REST answer");
    let status = answer.status();
    let body = answer.bytes().await.expect("a REST body");
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let Some(result) = value["result"].as_object() else {
        return Err(format!("{status} {}", value["error"]));
    };
    let (_, rows) = result.iter().find(|(key, _)| *key != "last").expect("rows");
    let rows = serde_json::from_value(rows.clone()).expect("rows as documented");
    let last = result["last"].as_str().expect("last").to_owned();
    Ok((rows, last, body.len()))
}

/// A walk of the REST prints.
#[derive(Default)]
struct Walk {
    pages: u32,
    rows: usize,
    bytes: usize,
    /// Ids repeating or skipping the one before them.
    repeats: u32,
    breaks: u32,
    refused: Vec<String>,
    /// Pages and seconds before the first refusal.
    free: Option<(u32, f64)>,
    secs: f64,
}

/// Pages from `since` until a print at or past `until` or a short page. It asks as fast as
/// the answers come until the first refusal, then once a second.
async fn walk(http: &reqwest::Client, since: i64, until: Option<i64>) -> Walk {
    let mut walk = Walk::default();
    let (mut since, mut last_id) = (since.to_string(), None::<u64>);
    let start = tokio::time::Instant::now();
    loop {
        if walk.free.is_some() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let (rows, next, len) = match page(http, &since).await {
            Ok(page) => page,
            Err(why) => {
                walk.free
                    .get_or_insert((walk.pages, start.elapsed().as_secs_f64()));
                walk.refused.push(why);
                assert!(walk.refused.len() < 40, "still refused: {:?}", walk.refused);
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        walk.pages += 1;
        walk.rows += rows.len();
        walk.bytes += len;
        for row in &rows {
            if let Some(before) = last_id {
                walk.repeats += u32::from(row.6 <= before);
                walk.breaks += u32::from(row.6 > before + 1);
            }
            last_id = Some(row.6);
        }
        let done = until.is_some_and(|t| rows.last().is_some_and(|r| r.2 >= t as f64));
        if rows.len() < 1000 || done {
            break;
        }
        since = next;
        assert!(walk.pages < 1000, "1,000 pages");
    }
    walk.secs = start.elapsed().as_secs_f64();
    walk
}

fn said(what: &str, w: &Walk) {
    let free = w.free.map_or("no refusal".into(), |(pages, secs)| {
        format!("first refusal after {pages} pages in {secs:.1} s")
    });
    taji_live::note(&format!(
        "{what}: {} pages, {} rows, {} bytes, {:.1} s, {free}, refusals {:?}, {} repeated ids, {} id breaks",
        w.pages, w.rows, w.bytes, w.secs, w.refused, w.repeats, w.breaks
    ));
}

/// The socket's prints of 15 s against the REST rows of the same ids, read 3 s after:
/// (seen, found, equal).
async fn seam(http: &reqwest::Client) -> (usize, usize, usize) {
    let since = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000 - 10;
    let (mut ws, _) = tokio_tungstenite::connect_async(taji_kraken::URL)
        .await
        .expect("the socket");
    let subscribe = r#"{"method":"subscribe","params":{"channel":"trade","symbol":["BTC/USD"],"snapshot":false}}"#;
    ws.send(Message::text(subscribe)).await.unwrap();
    let mut socket = std::collections::BTreeMap::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, ws.next()).await {
        let Message::Text(text) = message else {
            continue;
        };
        let msg: serde_json::Value = serde_json::from_str(text.as_str()).unwrap();
        if msg["channel"] == "trade" {
            for t in msg["data"].as_array().into_iter().flatten() {
                socket.insert(t["trade_id"].as_u64().unwrap(), t.clone());
            }
        }
    }
    assert!(!socket.is_empty(), "no print in 15 s");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let (rows, _, _) = page(http, &since.to_string())
        .await
        .expect("the seam's page");
    let decimal = |s: &str| s.parse::<Decimal>().unwrap();
    let rest: std::collections::BTreeMap<_, _> = rows.into_iter().map(|r| (r.6, r)).collect();
    let found = socket.keys().filter(|id| rest.contains_key(id)).count();
    let equal = (socket.iter())
        .filter_map(|(id, ws)| rest.get(id).map(|r| (ws, r)))
        .filter(|(ws, r)| {
            decimal(&ws["price"].to_string()) == decimal(&r.0)
                && decimal(&ws["qty"].to_string()) == decimal(&r.1)
                && (ws["side"] == "buy") == (r.3 == "b")
        })
        .count();
    (socket.len(), found, equal)
}

/// How far back and how fast the keyless REST prints page: from 00:00 UTC (the `session`
/// anchor of a spot coin) to now, the previous UTC day whole, the rate that draws a
/// refusal, and whether ids and sides are the socket's.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads api.kraken.com"]
async fn trade_history_reach() {
    if !reached("history").await {
        return;
    }
    let http = reqwest::Client::builder()
        .user_agent("taji-probe")
        .build()
        .unwrap();
    let (seen, found, equal) = seam(&http).await;
    taji_live::note(&format!(
        "seam: {seen} socket prints, {found} REST ids found, {equal} equal in price, size and side"
    ));
    let (oldest, _, _) = page(&http, "0").await.expect("the oldest page");
    taji_live::note(&format!(
        "oldest reachable: id {} at epoch {}; a page holds {}",
        oldest[0].6,
        oldest[0].2,
        oldest.len()
    ));

    let now = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000;
    let midnight = now - now % 86_400;
    let today = walk(&http, midnight, None).await;
    said(&format!("00:00 UTC to now ({} s)", now - midnight), &today);
    said("the last hour", &walk(&http, now - 3600, None).await);
    said(
        "the previous UTC day",
        &walk(&http, midnight - 86_400, Some(midnight)).await,
    );

    for rate in [2u32, 4, 8, 16] {
        tokio::time::sleep(Duration::from_secs(10)).await;
        let mut asks = tokio::task::JoinSet::new();
        let mut tick = tokio::time::interval(Duration::from_secs(1) / rate);
        for i in 0..rate * 3 {
            tick.tick().await;
            let http = http.clone();
            let since = (midnight - i64::from(i) * 600).to_string();
            asks.spawn(async move { page(&http, &since).await.err() });
        }
        let refused: Vec<String> = asks.join_all().await.into_iter().flatten().collect();
        taji_live::note(&format!(
            "{rate} pages/s asked for 3 s: {} refused {:?}",
            refused.len(),
            refused.first()
        ));
        if !refused.is_empty() {
            break;
        }
    }
    taji_live::cell(
        "kraken",
        "crypto",
        "history",
        &format!("PASS {} pages to 00:00 UTC", today.pages),
    );
}

/// `rest::trades` over a 5-minute span an hour ago against the endpoint's own rows of
/// that span, read here apart: the same prints, in order, in price, size, side and instant.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads api.kraken.com"]
async fn trade_history_read() {
    if !reached("history").await {
        return;
    }
    let now = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000;
    let (from, to) = (now - 3600, now - 3300);
    let (prints, clamped) = taji_kraken::rest::shared()
        .trades(SYMBOL, from, to)
        .await
        .expect("the span");
    assert!(!clamped, "{} prints clamped", prints.len());

    let http = reqwest::Client::new();
    let (mut rows, mut since, mut seen) = (Vec::<Row>::new(), from.to_string(), 0);
    'pages: loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (page, last, _) = page(&http, &since).await.expect("a page");
        let full = page.len() == 1000;
        for row in page {
            if row.6 <= seen {
                continue;
            }
            seen = row.6;
            if row.2 >= to as f64 {
                break 'pages;
            }
            rows.push(row);
        }
        if !full {
            break;
        }
        since = last;
    }
    assert!(!rows.is_empty(), "no print in the span");
    assert_eq!(prints.len(), rows.len());
    let decimal = |s: &str| s.parse::<Decimal>().unwrap();
    for (print, row) in prints.iter().zip(&rows) {
        assert_eq!(print.price, decimal(&row.0));
        assert_eq!(print.size, Some(decimal(&row.1)));
        let side = match row.3.as_str() {
            "b" => Aggressor::Buy,
            _ => Aggressor::Sell,
        };
        assert_eq!(print.aggressor, Some(side));
        let ms = print.ts_event.unwrap() / 1_000_000;
        assert!(
            (ms - (row.2 * 1000.0) as i64).abs() <= 1,
            "{print:?} against {row:?}"
        );
    }
    taji_live::cell(
        "kraken",
        "crypto",
        "history",
        &format!("PASS {} prints of 5 min equal the endpoint's", prints.len()),
    );
}
