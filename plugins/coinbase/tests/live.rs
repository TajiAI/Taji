//! Coinbase's live suite (the contract: `taji-live`'s header): `cargo test -p taji-coinbase
//! --test live -- --ignored --test-threads=1`. Public, no key. A run that cannot reach
//! the socket's host prints SKIP.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::Value;
use taji_coinbase::feed::{Channel, Feed};
use taji_plugin::vendor::{TickEvent, tick_channel, ticks};
use tokio_tungstenite::tungstenite::Message;

/// Whether the socket's host answers a TCP open, else the test's SKIP line.
async fn reached(word: &str) -> bool {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect((taji_coinbase::HOST, 443)),
    )
    .await;
    let up = matches!(open, Ok(Ok(_)));
    if !up {
        taji_live::cell("coinbase", "crypto", word, "SKIP host unreachable");
    }
    up
}

/// `product`'s stream of `BTC/USD` for 10 s through the plugin's own socket loop.
async fn stream(product: &str, channel: Channel) -> Vec<TickEvent> {
    let (tx, mut rx) = tick_channel(4096);
    let feed = Feed::new(channel, "BTC/USD");
    let task = tokio::spawn(taji_coinbase::stream::run(
        taji_coinbase::stream::URL.into(),
        feed,
        tx,
    ));
    let mut events = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    while let Ok(Ok(event)) = tokio::time::timeout_at(until, rx.recv()).await {
        events.push(event);
    }
    task.abort();
    taji_live::note(&format!(
        "coinbase {product}: {} events in 10 s",
        events.len()
    ));
    events
}

/// The book's best levels, sent every 100 ms at most, bids below asks.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "streams advanced-trade-ws.coinbase.com"]
async fn depth() {
    if !reached("depth").await {
        return;
    }
    let events = stream("depth", Channel::Level2).await;
    let frames: Vec<_> = (events.iter())
        .map(|e| match e {
            TickEvent::Batch(batch) => batch,
            other => panic!("a depth frame, not {other:?}"),
        })
        .collect();
    assert!(
        (10..=101).contains(&frames.len()),
        "{} frames in 10 s",
        frames.len()
    );
    let last = frames.last().unwrap();
    assert!(last.num_rows() > 100, "{} levels", last.num_rows());
    taji_live::cell(
        "coinbase",
        "crypto",
        "depth",
        &format!("PASS {} frames, {} levels", frames.len(), last.num_rows()),
    );
}

/// Prints with a price, a size and a stamp.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "streams advanced-trade-ws.coinbase.com"]
async fn trades() {
    if !reached("trades").await {
        return;
    }
    let events = stream("trades", Channel::MarketTrades).await;
    assert!(!events.is_empty(), "no print in 10 s");
    for event in &events {
        let TickEvent::Trade(t) = event else {
            panic!("a print, not {event:?}")
        };
        assert!(t.price > Decimal::ZERO && t.size.is_some() && t.ts_event.is_some());
    }
    taji_live::cell(
        "coinbase",
        "crypto",
        "trades",
        &format!("PASS {} prints", events.len()),
    );
}

/// Which side `market_trades.side` states: one socket holds `level2`, `market_trades` and
/// `heartbeats` for 60 s, and each print is placed against the book's mid as it stood when
/// the print arrived. A taker buy lifts the ask, so it prints above the mid. Also counts the
/// messages whose `sequence_num` is not the last + 1 across the three channels.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "streams advanced-trade-ws.coinbase.com"]
async fn side_probe() {
    if !reached("side").await {
        return;
    }
    let (mut ws, _) = tokio_tungstenite::connect_async(taji_coinbase::stream::URL)
        .await
        .expect("the socket");
    let mut book = Feed::new(Channel::Level2, "BTC/USD");
    for text in [
        book.control("subscribe"),
        Feed::new(Channel::MarketTrades, "BTC/USD").control("subscribe"),
        r#"{"type":"subscribe","channel":"heartbeats"}"#.into(),
    ] {
        ws.send(Message::text(text)).await.unwrap();
    }
    // [side][above, at mid, below]
    let mut seen = std::collections::BTreeMap::<String, [u32; 3]>::new();
    let (mut last, mut skips) = (None::<u64>, 0u32);
    let until = tokio::time::Instant::now() + Duration::from_secs(60);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, ws.next()).await {
        let Message::Text(text) = message else {
            continue;
        };
        let msg: Value = serde_json::from_str(text.as_str()).unwrap();
        if let Some(seq) = msg["sequence_num"].as_u64() {
            skips += u32::from(last.is_some_and(|l| seq != l + 1));
            last = Some(seq);
        }
        if msg["channel"] == "market_trades" {
            let (Some((bid, _)), Some((ask, _))) = (book.book().best_bid(), book.book().best_ask())
            else {
                continue;
            };
            let mid = (bid + ask) / Decimal::TWO;
            let updates = (msg["events"].as_array().into_iter().flatten())
                .filter(|e| e["type"] == "update")
                .flat_map(|e| e["trades"].as_array().into_iter().flatten());
            for trade in updates {
                let price: Decimal = trade["price"].as_str().unwrap().parse().unwrap();
                let at = match price.cmp(&mid) {
                    std::cmp::Ordering::Greater => 0,
                    std::cmp::Ordering::Equal => 1,
                    std::cmp::Ordering::Less => 2,
                };
                seen.entry(trade["side"].as_str().unwrap().to_string())
                    .or_default()[at] += 1;
            }
        } else {
            // Its own sequence check would resubscribe; the probe counts gaps instead.
            let mut alone = msg.clone();
            alone.as_object_mut().unwrap().remove("sequence_num");
            book.take(&alone, ticks::now_ns());
        }
    }
    let lines: Vec<String> = (seen.iter())
        .map(|(side, [above, at, below])| {
            format!("{side}: {above} above mid, {at} at mid, {below} below mid")
        })
        .collect();
    taji_live::note(&format!(
        "coinbase side probe, 60 s of BTC-USD: {}; sequence skips {skips}",
        lines.join("; ")
    ));
    assert!(!seen.is_empty(), "no print in 60 s");
}

/// The keyless REST prints of BTC-USD: newest first, `after=<trade_id>` the ones before it.
const REST: &str = "https://api.exchange.coinbase.com/products/BTC-USD/trades";
const ADVANCED: &str = "https://api.coinbase.com/api/v3/brokerage/market/products/BTC-USD/ticker";

/// One REST page: status, rows, body bytes.
async fn page(http: &reqwest::Client, limit: u32, after: Option<u64>) -> (u16, Vec<Value>, usize) {
    let mut ask = http.get(REST).query(&[("limit", limit)]);
    if let Some(after) = after {
        ask = ask.query(&[("after", after)]);
    }
    let answer = ask.send().await.expect("a REST answer");
    let status = answer.status().as_u16();
    let body = answer.bytes().await.expect("a REST body");
    let rows = serde_json::from_slice(&body).unwrap_or_default();
    (status, rows, body.len())
}

fn id_of(row: &Value) -> u64 {
    row["trade_id"].as_u64().expect("a trade_id")
}

fn second_of(row: &Value) -> i64 {
    let time: jiff::Timestamp = row["time"].as_str().unwrap().parse().unwrap();
    time.as_second()
}

/// A page that answers: a refusal is counted into `refused`, waited out a second and re-asked.
async fn served(
    http: &reqwest::Client,
    limit: u32,
    after: Option<u64>,
    refused: &mut Vec<u16>,
) -> (Vec<Value>, usize) {
    loop {
        let (status, rows, len) = page(http, limit, after).await;
        if status == 200 {
            return (rows, len);
        }
        refused.push(status);
        assert!(refused.len() < 40, "still refused: {refused:?}");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The newest print before `second`, by bisecting the ids: each is one request.
async fn last_before(http: &reqwest::Client, newest: u64, second: i64) -> u64 {
    let (mut low, mut high) = (1, newest);
    while high - low > 1 {
        let mid = low.midpoint(high);
        tokio::time::sleep(Duration::from_millis(150)).await;
        let (rows, _) = served(http, 1, Some(mid + 1), &mut Vec::new()).await;
        if second_of(&rows[0]) < second {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// Sends `rate` pages a second for 15 s, each its own thousand ids: (sent, 429s, other
/// refusals, seconds).
async fn paced(http: &reqwest::Client, rate: u32, newest: u64) -> (u32, u32, u32, f64) {
    let mut asks = tokio::task::JoinSet::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1) / rate);
    let start = tokio::time::Instant::now();
    for i in 0..rate * 15 {
        tick.tick().await;
        let http = http.clone();
        let after = newest - u64::from(i) * 1000;
        asks.spawn(async move { page(&http, 1000, Some(after)).await.0 });
    }
    let (mut limited, mut other) = (0, 0);
    while let Some(status) = asks.join_next().await {
        match status.unwrap() {
            200 => {}
            429 => limited += 1,
            _ => other += 1,
        }
    }
    (rate * 15, limited, other, start.elapsed().as_secs_f64())
}

/// Every page from `newest` back to id `floor`, asked at 8 a second without waiting for the
/// one before, as contiguous ids allow: (pages, distinct ids above `floor`, refusals by status,
/// seconds).
async fn at_once(
    http: &reqwest::Client,
    newest: u64,
    floor: u64,
) -> (u64, usize, std::collections::BTreeMap<u16, u32>, f64) {
    let mut asks = tokio::task::JoinSet::new();
    let mut tick = tokio::time::interval(Duration::from_millis(125));
    let start = tokio::time::Instant::now();
    let pages = (newest - floor).div_ceil(1000);
    for i in 0..pages {
        tick.tick().await;
        let http = http.clone();
        asks.spawn(async move {
            let mut refused = Vec::new();
            let (rows, _) = served(&http, 1000, Some(newest + 1 - i * 1000), &mut refused).await;
            (rows, refused)
        });
    }
    let mut ids = std::collections::HashSet::new();
    let mut refused = std::collections::BTreeMap::new();
    while let Some(answer) = asks.join_next().await {
        let (rows, statuses) = answer.unwrap();
        ids.extend(rows.iter().map(id_of).filter(|id| *id > floor));
        for status in statuses {
            *refused.entry(status).or_default() += 1;
        }
    }
    (pages, ids.len(), refused, start.elapsed().as_secs_f64())
}

/// The socket's prints of 5 s against the REST rows of the same ids, read 3 s after:
/// (seen, found, equal, newer than REST's newest).
async fn seam(http: &reqwest::Client) -> (usize, usize, usize, usize) {
    let (mut ws, _) = tokio_tungstenite::connect_async(taji_coinbase::stream::URL)
        .await
        .expect("the socket");
    let subscribe = Feed::new(Channel::MarketTrades, "BTC/USD").control("subscribe");
    ws.send(Message::text(subscribe)).await.unwrap();
    let mut socket = std::collections::BTreeMap::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, ws.next()).await {
        let Message::Text(text) = message else {
            continue;
        };
        let msg: Value = serde_json::from_str(text.as_str()).unwrap();
        let updates = (msg["events"].as_array().into_iter().flatten())
            .filter(|e| e["type"] == "update")
            .flat_map(|e| e["trades"].as_array().into_iter().flatten());
        for t in updates {
            socket.insert(
                t["trade_id"].as_str().unwrap().parse::<u64>().unwrap(),
                t.clone(),
            );
        }
    }
    let first = *socket.keys().next().expect("a print in 5 s");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let (mut rest, mut after) = (std::collections::BTreeMap::new(), None);
    while after.is_none_or(|a| a > first) {
        let (rows, _) = served(http, 1000, after, &mut Vec::new()).await;
        after = rows.last().map(id_of);
        rest.extend(rows.into_iter().map(|r| (id_of(&r), r)));
    }
    let decimal = |v: &Value| v.as_str().unwrap().parse::<Decimal>().unwrap();
    let found = socket.keys().filter(|id| rest.contains_key(id)).count();
    let equal = (socket.iter())
        .filter_map(|(id, ws)| rest.get(id).map(|r| (ws, r)))
        .filter(|(ws, r)| {
            decimal(&ws["price"]) == decimal(&r["price"])
                && decimal(&ws["size"]) == decimal(&r["size"])
                && ws["side"]
                    .as_str()
                    .unwrap()
                    .eq_ignore_ascii_case(r["side"].as_str().unwrap())
        })
        .count();
    let newest = *rest.keys().next_back().unwrap();
    let ahead = socket.keys().filter(|id| **id > newest).count();
    (socket.len(), found, equal, ahead)
}

/// How far back and how fast the keyless REST prints page: from now to 00:00 UTC (the
/// `session` anchor of a spot coin), the rate that draws a 429, the previous UTC day's
/// size, and whether ids and sides are the socket's.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads api.exchange.coinbase.com"]
async fn trade_history_reach() {
    if !reached("history").await {
        return;
    }
    let http = reqwest::Client::builder()
        .user_agent("taji-probe")
        .build()
        .unwrap();
    let (seen, found, equal, ahead) = seam(&http).await;
    taji_live::note(&format!(
        "seam: {seen} socket prints, {found} REST ids found, {equal} equal in price, size and side, \
         {ahead} newer than REST's newest"
    ));

    let now = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000;
    let midnight = now - now % 86_400;
    let start = tokio::time::Instant::now();
    let (mut pages, mut rows, mut bytes, mut gaps) = (0u32, 0, 0, 0);
    let (mut refused, mut slowest) = (Vec::new(), Duration::ZERO);
    let (mut newest, mut after, mut hour) = (0, None, None);
    loop {
        let asked = tokio::time::Instant::now();
        let (got, len) = served(&http, 1000, after, &mut refused).await;
        slowest = slowest.max(asked.elapsed());
        pages += 1;
        rows += got.len();
        bytes += len;
        for row in &got {
            gaps += u32::from(after.is_some_and(|a| id_of(row) + 1 != a));
            after = Some(id_of(row));
            newest = newest.max(id_of(row));
        }
        let oldest = second_of(got.last().expect("an empty page before 00:00"));
        if hour.is_none() && oldest < now - 3600 {
            hour = Some((pages, rows, bytes, start.elapsed().as_secs_f64()));
        }
        if oldest < midnight {
            break;
        }
        assert!(pages < 2000, "2,000 pages short of 00:00");
    }
    let secs = start.elapsed().as_secs_f64();
    taji_live::note(&format!(
        "to 00:00 UTC ({} s ago): {pages} pages, {rows} rows, {bytes} bytes, {secs:.1} s, \
         {:.1} pages/s one at a time, slowest page {:.1} s, refusals {refused:?}, {gaps} id breaks",
        now - midnight,
        f64::from(pages) / secs,
        slowest.as_secs_f64()
    ));
    if let Some((pages, rows, bytes, secs)) = hour {
        taji_live::note(&format!(
            "last hour: {pages} pages, {rows} rows, {bytes} bytes, {secs:.1} s"
        ));
    }
    let (_, sample, _) = page(&http, 1, None).await;
    taji_live::note(&format!("a time: {}", sample[0]["time"]));

    let today = last_before(&http, newest, midnight).await;
    let yesterday = last_before(&http, newest, midnight - 86_400).await;
    taji_live::note(&format!(
        "previous UTC day: {} trade ids, {} pages of 1,000",
        today - yesterday,
        (today - yesterday).div_ceil(1000)
    ));
    let (_, first, _) = page(&http, 1, Some(2)).await;
    taji_live::note(&format!("oldest reachable: id 1 at {}", first[0]["time"]));

    tokio::time::sleep(Duration::from_secs(3)).await;
    let (asked, ids, refused, secs) = at_once(&http, newest, today).await;
    taji_live::note(&format!(
        "to 00:00 UTC at once, 8 asks/s: {asked} pages, {ids} of {} ids, refusals {refused:?}, {secs:.1} s",
        newest - today
    ));

    for rate in [6, 8, 10, 12, 16] {
        tokio::time::sleep(Duration::from_secs(10)).await;
        let (sent, limited, other, secs) = paced(&http, rate, newest).await;
        taji_live::note(&format!(
            "{rate} pages/s asked: {sent} sent in {secs:.1} s, {limited} 429s, {other} other refusals"
        ));
        if limited > 0 {
            break;
        }
    }

    for limit in [1000, 1001] {
        let answer = (http.get(ADVANCED))
            .query(&[("limit", limit)])
            .query(&[("start", midnight), ("end", midnight + 3600)])
            .send()
            .await
            .expect("an Advanced Trade answer");
        let status = answer.status().as_u16();
        let body: Value =
            serde_json::from_slice(&answer.bytes().await.unwrap()).unwrap_or_default();
        let trades = body["trades"].as_array().map_or(&[][..], Vec::as_slice);
        taji_live::note(&format!(
            "advanced ticker limit={limit} over 00:00-01:00: {status}, {} rows, newest {}, oldest {}",
            trades.len(),
            trades.first().map_or(&Value::Null, |t| &t["time"]),
            trades.last().map_or(&Value::Null, |t| &t["time"]),
        ));
    }
    taji_live::cell(
        "coinbase",
        "crypto",
        "history",
        &format!("PASS {pages} pages to 00:00 UTC"),
    );
}

/// The source's read of a 5-minute span an hour ago against the endpoint walked from its
/// newest page: the same prints, in id order, each its time, price, size and aggressor.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads api.exchange.coinbase.com"]
async fn trade_history_read() {
    if !reached("history read").await {
        return;
    }
    let now = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000;
    let (from, to) = (now - 3_900, now - 3_600);
    let rest = taji_coinbase::rest::Rest::new(taji_coinbase::rest::URL);
    let start = tokio::time::Instant::now();
    let (rows, clamped) = rest.trades("BTC/USD", from, to).await.expect("the read");
    let read_s = start.elapsed().as_secs_f64();
    assert!(!clamped, "{} rows clamped", rows.len());

    let http = reqwest::Client::builder()
        .user_agent("taji-probe")
        .build()
        .unwrap();
    let (mut walked, mut after, mut refused) = (Vec::new(), None, Vec::new());
    loop {
        let (page, _) = served(&http, 1000, after, &mut refused).await;
        after = page.last().map(id_of);
        let oldest = second_of(page.last().expect("a page before the span"));
        walked.extend(
            page.into_iter()
                .filter(|r| (from..to).contains(&second_of(r))),
        );
        if oldest < from {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    walked.sort_by_key(id_of);
    let decimal = |v: &Value| v.as_str().unwrap().parse::<Decimal>().unwrap();
    let taker = |side: &str| if side == "buy" { "sell" } else { "buy" };
    let expected: Vec<_> = (walked.iter())
        .map(|r| {
            let ns = ticks::rfc3339_ns(&r["time"]).unwrap();
            (
                ns,
                decimal(&r["price"]),
                decimal(&r["size"]),
                taker(r["side"].as_str().unwrap()),
            )
        })
        .collect();
    let got: Vec<_> = (rows.iter())
        .map(|r| {
            let ns = r["ts_event"].as_str().unwrap().parse::<i64>().unwrap();
            (
                ns,
                decimal(&r["price"]),
                decimal(&r["size"]),
                r["aggressor"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(!expected.is_empty(), "no print in the span");
    assert_eq!(got, expected);
    taji_live::cell(
        "coinbase",
        "crypto",
        "history read",
        &format!(
            "PASS {} prints of {from}..{to} in {read_s:.1} s, equal to the endpoint's",
            rows.len()
        ),
    );
}
