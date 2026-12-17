//! Bitstamp's live suite (the contract: `taji-live`'s header): `cargo test -p taji-bitstamp
//! --test live -- --ignored --test-threads=1 --nocapture`. Public, no key. A run that cannot
//! reach the socket's host prints SKIP.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_bitstamp::decode;
use taji_plugin::vendor::brokerage::{DataProduct, EquitySession, InstrumentClass};
use taji_plugin::vendor::{OrderAction, OrderEvent, Source as _, TickAsk, TickEvent, ticks};
use tokio_tungstenite::tungstenite::Message;

/// One `live_orders` event as it arrived: the event, its arrival.
struct Seen {
    event: OrderEvent,
    at: Instant,
    /// Index in the socket's message order.
    seq: usize,
}

fn percentiles(mut v: Vec<f64>) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    format!(
        "n {} min {:.1} p10 {:.1} p50 {:.1} p90 {:.1} max {:.1}",
        v.len(),
        v[0],
        at(0.1),
        at(0.5),
        at(0.9),
        v[v.len() - 1]
    )
}

/// 60 s of BTC/USD on one socket (`live_orders_btcusd`, `live_trades_btcusd`) and one REST
/// `order_book` of `group=2` fetched once both subscriptions stand. Prints:
/// - per trade, whether its maker's `order_changed`/`order_deleted` (the event of that id whose
///   `microtimestamp` is nearest the trade's) arrives before or after the trade, and the gap;
///   the maker is the trade's order id resting in the book (snapshot or created earlier);
/// - `live_trades.type` against the book's mid when the trade arrived, and against which id
///   rested (a taker buy lifts a resting sell);
/// - the snapshot's `microtimestamp` against the events buffered before it and arriving after it,
///   and whether the snapshot holds the orders those events name;
/// - whether `order_changed`'s `amount_str` is what remains (`amount_at_create - amount_traded`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "streams ws.bitstamp.net"]
async fn probe() {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(("ws.bitstamp.net", 443)),
    )
    .await;
    if !matches!(open, Ok(Ok(_))) {
        taji_live::cell("bitstamp", "crypto", "probe", "SKIP host unreachable");
        return;
    }
    let (mut ws, _) = tokio_tungstenite::connect_async(taji_bitstamp::URL)
        .await
        .expect("the socket");
    for channel in ["live_orders_btcusd", "live_trades_btcusd"] {
        let sub = json!({"event": "bts:subscribe", "data": {"channel": channel}});
        ws.send(Message::text(sub.to_string())).await.unwrap();
    }
    let mut seen: Vec<Seen> = Vec::new();
    // (trade, its microtimestamp in ns, arrival, message index, best bid and ask then)
    type Arrived = (
        decode::Trade,
        i64,
        Instant,
        usize,
        Option<(Decimal, Decimal)>,
    );
    let mut trades: Vec<Arrived> = Vec::new();
    let mut book: HashMap<u64, OrderEvent> = HashMap::new();
    let mut created: HashSet<u64> = HashSet::new();
    let (mut acks, mut remains, mut remains_not) = (0, 0u32, 0u32);
    let mut snap: Option<(decode::Snapshot, usize)> = None;
    let mut fetch: Option<tokio::task::JoinHandle<Value>> = None;
    let mut seq = 0usize;
    let until = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(task) = fetch.as_mut().filter(|t| t.is_finished()) {
            let body = task.await.unwrap();
            fetch = None;
            let s = decode::snapshot(&body).expect("a group=2 order book");
            for e in &s.events {
                if e.action == OrderAction::Add {
                    book.insert(e.order_id, *e);
                }
            }
            // Buffered events newer than the snapshot apply on top.
            for s2 in seen.iter().filter(|x| x.event.ts_event > s.ts_event) {
                apply(&mut book, &s2.event);
            }
            snap = Some((s, seq));
        }
        let Ok(Some(Ok(message))) = tokio::time::timeout_at(
            until.min(tokio::time::Instant::now() + Duration::from_millis(50)),
            ws.next(),
        )
        .await
        else {
            if tokio::time::Instant::now() >= until {
                break;
            }
            continue;
        };
        let Message::Text(text) = message else {
            continue;
        };
        let msg: Value = serde_json::from_str(text.as_str()).unwrap();
        let now = Instant::now();
        seq += 1;
        if msg["event"] == "bts:subscription_succeeded" {
            acks += 1;
            if acks == 2 {
                fetch = Some(tokio::spawn(async {
                    reqwest::get(taji_bitstamp::order_book_url(taji_bitstamp::REST, "btcusd"))
                        .await
                        .unwrap()
                        .json::<Value>()
                        .await
                        .unwrap()
                }));
            }
        } else if let Some(event) = decode::order(&msg) {
            if msg["event"] == "order_changed" {
                let d = &msg["data"];
                let num = |k: &str| d[k].as_str().unwrap().parse::<Decimal>().unwrap();
                if num("amount_at_create") - num("amount_traded") == num("amount_str") {
                    remains += 1;
                } else {
                    remains_not += 1;
                }
            }
            if event.action == OrderAction::Add {
                created.insert(event.order_id);
            }
            if snap.is_some() {
                apply(&mut book, &event);
            }
            seen.push(Seen {
                event,
                at: now,
                seq,
            });
        } else if let Some(t) = decode::trade(&msg, "BTC/USD", ticks::now_ns()) {
            let mts = t.tick.ts_event.unwrap();
            let mid = snap.is_some().then(|| best(&book)).flatten();
            trades.push((t, mts, now, seq, mid));
        }
    }

    let Some((snap, snap_seq)) = snap else {
        panic!("no snapshot in 60 s");
    };
    let in_snap: HashSet<u64> = (snap.events.iter()).map(|e| e.order_id).collect();

    // Trade against its maker's event.
    let mut by_id: HashMap<u64, Vec<&Seen>> = HashMap::new();
    for s in &seen {
        if s.event.action != OrderAction::Add {
            by_id.entry(s.event.order_id).or_default().push(s);
        }
    }
    let (mut before, mut after, mut none, mut no_maker) = (0u32, 0u32, 0u32, 0u32);
    let (mut gaps_before, mut gaps_after, mut mts_diffs) = (Vec::new(), Vec::new(), Vec::new());
    let mut actions = HashMap::<String, u32>::new();
    // [type][above, at, below mid]
    let mut vs_mid = [[0u32; 3]; 2];
    // [type][resting sell (taker buy), resting buy (taker sell)]
    let mut vs_rest = [[0u32; 2]; 2];
    for (t, mts, at, tseq, mid) in &trades {
        let kind =
            usize::from(t.tick.aggressor == Some(taji_plugin::vendor::brokerage::Aggressor::Sell));
        let rested = |id: u64| {
            in_snap.contains(&id)
                || seen.iter().any(|s| {
                    s.event.order_id == id && s.event.action == OrderAction::Add && s.seq < *tseq
                })
        };
        let (buy, sell) = (rested(t.buy_order_id), rested(t.sell_order_id));
        let maker = match (buy, sell) {
            (false, true) => {
                vs_rest[kind][0] += 1;
                t.sell_order_id
            }
            (true, false) => {
                vs_rest[kind][1] += 1;
                t.buy_order_id
            }
            _ => {
                no_maker += 1;
                continue;
            }
        };
        if let Some((bid, ask)) = mid {
            let mid = (bid + ask) / Decimal::TWO;
            vs_mid[kind][match t.tick.price.cmp(&mid) {
                std::cmp::Ordering::Greater => 0,
                std::cmp::Ordering::Equal => 1,
                std::cmp::Ordering::Less => 2,
            }] += 1;
        }
        let Some(event) = (by_id.get(&maker).into_iter().flatten())
            .min_by_key(|s| (s.event.ts_event - mts).abs())
        else {
            none += 1;
            continue;
        };
        *actions
            .entry(format!("{:?}", event.event.action))
            .or_default() += 1;
        mts_diffs.push((event.event.ts_event - mts) as f64 / 1e6);
        let ms = |a: Instant, b: Instant| a.duration_since(b).as_secs_f64() * 1e3;
        if event.seq < *tseq {
            before += 1;
            gaps_before.push(ms(*at, event.at));
        } else {
            after += 1;
            gaps_after.push(ms(event.at, *at));
        }
    }

    // The snapshot against the events around it.
    let buffered = seen.iter().filter(|s| s.seq <= snap_seq);
    let (mut buf_old, mut buf_new) = (0u32, 0u32);
    for s in buffered {
        if s.event.ts_event <= snap.ts_event {
            buf_old += 1;
        } else {
            buf_new += 1;
        }
    }
    let late = (seen.iter())
        .filter(|s| s.seq > snap_seq && s.event.ts_event <= snap.ts_event)
        .count();
    let deleted_by: HashMap<u64, i64> = (seen.iter())
        .filter(|s| s.event.action == OrderAction::Remove)
        .map(|s| (s.event.order_id, s.event.ts_event))
        .collect();
    let (mut old_live_in, mut old_live_out, mut new_in, mut new_out, mut gone_in) =
        (0u32, 0u32, 0u32, 0u32, 0u32);
    for s in seen.iter().filter(|s| s.event.action == OrderAction::Add) {
        let id = s.event.order_id;
        let has = in_snap.contains(&id);
        if s.event.ts_event <= snap.ts_event {
            if deleted_by.get(&id).is_some_and(|&d| d <= snap.ts_event) {
                continue;
            }
            if has {
                old_live_in += 1
            } else {
                old_live_out += 1
            }
        } else if has {
            new_in += 1;
        } else {
            new_out += 1;
        }
    }
    for (_, &d) in deleted_by.iter().filter(|(id, _)| in_snap.contains(id)) {
        gone_in += u32::from(d <= snap.ts_event);
    }

    let lines = [
        format!(
            "bitstamp probe, 60 s of BTC/USD: {} order events, {} trades, snapshot of {} orders",
            seen.len(),
            trades.len(),
            snap.events.len() - 1
        ),
        format!(
            "maker event vs trade: {before} before, {after} after, {none} with no maker event, {no_maker} with no one resting id; actions {actions:?}"
        ),
        format!(
            "arrival gap, maker event before trade (ms): {}",
            percentiles(gaps_before)
        ),
        format!(
            "arrival gap, maker event after trade (ms): {}",
            percentiles(gaps_after)
        ),
        format!(
            "microtimestamp, maker event minus trade (ms): {}",
            percentiles(mts_diffs)
        ),
        format!(
            "type 0: {} above / {} at / {} below mid; type 1: {} above / {} at / {} below mid",
            vs_mid[0][0], vs_mid[0][1], vs_mid[0][2], vs_mid[1][0], vs_mid[1][1], vs_mid[1][2]
        ),
        format!(
            "type 0: resting sell {} / resting buy {}; type 1: resting sell {} / resting buy {}",
            vs_rest[0][0], vs_rest[0][1], vs_rest[1][0], vs_rest[1][1]
        ),
        format!(
            "snapshot: buffered before it {buf_old} at or older / {buf_new} newer than its microtimestamp; {late} arriving after it were at or older"
        ),
        format!(
            "snapshot holds: created at or before it and not deleted by then {old_live_in} in / {old_live_out} out; created after it {new_in} in / {new_out} out; deleted at or before it yet in it {gone_in}"
        ),
        format!("order_changed amount_str is what remains: {remains} yes / {remains_not} no"),
        format!("created during the run {}", created.len()),
    ];
    for line in lines {
        taji_live::note(&line);
    }
    assert!(!seen.is_empty() && !trades.is_empty());
}

async fn reached(word: &str) -> bool {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect((taji_bitstamp::HOST, 443)),
    )
    .await;
    let up = matches!(open, Ok(Ok(_)));
    if !up {
        taji_live::cell("bitstamp", "crypto", word, "SKIP host unreachable");
    }
    up
}

fn ask(product: DataProduct) -> TickAsk {
    TickAsk {
        class: InstrumentClass::Crypto,
        product,
        asked: "crypto:BTC/USD".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::Regular,
    }
}

/// Each side's levels, best first: price and the size resting there.
fn levels(book: &HashMap<u64, OrderEvent>, bid: bool) -> Vec<(Decimal, Decimal)> {
    let mut at = std::collections::BTreeMap::<Decimal, Decimal>::new();
    for o in book.values().filter(|o| o.bid == bid) {
        *at.entry(o.price).or_default() += o.size;
    }
    let mut levels: Vec<_> = at.into_iter().collect();
    if bid {
        levels.reverse();
    }
    levels
}

/// 20 s of BTC/USD through the provider's own streams: a fresh REST order book against
/// the `depth` session's order events folded by id (as the kernel's book folds them) up
/// to that book's `microtimestamp`, 2 s after it was fetched, their top 20 levels a side
/// compared; the `trades` stream's prints counted. Events in flight explain a residue.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "streams ws.bitstamp.net"]
async fn depth_folds_to_the_order_book() {
    if !reached("depth").await {
        return;
    }
    let bitstamp = taji_bitstamp::source::Bitstamp::new();
    let cx = taji_plugin::Cx::new(taji_bitstamp::ID, taji_plugin::Post::new(|_| {}));
    let (tx, mut ticks) = taji_plugin::vendor::tick_channel(1024);
    let _prints = bitstamp
        .open_ticks(&cx, &ask(DataProduct::Trades), tx.clone())
        .unwrap();
    let (tx, mut orders) = tx.with_orders(65_536);
    let _depth = bitstamp
        .open_ticks(&cx, &ask(DataProduct::Depth), tx)
        .unwrap();
    let mut log: Vec<OrderEvent> = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while let Ok(Some(e)) = tokio::time::timeout_at(until, orders.recv()).await {
        log.push(e);
    }
    let newest = log.iter().map(|e| e.ts_event).max().unwrap_or_default();
    let body = reqwest::get(taji_bitstamp::order_book_url(taji_bitstamp::REST, "btcusd"))
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let rest = decode::snapshot(&body).expect("a group=2 order book");
    // Events at or before the REST book's instant still in flight.
    let until = tokio::time::Instant::now() + Duration::from_secs(2);
    while let Ok(Some(e)) = tokio::time::timeout_at(until, orders.recv()).await {
        log.push(e);
    }
    // The session's book at the REST book's instant.
    let mut book: HashMap<u64, OrderEvent> = HashMap::new();
    let (mut fills, mut gaps, mut whole) = (0u32, 0u32, false);
    for e in log.iter().filter(|e| e.ts_event <= rest.ts_event) {
        match e.action {
            OrderAction::Clear => book.clear(),
            OrderAction::Fill => fills += 1,
            OrderAction::Gap => gaps += 1,
            _ => apply(&mut book, e),
        }
        whole |= e.last;
    }
    let mut prints = 0u32;
    while let Ok(event) = ticks.try_recv() {
        prints += u32::from(matches!(event, TickEvent::Trade(t) if t.aggressor.is_some()));
    }
    let mut snapshot = HashMap::new();
    for e in &rest.events {
        apply(&mut snapshot, e);
    }
    let (mut matched, mut compared) = (0usize, 0usize);
    for bid in [true, false] {
        let ours = levels(&book, bid);
        let theirs = levels(&snapshot, bid);
        for level in theirs.iter().take(20) {
            compared += 1;
            matched += usize::from(ours.iter().take(20).any(|l| l == level));
        }
    }
    let fraction = matched as f64 / compared.max(1) as f64;
    taji_live::note(&format!(
        "bitstamp depth, 20 s of BTC/USD: {} order events ({fills} fills, {gaps} gaps); the REST \
         book, fetched with the socket {:.0} ms past its microtimestamp, holds {} orders, the \
         session's book at that instant {}: {matched}/{compared} of the top 20 levels a side \
         match ({:.0}%); {prints} prints with their aggressor",
        log.len(),
        (newest - rest.ts_event) as f64 / 1e6,
        rest.events.len() - 1,
        book.len(),
        fraction * 100.0,
    ));
    assert!(whole, "the session's book never came whole");
    taji_live::cell(
        "bitstamp",
        "crypto",
        "depth",
        &format!(
            "{} {matched}/{compared} levels",
            if fraction >= 0.9 { "PASS" } else { "FAIL" }
        ),
    );
    taji_live::cell(
        "bitstamp",
        "crypto",
        "trades",
        &format!("PASS {prints} prints"),
    );
    assert!(fraction >= 0.9, "{matched}/{compared} levels match");
}

fn apply(book: &mut HashMap<u64, OrderEvent>, e: &OrderEvent) {
    match e.action {
        OrderAction::Add | OrderAction::Modify => {
            book.insert(e.order_id, *e);
        }
        OrderAction::Remove => {
            book.remove(&e.order_id);
        }
        _ => {}
    }
}

/// The best bid and ask of the book as folded.
fn best(book: &HashMap<u64, OrderEvent>) -> Option<(Decimal, Decimal)> {
    let bid = book.values().filter(|o| o.bid).map(|o| o.price).max()?;
    let ask = book.values().filter(|o| !o.bid).map(|o| o.price).min()?;
    Some((bid, ask))
}
