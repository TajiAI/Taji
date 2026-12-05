//! A plugin's `fixtures/` as `plugin dev` plays them: the live lines of each
//! product a source can push, the 1m candles drawn from their prices, and the
//! clock one loop of the recording takes.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use rust_decimal::Decimal;
use serde_json::{Map, Value, json};

use crate::plugin_check::{Entry, Fixtures};

pub(crate) struct Recording {
    /// The item every live fixture names: that of the chart.
    pub item: String,
    /// Recorded 1m BarRows, ascending, each closed.
    pub bars: Vec<Value>,
    /// Each live fixture by product: its lines in file order, each with at (the
    /// knowable_utc) and rows (a chains line with its spot too) or shut.
    pub live: BTreeMap<String, Vec<Value>>,
    /// (anchor, period): the minute of the earliest live batch and the seconds of one loop.
    pub clock: (i64, i64),
    /// The products of the fixtures that are not played.
    pub unplayed: Vec<String>,
}

/// The `$def` of `schema/taji.json` a live product's rows are answered as.
fn def_of(product: &str) -> Option<&'static str> {
    match product {
        "chains" => Some("ChainRow"),
        "trades" => Some("TradeRow"),
        "depth" => Some("DepthRow"),
        _ => None,
    }
}

fn minute(t: i64) -> i64 {
    t.div_euclid(60) * 60
}

/// A price point: its instant, fixture, order in the files, text and value.
struct Point(i64, usize, usize, String, Decimal);

impl Recording {
    pub(crate) fn of(fixtures: &Fixtures) -> Result<Self, String> {
        let mut live = BTreeMap::new();
        let mut unplayed = Vec::new();
        let mut item: Option<(String, String)> = None;
        let mut points: Vec<Point> = Vec::new();
        for (n, (product, fixture)) in fixtures.0.iter().enumerate() {
            let Some(def) = def_of(product) else {
                unplayed.push(product.clone());
                continue;
            };
            let file = format!("fixtures/{product}.jsonl");
            match &item {
                Some((first, named)) if *named != fixture.item => {
                    return Err(format!(
                        "{first} names {named} and {file} names {}: plugin dev plays one item",
                        fixture.item
                    ));
                }
                Some(_) => {}
                None => item = Some((file.clone(), fixture.item.clone())),
            }
            let price = |at: i64, seq: usize, text: &str, place: &str| {
                let dec = Decimal::from_str(text)
                    .map_err(|_| format!("{file} {place}: price `{text}` is not a decimal"))?;
                Ok::<_, String>(Point(at, n, seq, text.to_string(), dec))
            };
            let mut lines = Vec::new();
            for entry in &fixture.entries {
                let Entry::Batch(b) = entry else { continue };
                let batch = &fixture.batches[*b];
                let at = batch.knowable_utc;
                if let Some(why) = &batch.shut {
                    lines.push(json!({ "at": at, "shut": why }));
                    continue;
                }
                let mut rows = Vec::new();
                for (j, row) in batch.rows.iter().enumerate() {
                    let row = protocol_row(def, row)
                        .map_err(|why| format!("{file} batch {b} row {j}: {why}"))?;
                    if product == "trades" {
                        let text = row["price"].as_str().unwrap_or_default();
                        points.push(price(
                            at,
                            points.len(),
                            text,
                            &format!("batch {b} row {j}"),
                        )?);
                    }
                    rows.push(row);
                }
                let mut line = json!({ "at": at, "rows": rows });
                if product == "chains"
                    && let Some(spot) = &batch.spot
                {
                    line["spot"] = json!(spot);
                    points.push(price(at, points.len(), spot, &format!("batch {b}"))?);
                }
                lines.push(line);
            }
            live.insert(product.clone(), lines);
        }
        let item = item
            .map(|(_, item)| item)
            .ok_or("no fixture to play: plugin dev plays chains, trades and depth")?;
        let ats = live.values().flatten().filter_map(|l| l["at"].as_i64());
        let (first, last) = ats.fold((i64::MAX, i64::MIN), |(lo, hi), at| {
            (lo.min(at), hi.max(at))
        });
        if first > last {
            return Err("no live batch: add a batch to a fixture".into());
        }
        let anchor = minute(first);
        let clock = (anchor, 60 * ((minute(last) - anchor) / 60 + 1));
        Ok(Self {
            item,
            bars: bars(points)?,
            live,
            clock,
            unplayed,
        })
    }
}

/// 1m bars by `check`'s rule: a point opens the bar of its minute at the price
/// of the point before it (the first at its own), and `high` and `low` are the
/// extremes of that open and the minute's points; a minute with no point has
/// no bar.
fn bars(mut points: Vec<Point>) -> Result<Vec<Value>, String> {
    points.sort_by_key(|p| (p.0, p.1, p.2));
    // (ts_utc, open, high, low, close), each price its fixture's text and value.
    type Price = (String, Decimal);
    let mut out: Vec<(i64, Price, Price, Price, String)> = Vec::new();
    let mut prev: Option<Price> = None;
    for Point(at, _, _, text, dec) in points {
        let t = minute(at);
        let own = (text.clone(), dec);
        match out.last_mut() {
            Some((ts, _, high, low, close)) if *ts == t => {
                if dec > high.1 {
                    *high = own.clone();
                }
                if dec < low.1 {
                    *low = own;
                }
                *close = text.clone();
            }
            _ => {
                let open = prev.clone().unwrap_or_else(|| own.clone());
                let high = if dec > open.1 {
                    own.clone()
                } else {
                    open.clone()
                };
                let low = if dec < open.1 {
                    own.clone()
                } else {
                    open.clone()
                };
                out.push((t, open, high, low, text.clone()));
            }
        }
        prev = Some((text, dec));
    }
    if out.is_empty() {
        return Err("no price for candles: add a spot to the batches of a fixture".into());
    }
    Ok(out
        .into_iter()
        .map(|(ts_utc, open, high, low, close)| {
            json!({ "ts_utc": ts_utc, "open": open.0, "high": high.0, "low": low.0, "close": close })
        })
        .collect())
}

/// `plugins/taji-replay/` at `to`: the manifest of the source that answers the
/// recording's reads, `replay.py` and `recording/`. `taji` is the range the
/// author's own manifest states.
pub(crate) fn lay(recording: &Recording, taji: &str, to: &Path) -> Result<(), String> {
    let class = recording
        .item
        .split_once(':')
        .map_or("", |(class, _)| class);
    let mut reads = vec![
        format!(r#"{{ class = "{class}", product = "bars", span = "history" }}"#),
        format!(r#"{{ class = "{class}", product = "bars", span = "live", delay_s = 0 }}"#),
    ];
    for (product, spans) in [
        ("trades", &["live"][..]),
        ("depth", &["now", "live"]),
        ("chains", &["history"]),
    ] {
        if !recording.live.contains_key(product) {
            continue;
        }
        for span in spans {
            let class = if product == "chains" { "option" } else { class };
            let delay = if *span == "live" { ", delay_s = 0" } else { "" };
            reads.push(format!(
                r#"{{ class = "{class}", product = "{product}", span = "{span}"{delay} }}"#
            ));
        }
    }
    let taji = serde_json::to_string(taji).map_err(|e| e.to_string())?;
    let manifest = format!(
        "id = \"taji-replay\"\nname = \"Taji replay\"\nversion = \"0.1.0\"\ntaji = {taji}\n\n\
         [process]\nrun = [\"replay.py\"]\npython = {{}}\n\n\
         [[sources]]\nid = \"taji-replay\"\nreads = [\n  {}\n]\nbars = {{ timeframes = [\"1m\"] }}\n",
        reads.join(",\n  ")
    );
    let lines = |rows: &[Value]| {
        rows.iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>()
    };
    let (anchor, period) = recording.clock;
    let index = json!({ "item": recording.item, "anchor": anchor, "period": period });
    let mut files = vec![
        ("taji-plugin.toml".to_string(), manifest),
        (
            "replay.py".to_string(),
            include_str!("replay.py").to_string(),
        ),
        ("recording/index.json".to_string(), index.to_string()),
        ("recording/bars.jsonl".to_string(), lines(&recording.bars)),
    ];
    for (product, rows) in &recording.live {
        files.push((format!("recording/{product}.jsonl"), lines(rows)));
    }
    std::fs::create_dir_all(to.join("recording"))
        .map_err(|e| format!("{}: {e}", to.join("recording").display()))?;
    for (name, text) in files {
        let path = to.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../../schema/taji.json"))
            .expect("schema/taji.json is JSON")
    })
}

/// A fixture row (a `GET /get/<product>` row) as the protocol row `def` of
/// `schema/taji.json` a source answers: the keys its `properties` declare, a
/// `null` dropped, a number where it takes a string as its text, a whole-number
/// string where it takes an integer as the integer; `no <key>` for a missing
/// `required` key.
pub(crate) fn protocol_row(def: &str, row: &Value) -> Result<Value, String> {
    let def_schema = &schema()["$defs"][def];
    let properties = (def_schema["properties"].as_object())
        .ok_or_else(|| format!("schema/taji.json has no {def}"))?;
    let row = row.as_object().ok_or("not an object")?;
    let mut out = Map::new();
    for (key, spec) in properties {
        let Some(value) = row.get(key).filter(|v| !v.is_null()) else {
            continue;
        };
        let takes = |t: &str| match &spec["type"] {
            Value::String(one) => one == t,
            Value::Array(all) => all.iter().any(|one| one == t),
            _ => false,
        };
        let value = match value {
            Value::Number(n) if takes("string") && !takes("number") && !takes("integer") => {
                Value::String(n.to_string())
            }
            Value::String(s) if takes("integer") && !takes("string") => {
                s.parse::<i64>().map_or_else(|_| value.clone(), Value::from)
            }
            _ => value.clone(),
        };
        out.insert(key.clone(), value);
    }
    for key in (def_schema["required"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !out.contains_key(key) {
            return Err(format!("no {key}"));
        }
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::plugin_check::{Fixtures, parse};

    fn repo(path: &str) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn set(files: &[(&str, &str)]) -> Fixtures {
        Fixtures(
            files
                .iter()
                .map(|(product, text)| (product.to_string(), parse(product, text).unwrap()))
                .collect(),
        )
    }

    fn bar(r: &Recording, i: usize) -> [String; 5] {
        let b = &r.bars[i];
        let get = |k: &str| b[k].to_string().trim_matches('"').to_string();
        ["ts_utc", "open", "high", "low", "close"].map(get)
    }

    const TAPE: &str = "engine/crates/taji/scripts/tape/trades.jsonl";
    const SCAFFOLD: &str = "engine/crates/taji/src/plugin/scaffold/chains.jsonl.tmpl";

    #[test]
    fn plugin_dev_recording_of_the_gex_fixture_is_eighteen_chains_lines_and_bars() {
        let r = Recording::of(&set(&[(
            "chains",
            &repo("plugins/taji-gex/fixtures/chains.jsonl"),
        )]))
        .unwrap();
        assert_eq!(r.item, "index:$SPX");
        assert_eq!(r.clock, (1796050800, 21660));
        assert_eq!(r.live["chains"].len(), 18);
        assert_eq!(r.bars.len(), 18);
        assert_eq!(
            bar(&r, 0),
            ["1796050800", "6000.00", "6000.00", "6000.00", "6000.00"]
        );
        assert_eq!(bar(&r, 1)[1], "6000.00");
        assert_eq!(bar(&r, 1)[4], "6002.50");
        assert!(r.live["chains"][0]["spot"] == "6000.00");
        assert!(r.unplayed.is_empty());
    }

    #[test]
    fn plugin_dev_recording_of_the_scaffold_fixture_is_four_lines_and_bars() {
        let r = Recording::of(&set(&[("chains", &repo(SCAFFOLD))])).unwrap();
        assert_eq!(r.clock, (1796050800, 240));
        assert_eq!(r.live["chains"].len(), 4);
        assert_eq!(r.bars.len(), 4);
    }

    #[test]
    fn plugin_dev_recording_of_the_tape_alone_drops_lost_and_stringifies_ts_event() {
        let r = Recording::of(&set(&[("trades", &repo(TAPE))])).unwrap();
        assert_eq!(r.clock, (1796050800, 60));
        let lines = &r.live["trades"];
        assert_eq!(lines.len(), 5);
        assert_eq!(
            lines
                .iter()
                .map(|l| l["rows"].as_array().unwrap().len())
                .sum::<usize>(),
            7
        );
        for line in lines {
            assert!(line.get("lost").is_none(), "{line}");
            for row in line["rows"].as_array().unwrap() {
                assert!(row["ts_event"].is_string(), "{row}");
                assert!(row.get("symbol").is_none(), "{row}");
            }
        }
        assert_eq!(r.bars.len(), 1);
    }

    #[test]
    fn plugin_dev_recording_of_the_tape_beside_the_scaffold_draws_prints_into_the_first_bar() {
        let r = Recording::of(&set(&[
            ("chains", &repo(SCAFFOLD)),
            ("trades", &repo(TAPE)),
        ]))
        .unwrap();
        assert_eq!(r.clock, (1796050800, 240));
        assert_eq!(r.bars.len(), 4);
        assert_eq!(
            bar(&r, 0),
            ["1796050800", "100.00", "100.03", "99.97", "99.99"]
        );
    }

    #[test]
    fn plugin_dev_recording_fails_two_items_naming_both() {
        let other = repo(SCAFFOLD).replacen("index:$TOY", "index:$OTHER", 1);
        let why = Recording::of(&set(&[("chains", &other), ("trades", &repo(TAPE))]))
            .err()
            .unwrap();
        assert_eq!(
            why,
            "fixtures/chains.jsonl names index:$OTHER and fixtures/trades.jsonl names index:$TOY: plugin dev plays one item"
        );
    }

    #[test]
    fn plugin_dev_recording_names_an_unplayed_fixture_and_fails_none_played() {
        let quotes = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":1,\"rows\":[]}\n";
        let r = Recording::of(&set(&[("chains", &repo(SCAFFOLD)), ("quotes", quotes)])).unwrap();
        assert_eq!(r.unplayed, ["quotes"]);
        assert!(!r.live.contains_key("quotes"));
        assert!(Recording::of(&set(&[("quotes", quotes)])).is_err());
    }

    #[test]
    fn plugin_dev_recording_fails_no_price_for_candles_without_a_spot() {
        let no_spot = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":60,\"rows\":[]}\n";
        let why = Recording::of(&set(&[("chains", no_spot)])).err().unwrap();
        assert!(why.starts_with("no price for candles"), "{why}");
    }

    fn laid(files: &[(&str, &str)], taji: &str) -> (tempfile::TempDir, taji_plugin::Manifest) {
        let recording = Recording::of(&set(files)).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        lay(&recording, taji, tmp.path()).unwrap();
        let text = std::fs::read_to_string(tmp.path().join("taji-plugin.toml")).unwrap();
        let manifest = taji_plugin::Manifest::try_parse(&text).unwrap_or_else(|e| panic!("{e}"));
        (tmp, manifest)
    }

    /// Each read of the laid manifest as `class product span delay_s`.
    fn reads(m: &taji_plugin::Manifest) -> Vec<String> {
        assert_eq!(m.sources.len(), 1);
        assert_eq!(m.sources[0].id, "taji-replay");
        m.sources[0]
            .reads
            .iter()
            .flatten()
            .map(|r| {
                let delay = r.delay_s.map_or(String::new(), |d| format!(" {d}"));
                format!("{} {} {}{delay}", r.class, r.product, r.span)
            })
            .collect()
    }

    /// Every file under `recording/` holds only keys its `$def` declares.
    fn lines_lie_within_their_defs(dir: &Path) {
        let index: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("recording/index.json")).unwrap(),
        )
        .unwrap();
        assert!(index["item"].is_string() && index["anchor"].is_i64() && index["period"].is_i64());
        for (product, def) in [
            ("trades", "TradeRow"),
            ("depth", "DepthRow"),
            ("chains", "ChainRow"),
        ] {
            let Ok(text) = std::fs::read_to_string(dir.join(format!("recording/{product}.jsonl")))
            else {
                continue;
            };
            let declared = schema()["$defs"][def]["properties"].as_object().unwrap();
            for line in text.lines() {
                let line: Value = serde_json::from_str(line).unwrap();
                assert!(
                    line.as_object()
                        .unwrap()
                        .keys()
                        .all(|k| ["at", "rows", "spot", "shut"].contains(&k.as_str())),
                    "{line}"
                );
                for row in line["rows"].as_array().into_iter().flatten() {
                    assert!(
                        row.as_object()
                            .unwrap()
                            .keys()
                            .all(|k| declared.contains_key(k)),
                        "{row}"
                    );
                }
            }
        }
        let bars = std::fs::read_to_string(dir.join("recording/bars.jsonl")).unwrap();
        let declared = schema()["$defs"]["BarRow"]["properties"]
            .as_object()
            .unwrap();
        assert!(bars.lines().count() > 0);
        for line in bars.lines() {
            let bar: Value = serde_json::from_str(line).unwrap();
            assert!(
                bar.as_object()
                    .unwrap()
                    .keys()
                    .all(|k| declared.contains_key(k)),
                "{bar}"
            );
        }
    }

    #[test]
    fn plugin_dev_lay_of_the_gex_fixture_reads_bars_and_chains() {
        let gex = repo("plugins/taji-gex/fixtures/chains.jsonl");
        let (tmp, m) = laid(&[("chains", &gex)], ">=0.1, <0.2");
        assert_eq!(m.taji.as_deref(), Some(">=0.1, <0.2"));
        assert_eq!(
            reads(&m),
            [
                "index bars history",
                "index bars live 0",
                "option chains history"
            ]
        );
        assert_eq!(m.sources[0].bars.as_ref().unwrap().timeframes, ["1m"]);
        assert!(tmp.path().join("replay.py").is_file());
        lines_lie_within_their_defs(tmp.path());
        let index = std::fs::read_to_string(tmp.path().join("recording/index.json")).unwrap();
        assert_eq!(
            index,
            r#"{"anchor":1796050800,"item":"index:$SPX","period":21660}"#
        );
    }

    #[test]
    fn plugin_dev_lay_of_the_tape_reads_bars_and_trades() {
        let (tmp, m) = laid(&[("trades", &repo(TAPE))], ">=0.1, <0.2");
        assert_eq!(
            reads(&m),
            [
                "index bars history",
                "index bars live 0",
                "index trades live 0"
            ]
        );
        lines_lie_within_their_defs(tmp.path());
    }

    #[test]
    fn plugin_dev_lay_of_the_tape_beside_the_scaffold_reads_bars_trades_and_chains() {
        let (tmp, m) = laid(
            &[("chains", &repo(SCAFFOLD)), ("trades", &repo(TAPE))],
            ">=0.1, <0.2",
        );
        assert_eq!(
            reads(&m),
            [
                "index bars history",
                "index bars live 0",
                "index trades live 0",
                "option chains history"
            ]
        );
        lines_lie_within_their_defs(tmp.path());
    }

    #[test]
    fn plugin_dev_lay_of_a_depth_fixture_reads_it_now_and_live() {
        let depth = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":60,\"rows\":[{\"side\":\"bid\",\"level\":0,\"price\":\"1.5\",\"size\":\"3\"}]}\n{\"knowable_utc\":120,\"shut\":\"gone\",\"rows\":[]}\n";
        let tape = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":61,\"rows\":[{\"price\":\"1.5\",\"size\":\"1\"}]}\n";
        let (tmp, m) = laid(&[("depth", depth), ("trades", tape)], "*");
        assert_eq!(
            reads(&m),
            [
                "future bars history",
                "future bars live 0",
                "future trades live 0",
                "future depth now",
                "future depth live 0"
            ]
        );
        lines_lie_within_their_defs(tmp.path());
    }

    #[test]
    fn plugin_dev_protocol_row_types_keys_and_fails_a_missing_required_key() {
        let row = json!({
            "contract": "X", "open_interest": "1400", "iv": "0.2", "bid": null,
            "underlying": "$X", "computed": [], "ts": 1796050800000000000_u64
        });
        let got = protocol_row("ChainRow", &row).unwrap();
        assert_eq!(got["open_interest"], json!(1400));
        assert_eq!(got["ts"], json!("1796050800000000000"));
        assert_eq!(got["iv"], json!("0.2"));
        assert_eq!(
            got.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["contract", "iv", "open_interest", "ts"]
        );
        assert_eq!(
            protocol_row("ChainRow", &json!({ "iv": "0.2" })),
            Err("no contract".into())
        );

        let bad = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":60,\"spot\":\"1\",\"rows\":[{\"contract\":\"A\"},{\"iv\":\"1\"}]}\n";
        let why = Recording::of(&set(&[("chains", bad)])).err().unwrap();
        assert_eq!(why, "fixtures/chains.jsonl batch 0 row 1: no contract");
    }
}
