//! `plugin dev`'s streams and `rows.json`: one `/ws/market` socket holds every
//! product's stream, so a product no layer or script reads still runs, and the
//! kernel's live rows are written in the shape `plugin check` writes to
//! `target/check/rows.json`, `{"<id>.<name>": [rows]}`, with no Arrow decoder
//! on the agent's side.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::subcommands::call_raw;

/// How long one read of a product may take.
const READ_WAIT: Duration = Duration::from_secs(30);

/// Opens `/ws/market` on `port` and streams each of `products` on `item`; the
/// socket is then read, its frames dropped, on a thread that ends with the kernel.
pub(super) fn hold(port: u16, state: &Path, products: &[String], item: &str) -> Result<(), String> {
    let token = std::fs::read_to_string(state.join("wire-token"))
        .map_err(|e| format!("{}: {e}", state.join("wire-token").display()))?;
    let auth = json!({ "type": "auth", "token": token.trim() }).to_string();
    let streams: Vec<String> = (products.iter().enumerate())
        .map(|(i, product)| {
            json!({ "type": "stream", "id": format!("dev{i}"), "product": product, "symbols": [item] })
                .to_string()
        })
        .collect();
    let (ready, opened) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let run = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .map(|runtime| runtime.block_on(socket(port, auth, streams, &ready)));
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

/// Dials, authes past `hello`, sends the streams, reports `ready`, then reads
/// and drops frames until the socket closes.
async fn socket(
    port: u16,
    auth: String,
    streams: Vec<String>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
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
    for stream in streams {
        ws.send(Message::text(stream))
            .await
            .map_err(|e| e.to_string())?;
    }
    // The receiver is gone only if `hold` gave up waiting.
    let _ = ready.send(Ok(()));
    while let Some(Ok(_)) = ws.next().await {}
    Ok(())
}

/// A frame's JSON header: a little-endian `u32` length, then the JSON.
fn header(frame: &[u8]) -> Value {
    let length = frame
        .get(..4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map_or(0, |bytes| u32::from_le_bytes(bytes) as usize);
    frame
        .get(4..4 + length)
        .and_then(|json| serde_json::from_slice(json).ok())
        .unwrap_or_default()
}

/// `{"<product>": [rows]}` for each of `products`: the kernel's rows of `item`
/// over `[now - 2 * period, now + 1)`, one page.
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
                "GET /get/{product}?symbols={}&from={}&to={}",
                utf8_percent_encode(item, NON_ALPHANUMERIC),
                now - 2 * period,
                now + 1
            );
            let answer = match call_raw(port, state, &line, "", READ_WAIT) {
                Ok((status, body)) => answer(status, &body),
                Err(why) => json!({ "refused": why }),
            };
            (product.clone(), answer)
        })
        .collect()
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

    #[test]
    fn plugin_dev_rows_a_frame_header_is_its_length_prefixed_json() {
        let json = br#"{"type":"hello"}"#;
        let mut frame = u32::try_from(json.len()).unwrap().to_le_bytes().to_vec();
        frame.extend_from_slice(json);
        assert_eq!(header(&frame), json!({ "type": "hello" }));
    }
}
