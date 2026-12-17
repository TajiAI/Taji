//! `plugin dev`'s streams and `rows.json`: one `/ws/market` socket holds every
//! product's stream, so a product no layer or script reads still runs, and the
//! kernel's live rows are written in the shape `plugin check` writes to
//! `target/check/rows.json`, `{"<id>.<name>": [rows]}`, with no Arrow decoder
//! on the agent's side. The rows each laid source serves of a core product it
//! declares `fills` for, read and streamed pinned to it, are held to that
//! declaration ([`unfilled`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::subcommands::call_raw;

/// How long one read of a product may take.
const READ_WAIT: Duration = Duration::from_secs(30);

/// What a (source, product)'s served rows showed: each column some row holds
/// a value of, and why its last read or frame gave none, if it failed.
#[derive(Default)]
pub(super) struct Served {
    columns: BTreeSet<String>,
    refused: Option<String>,
}

/// Each (source, product)'s [`Served`].
pub(super) type Filled = Arc<Mutex<BTreeMap<(String, String), Served>>>;

/// A stream held on `/ws/market`: a product, pinned to a source or not.
pub(super) type Stream = (Option<String>, String);

/// A laid source's declared fill: (source, product, column, whether the
/// source reads the product at `history`).
pub(super) type Fill = (String, String, String, bool);

/// Every fill the `[[sources]]` of `manifests` declare, each once.
pub(super) fn declared(manifests: &[&taji_plugin::Manifest]) -> Vec<Fill> {
    let mut out: Vec<Fill> = Vec::new();
    for source in manifests.iter().flat_map(|m| &m.sources) {
        let reads: Vec<_> = source.reads.iter().flatten().collect();
        for read in &reads {
            let history = reads
                .iter()
                .any(|r| r.product == read.product && r.span == "history");
            for column in &read.fills {
                let fill = (
                    source.id.clone(),
                    read.product.clone(),
                    column.clone(),
                    history,
                );
                if !out.contains(&fill) {
                    out.push(fill);
                }
            }
        }
    }
    out
}

/// Each of `declared` no row its own source served fills, named by source,
/// product and column; one whose source's last read failed, by that failure.
pub(super) fn unfilled(
    declared: &[Fill],
    filled: &BTreeMap<(String, String), Served>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (source, product, column, _) in declared {
        let served = filled.get(&(source.clone(), product.clone()));
        if served.is_some_and(|s| s.columns.contains(column)) {
            continue;
        }
        let line = match served.and_then(|s| s.refused.as_ref()) {
            Some(why) => format!("{source} serves no {product}: {why}"),
            None => format!("{source} fills {product} `{column}`"),
        };
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

/// Adds the columns `rows` hold a value of to `source`'s `product` in
/// `filled`, or keeps why they could not be read.
pub(super) fn fold(filled: &Filled, source: &str, product: &str, rows: Result<Vec<Value>, String>) {
    let mut filled = filled.lock().unwrap_or_else(PoisonError::into_inner);
    let served = filled
        .entry((source.to_string(), product.to_string()))
        .or_default();
    match rows {
        Ok(rows) => {
            served.refused = None;
            for row in rows.iter().filter_map(Value::as_object) {
                served.columns.extend(
                    (row.iter())
                        .filter(|(_, v)| !v.is_null())
                        .map(|(k, _)| k.clone()),
                );
            }
        }
        Err(why) => served.refused = Some(why),
    }
}

/// Opens `/ws/market` on `port` and streams each of `streams` on `item` as
/// [`asks`] words them, ready once every stream has answered and failed by a refusal. The
/// socket is then read on a thread that ends with the kernel, each pinned
/// stream's `rows` and `error` frames folded into `filled` under its source.
pub(super) fn hold(
    port: u16,
    state: &Path,
    streams: &[Stream],
    item: &str,
    filled: Filled,
) -> Result<(), String> {
    let token = std::fs::read_to_string(state.join("wire-token"))
        .map_err(|e| format!("{}: {e}", state.join("wire-token").display()))?;
    let auth = json!({ "type": "auth", "token": token.trim() }).to_string();
    let session = chart_session(port, state, item)?;
    let asks = asks(streams, item, &session);
    let streams = streams.to_vec();
    let (ready, opened) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let run = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .map(|runtime| {
                let fold_into = |frame: &[u8]| {
                    if let Some(((Some(source), product), rows)) = rows_of(frame, &streams) {
                        fold(&filled, source, product, rows);
                    }
                };
                runtime.block_on(socket(port, auth, asks, &streams, &ready, fold_into))
            });
        if let Err(why) | Ok(Err(why)) = run {
            // The receiver is gone once the run is past step 9: nobody is waiting.
            let _ = ready.send(Err(why));
        }
    });
    opened
        .recv_timeout(READ_WAIT)
        .map_err(|e| format!("/ws/market: no answer: {e}"))?
        .map_err(|why| format!("/ws/market: {why}"))
}

/// Each of `streams` on `item` as `hold` asks it: `dev<i>` bare but for
/// `session`, which an equity's tape requires, `dev<i>c` as the chart asks
/// (its timeframe too).
fn asks(streams: &[Stream], item: &str, session: &str) -> Vec<(String, String)> {
    (streams.iter().enumerate())
        .flat_map(|(i, (pin, product))| {
            let ask = |id: String, words: Value| {
                let mut ask =
                    json!({ "type": "stream", "id": id, "product": product, "symbols": [item] });
                let ask_words = ask.as_object_mut().unwrap();
                if let Some(pin) = pin {
                    ask_words.insert("provider".into(), json!(pin));
                }
                ask_words.extend(words.as_object().unwrap().clone());
                (id, ask.to_string())
            };
            [
                ask(format!("dev{i}"), json!({ "session": session })),
                ask(
                    format!("dev{i}c"),
                    json!({ "timeframe": "1m", "session": session }),
                ),
            ]
        })
        .collect()
}

/// The session word a chart of `item` is born on: its class's default, as the
/// kernel stamps it on a chart's first load.
fn chart_session(port: u16, state: &Path, item: &str) -> Result<String, String> {
    let class = item.split(':').next().unwrap_or_default();
    let line = format!("GET /read/data/coverage/{class}");
    let (status, body) = call_raw(port, state, &line, "", READ_WAIT)?;
    serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|said| said["default_session"].as_str().map(str::to_string))
        .ok_or_else(|| format!("{line}: no default_session ({status})"))
}

/// Dials, authes past `hello`, sends the `asks`, reports `ready` once each id
/// of `asks` has answered (a refusal before then reported instead), then
/// hands each binary frame to `seen` until the socket closes.
async fn socket(
    port: u16,
    auth: String,
    asks: Vec<(String, String)>,
    streams: &[Stream],
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
    mut seen: impl FnMut(&[u8]),
) -> Result<(), String> {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws/market"))
        .await
        .map_err(|e| e.to_string())?;
    ws.send(Message::text(auth))
        .await
        .map_err(|e| e.to_string())?;
    loop {
        match ws.next().await {
            Some(Ok(Message::Binary(frame))) if header(&frame)["type"] == "hello" => break,
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("closed before hello".into()),
        }
    }
    let mut waiting: BTreeSet<String> = asks.iter().map(|(id, _)| id.clone()).collect();
    for (_, ask) in asks {
        ws.send(Message::text(ask))
            .await
            .map_err(|e| e.to_string())?;
    }
    while let Some(Ok(message)) = ws.next().await {
        if let Message::Binary(frame) = message {
            // Refused once ready, a stream's reason is `seen`'s to keep.
            if !waiting.is_empty()
                && let Some(why) = refusal(&header(&frame), streams)
            {
                return Err(why);
            }
            seen(&frame);
            if !waiting.is_empty() {
                waiting.remove(header(&frame)["id"].as_str().unwrap_or_default());
                if waiting.is_empty() {
                    // The receiver is gone only if `hold` gave up waiting.
                    let _ = ready.send(Ok(()));
                }
            }
        }
    }
    Ok(())
}

/// Why a stream `dev<i>` or `dev<i>c` was refused, by an `error` frame's header:
/// `<product>: <reason>` (`<product> from <source>` where pinned), the
/// chart-worded one `<product> as the chart streams it: <reason>`.
fn refusal(header: &Value, streams: &[Stream]) -> Option<String> {
    if header["type"] != "error" {
        return None;
    }
    let id = header["id"].as_str()?.strip_prefix("dev")?;
    let (n, chart) = id.strip_suffix('c').map_or((id, false), |n| (n, true));
    let (pin, product) = streams.get(n.parse::<usize>().ok()?)?;
    let from = pin
        .as_ref()
        .map_or_else(String::new, |pin| format!(" from {pin}"));
    let error = &header["error"];
    let reason = error["reason"]
        .as_str()
        .or_else(|| error.as_str())
        .map_or_else(|| error.to_string(), str::to_string);
    let how = if chart {
        " as the chart streams it"
    } else {
        ""
    };
    Some(format!("{product}{from}{how}: {reason}"))
}

/// A frame's JSON header: a little-endian `u32` length, then the JSON.
fn header(frame: &[u8]) -> Value {
    frame
        .get(4..4 + header_len(frame))
        .and_then(|json| serde_json::from_slice(json).ok())
        .unwrap_or_default()
}

fn header_len(frame: &[u8]) -> usize {
    frame
        .get(..4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map_or(0, |bytes| u32::from_le_bytes(bytes) as usize)
}

/// A frame's stream (`dev<i>` the `i`th of `streams`) and what it served: a
/// bare stream's `rows` frame its Arrow rows decoded, or why they do not
/// decode; an `error` frame, bare or chart-worded, its [`refusal`].
fn rows_of<'a>(
    frame: &[u8],
    streams: &'a [Stream],
) -> Option<(&'a Stream, Result<Vec<Value>, String>)> {
    let header = header(frame);
    if let Some(why) = refusal(&header, streams) {
        let id = header["id"].as_str()?.strip_prefix("dev")?;
        let i: usize = id.strip_suffix('c').unwrap_or(id).parse().ok()?;
        return Some((streams.get(i)?, Err(why)));
    }
    if header["type"] != "rows" {
        return None;
    }
    let i: usize = header["id"].as_str()?.strip_prefix("dev")?.parse().ok()?;
    let rows = taji_host::decode(frame.get(4 + header_len(frame)..).unwrap_or_default())
        .map(|decoded| decoded.rows)
        .map_err(|why| format!("an undecodable rows frame: {why}"));
    Some((streams.get(i)?, rows))
}

/// `{"<product>": [rows]}` for each of `products`: the kernel's rows of `item`
/// from `now - 2 * period` through now, one page.
pub(super) fn read(
    port: u16,
    state: &Path,
    products: &[String],
    item: &str,
    period: i64,
    now: i64,
) -> BTreeMap<String, Value> {
    products
        .iter()
        .map(|product| {
            let line = format!(
                "GET /get/{product}?symbols={}&from={}",
                utf8_percent_encode(item, NON_ALPHANUMERIC),
                now - 2 * period,
            );
            let answer = match call_raw(port, state, &line, "", READ_WAIT) {
                Ok((status, body)) => answer(status, &body),
                Err(why) => json!({ "refused": why }),
            };
            (product.clone(), answer)
        })
        .collect()
}

/// `source`'s rows of `product` of `item` as a read at now pinned to it
/// answers them, else why it answered none.
pub(super) fn read_now(
    port: u16,
    state: &Path,
    source: &str,
    product: &str,
    item: &str,
) -> Result<Vec<Value>, String> {
    let line = format!(
        "GET /get/{product}?symbols={}&provider={}",
        utf8_percent_encode(item, NON_ALPHANUMERIC),
        utf8_percent_encode(source, NON_ALPHANUMERIC)
    );
    let (status, body) = call_raw(port, state, &line, "", READ_WAIT)?;
    served(status, &body)
}

/// A read's rows, or its refusal as [`answer`] words it.
fn served(status: u16, body: &[u8]) -> Result<Vec<Value>, String> {
    match answer(status, body) {
        Value::Array(rows) => Ok(rows),
        said => Err(said["refused"].as_str().unwrap_or_default().to_string()),
    }
}

/// A read's answer as `rows.json` holds it: its rows on a 200, else
/// `{"refused": "<status> <error>: <reason>"}`, never `[]`.
fn answer(status: u16, body: &[u8]) -> Value {
    if status == 200 {
        return match taji_host::decode(body) {
            Ok(decoded) => Value::Array(decoded.rows),
            Err(why) => json!({ "refused": format!("{status} undecodable: {why}") }),
        };
    }
    let said: Value = serde_json::from_slice(body).unwrap_or_default();
    let word = |key| {
        said[key]
            .as_str()
            .map_or_else(|| String::from_utf8_lossy(body), Into::into)
    };
    json!({ "refused": format!("{status} {}: {}", word("error"), word("reason")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each ask on an equity names the session the kernel requires of its
    /// tape: a bare `trades` from the replay on `equity:DARK` was refused.
    #[test]
    fn plugin_dev_rows_every_ask_on_an_equity_passes_the_kernels_session_rule() {
        let streams = [
            (Some("taji-replay".to_string()), "trades".to_string()),
            (None, "bars".to_string()),
        ];
        let symbols = taji_brokerage::parse_symbols("equity:DARK").unwrap();
        for (id, ask) in asks(&streams, "equity:DARK", "regular") {
            let ask: Value = serde_json::from_str(&ask).unwrap();
            let product =
                taji_brokerage::DataProduct::of_wire(ask["product"].as_str().unwrap()).unwrap();
            let said =
                crate::wire::ws::stream_session(ask["session"].as_str(), product, &symbols, None);
            assert!(said.is_ok(), "{id}: {ask}: {:?}", said.err());
        }
    }
    use arrow::array::{ArrayRef, Int64Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use arrow::ipc::writer::StreamWriter;
    use arrow::record_batch::RecordBatch;
    use std::sync::Arc;

    fn ipc() -> Vec<u8> {
        let schema = Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, true),
            Field::new("spot", DataType::Utf8, true),
        ]));
        let columns: Vec<ArrayRef> = vec![
            Arc::new(Int64Array::from(vec![1_796_050_800, 1_796_050_860])),
            Arc::new(StringArray::from(vec!["6000.00", "6002.50"])),
        ];
        let batch = RecordBatch::try_new(schema.clone(), columns).unwrap();
        let mut out = Vec::new();
        let mut writer = StreamWriter::try_new(&mut out, &schema).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn plugin_dev_rows_a_refused_read_is_written_with_its_status_error_and_reason() {
        let body = br#"{"error":"not_listed","reason":"toy.levels does not list index:TOY"}"#;
        assert_eq!(
            answer(404, body),
            json!({ "refused": "404 not_listed: toy.levels does not list index:TOY" })
        );
    }

    #[test]
    fn plugin_dev_rows_a_decoded_read_is_written_as_checks_rows_are() {
        let rows: BTreeMap<String, Value> =
            [("toy.levels".to_string(), answer(200, &ipc()))].into();
        assert_eq!(
            serde_json::to_value(&rows).unwrap(),
            json!({ "toy.levels": [
                { "ts_utc": 1_796_050_800, "spot": "6000.00" },
                { "ts_utc": 1_796_050_860, "spot": "6002.50" },
            ] })
        );
    }

    /// A `rows` frame as `/ws/market` sends it: header, then Arrow.
    fn frame(header: &Value, arrow: &[u8]) -> Vec<u8> {
        let json = header.to_string();
        let mut frame = u32::try_from(json.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(json.as_bytes());
        frame.extend_from_slice(arrow);
        frame
    }

    #[test]
    fn plugin_dev_rows_a_declared_fill_no_served_row_fills_is_named() {
        let m = taji_plugin::Manifest::try_parse(
            "id = \"toy\"\nname = \"T\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"toy\"]\n\n[[sources]]\nid = \"toy\"\nreads = [\n  { class = \"future\", product = \"trades\", span = \"live\", delay_s = 0, fills = [\"size\", \"aggressor\"] },\n  { class = \"option\", product = \"chains\", span = \"history\", fills = [\"iv\"] },\n]\n",
        )
        .unwrap();
        let declared = declared(&[&m]);
        assert_eq!(
            declared,
            [
                ("toy".into(), "trades".into(), "size".into(), false),
                ("toy".into(), "trades".into(), "aggressor".into(), false),
                ("toy".into(), "chains".into(), "iv".into(), true),
            ]
        );
        let filled = Filled::default();
        let trades = vec![json!({ "price": "1.5", "size": "3", "aggressor": null })];
        fold(&filled, "toy", "trades", Ok(trades));
        let chains = vec![json!({ "contract": "X", "iv": "0.2" })];
        fold(&filled, "toy", "chains", Ok(chains));
        let held = filled.lock().unwrap();
        assert_eq!(unfilled(&declared, &held), ["toy fills trades `aggressor`"]);
    }

    /// Two sources declaring one product: each is held to its own rows.
    #[test]
    fn plugin_dev_rows_a_fill_is_matched_by_source_and_product() {
        let declared: Vec<Fill> = ["toy", "taji-replay"]
            .map(|source| (source.into(), "chains".into(), "iv".into(), true))
            .into();
        let filled = Filled::default();
        let chains = vec![json!({ "contract": "X", "iv": "0.2" })];
        fold(&filled, "taji-replay", "chains", Ok(chains));
        let held = filled.lock().unwrap();
        assert_eq!(unfilled(&declared, &held), ["toy fills chains `iv`"]);
    }

    /// A read that failed names its failure, once per source and product,
    /// not each column as unfilled; rows served before it still count.
    #[test]
    fn plugin_dev_rows_a_refused_read_is_named_by_its_reason() {
        let declared: Vec<Fill> = ["iv", "open_interest", "bid"]
            .map(|column| ("taji-replay".into(), "chains".into(), column.into(), true))
            .into();
        let filled = Filled::default();
        fold(
            &filled,
            "taji-replay",
            "chains",
            Ok(vec![json!({ "bid": "1" })]),
        );
        let refused = r#"{"error":"fetch_first","reason":"taji-replay does not take from"}"#;
        fold(
            &filled,
            "taji-replay",
            "chains",
            served(409, refused.as_bytes()),
        );
        let held = filled.lock().unwrap();
        assert_eq!(
            unfilled(&declared, &held),
            ["taji-replay serves no chains: 409 fetch_first: taji-replay does not take from"]
        );
    }

    /// A pinned stream refused once `hold` is ready is that source's
    /// refusal, kept for its declaration, bare or as the chart streams it.
    #[test]
    fn plugin_dev_rows_a_refused_stream_frame_is_its_reason() {
        let streams = [(Some("taji-replay".to_string()), "trades".to_string())];
        for id in ["dev0", "dev0c"] {
            let refused = json!({ "type": "error", "id": id, "status": 503,
                "error": { "error": "lapsed", "reason": "the upstream ended" } });
            let (stream, rows) = rows_of(&frame(&refused, &[]), &streams).unwrap();
            assert_eq!(stream, &streams[0]);
            assert_eq!(rows, Err(refusal(&refused, &streams).unwrap()), "{id}");
        }
    }

    #[test]
    fn plugin_dev_rows_an_undecodable_rows_frame_is_its_reason() {
        let streams = [(Some("taji-replay".to_string()), "trades".to_string())];
        let sent = frame(&json!({ "type": "rows", "id": "dev0" }), b"not arrow");
        let (stream, rows) = rows_of(&sent, &streams).unwrap();
        assert_eq!(stream, &streams[0]);
        assert!(
            rows.as_ref()
                .is_err_and(|why| why.starts_with("an undecodable rows frame: ")),
            "{rows:?}"
        );
    }

    #[test]
    fn plugin_dev_rows_a_rows_frame_is_its_streams_product_and_rows() {
        let streams = [
            (None, "trades".to_string()),
            (None, "toy.levels".to_string()),
        ];
        let sent = frame(
            &json!({ "type": "rows", "id": "dev1", "history": false }),
            &ipc(),
        );
        let ((_, product), rows) = rows_of(&sent, &streams).unwrap();
        assert_eq!(product, "toy.levels");
        assert_eq!(
            rows.unwrap()[1],
            json!({ "ts_utc": 1_796_050_860, "spot": "6002.50" })
        );
        let status = frame(&json!({ "type": "status", "id": "dev1" }), &[]);
        assert!(rows_of(&status, &streams).is_none());
    }

    #[test]
    fn plugin_dev_rows_a_refused_chart_stream_is_named_with_the_kernels_reason() {
        let products = [
            (Some("taji-replay".to_string()), "trades".to_string()),
            (None, "toy.levels".to_string()),
        ];
        let refused = json!({ "type": "error", "id": "dev1c", "status": 400,
            "error": { "error": "bad_ask", "reason": "timeframe is not read" } });
        assert_eq!(
            refusal(&refused, &products).unwrap(),
            "toy.levels as the chart streams it: timeframe is not read"
        );
        let bare = json!({ "type": "error", "id": "dev0", "status": 400, "error": "no" });
        assert_eq!(
            refusal(&bare, &products).unwrap(),
            "trades from taji-replay: no"
        );
        assert!(refusal(&json!({ "type": "error", "id": "g1" }), &products).is_none());
        assert!(refusal(&json!({ "type": "status", "id": "dev1c" }), &products).is_none());
    }

    #[test]
    fn plugin_dev_rows_a_frame_header_is_its_length_prefixed_json() {
        let json = br#"{"type":"hello"}"#;
        let mut frame = u32::try_from(json.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(json);
        assert_eq!(header(&frame), json!({ "type": "hello" }));
    }
}
