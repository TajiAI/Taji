//! `md/getChart` tiers of MES front on the demo market-data socket, against the
//! vendor: `TRADOVATE_NAME`, `_PASSWORD`, `_CID`, `_SEC` set, then
//! `cargo test -p taji-tradovate --test tiers_live -- --ignored --test-threads=1 native_tiers_on_tajis_grid --nocapture`.
//! Reads only; refuses any host but demo. Prints `TIER` lines.

use std::time::Duration;

mod common;

use futures_util::{SinkExt, StreamExt};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde_json::{Value, json};
use taji_brokerage::egress::Frame;
use taji_tradovate::{ACCESS_TOKEN, DEMO_URL, Session};
use tokio_tungstenite::tungstenite::Message;

const MD_DEMO: &str = "wss://md-demo.tradovateapi.com/v1/websocket";
/// CME equity-index Globex open, minutes after ET midnight.
const GLOBEX_OPEN: i64 = 18 * 60;
const WAIT: Duration = Duration::from_secs(30);

/// The front quarterly month's symbol, rolling on the 15th of its month.
fn front(today: Date) -> String {
    let (year, month, day) = (
        i64::from(today.year()),
        i64::from(today.month()),
        today.day(),
    );
    let (year, month) = [3, 6, 9, 12]
        .into_iter()
        .find(|m| *m > month || (*m == month && day < 15))
        .map_or((year + 1, 3), |m| (year, m));
    let code = ["H", "M", "U", "Z"][usize::try_from(month / 3 - 1).unwrap()];
    format!("MES{code}{}", year % 10)
}

struct Chart {
    bars: Vec<Timestamp>,
}

/// One `md/getChart`: the bars up to `eoh`, or the venue's refusal in words.
async fn get_chart(
    ws: &mut (
             impl SinkExt<Message, Error = tokio_tungstenite::tungstenite::Error>
             + StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
             + Unpin
         ),
    id: i64,
    symbol: &str,
    kind: &str,
    size: i64,
) -> Result<Chart, String> {
    let body = json!({
        "symbol": symbol,
        "chartDescription": {
            "underlyingType": kind,
            "elementSize": size,
            "elementSizeUnit": "UnderlyingUnits",
            "withHistogram": false,
        },
        "timeRange": { "asMuchAsElements": 500 },
    });
    ws.send(Message::text(format!("md/getChart\n{id}\n\n{body}")))
        .await
        .map_err(|e| e.to_string())?;
    let mut historical = None;
    let mut realtime = None;
    let mut bars = Vec::new();
    let mut beat = tokio::time::interval(Duration::from_millis(2500));
    let deadline = tokio::time::Instant::now() + WAIT;
    let outcome = loop {
        let frame = tokio::select! {
            _ = beat.tick() => {
                ws.send(Message::text("[]")).await.map_err(|e| e.to_string())?;
                continue;
            }
            f = tokio::time::timeout_at(deadline, ws.next()) => f,
        };
        let Ok(frame) = frame else {
            break Err(format!("no end of history in {WAIT:?}"));
        };
        let Message::Text(text) = frame.ok_or("closed")?.map_err(|e| e.to_string())? else {
            continue;
        };
        if text.as_bytes().first() != Some(&b'a') {
            continue;
        }
        let items: Vec<Value> = serde_json::from_str(&text[1..]).unwrap_or_default();
        let mut done = false;
        for item in items {
            if item["i"].as_i64() == Some(id) {
                if item["s"].as_i64() != Some(200) {
                    return Err(format!(
                        "status {} {}",
                        item["s"],
                        item["d"].as_str().unwrap_or_default()
                    ));
                }
                if let Some(text) = item["d"]["errorText"].as_str() {
                    return Err(text.to_string());
                }
                historical = item["d"]["historicalId"].as_i64();
                realtime = item["d"]["realtimeId"].as_i64();
            }
            for chart in item["d"]["charts"].as_array().into_iter().flatten() {
                if chart["id"].as_i64() != historical {
                    continue;
                }
                for bar in chart["bars"].as_array().into_iter().flatten() {
                    let at = bar["timestamp"].as_str().and_then(|t| t.parse().ok());
                    bars.push(at.ok_or_else(|| format!("bar stamp {}", bar["timestamp"]))?);
                }
                done |= chart["eoh"].as_bool().unwrap_or(false);
            }
        }
        if done {
            break Ok(());
        }
    };
    if let Some(sub) = realtime {
        let _ = ws
            .send(Message::text(format!(
                "md/cancelChart\n{}\n\n{{\"subscriptionId\":{sub}}}",
                id + 1000
            )))
            .await;
    }
    outcome?;
    bars.sort();
    Ok(Chart { bars })
}

#[tokio::test]
#[ignore = "live: demo host"]
async fn native_tiers_on_tajis_grid() {
    let Some(login) = common::demo_login() else {
        taji_live::cell("tradovate", "future", "tiers", "SKIP no_credentials");
        return;
    };
    let session = Session::shared(DEMO_URL, login.clone(), None);
    assert!(session.base().contains("demo."), "demo host only");
    assert!(MD_DEMO.contains("md-demo."), "demo host only");
    let et = TimeZone::get("America/New_York").unwrap();
    let symbol = front(
        taji_plugin::clock::now()
            .to_zoned_datetime(et.clone())
            .date(),
    );
    let found = session
        .get(&format!("/contract/find?name={symbol}"))
        .await
        .unwrap();
    println!("contract: {symbol} id={}", found["id"]);
    session.user_id().await.unwrap();

    let mut socket = login.dial(MD_DEMO, None).await.unwrap();
    loop {
        let Message::Text(text) = socket.ws().next().await.unwrap().unwrap() else {
            continue;
        };
        if text.starts_with('o') {
            break;
        }
    }
    let authorize = format!("authorize\n0\n\n{}", login.secret(ACCESS_TOKEN));
    socket.authenticate(Frame::Text(authorize)).await.unwrap();
    let mut ws = socket.into_ws();
    let authorized = loop {
        let Message::Text(text) = ws.next().await.unwrap().unwrap() else {
            continue;
        };
        if let Some(rest) = text.strip_prefix('a') {
            let items: Vec<Value> = serde_json::from_str(rest).unwrap_or_default();
            if let Some(item) = items.iter().find(|i| i["i"] == 0) {
                break item.clone();
            }
        }
    };
    println!("authorize: s={} d={}", authorized["s"], authorized["d"]);

    for (i, (kind, size)) in [
        ("MinuteBar", 1),
        ("MinuteBar", 5),
        ("MinuteBar", 30),
        ("MinuteBar", 60),
        ("MinuteBar", 240),
        ("DailyBar", 1),
    ]
    .into_iter()
    .enumerate()
    {
        let tier = match (kind, size) {
            ("DailyBar", _) => "1d".to_string(),
            (_, 60) => "1h".to_string(),
            (_, 240) => "4h".to_string(),
            (_, n) => format!("{n}m"),
        };
        let id = i64::try_from(i).unwrap() + 1;
        match get_chart(&mut ws, id, &symbol, kind, size).await {
            Err(why) => println!("TIER future {symbol} {tier} Globex refusal={why}"),
            Ok(chart) => {
                let minutes: Vec<i64> = chart
                    .bars
                    .iter()
                    .map(|t| {
                        let z = t.to_zoned_datetime(et.clone());
                        i64::from(z.hour()) * 60 + i64::from(z.minute())
                    })
                    .collect();
                let mut starts = minutes.clone();
                starts.sort_unstable();
                starts.dedup();
                let on = |m: i64| match size {
                    _ if kind == "DailyBar" => true,
                    1 => true,
                    n @ (5 | 30) => m % n == 0,
                    n => (m - GLOBEX_OPEN).rem_euclid(n) == 0,
                };
                let grid = if kind == "DailyBar" {
                    "n/a"
                } else if minutes.iter().all(|m| on(*m)) {
                    "on"
                } else {
                    "off"
                };
                let shown: Vec<String> = starts
                    .iter()
                    .take(6)
                    .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                    .collect();
                let at = |t: Option<&Timestamp>| {
                    t.map_or("-".into(), |t| {
                        t.to_zoned_datetime(et.clone())
                            .strftime("%F %T")
                            .to_string()
                    })
                };
                println!(
                    "TIER future {symbol} {tier} Globex rows={} first={} last={} starts={} grid={grid}",
                    chart.bars.len(),
                    at(chart.bars.first()),
                    at(chart.bars.last()),
                    shown.join(",")
                );
            }
        }
    }
    taji_live::cell("tradovate", "future", "tiers", "PASS");
}
