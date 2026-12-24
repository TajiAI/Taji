//! A plugin's `fixtures/` as `plugin dev` plays them: the live lines of each
//! product a source can push, the 1m and 1 s candles drawn from their prices,
//! and the clock one loop of the recording takes.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use taji_brokerage::DataProduct;
use taji_brokerage::read::fills_of;

use crate::plugin_check::{Entry, Fixtures};

pub(crate) struct Recording {
    /// The item every live fixture names: that of the chart.
    pub item: String,
    /// Recorded 1m BarRows, ascending, each closed.
    pub bars: Vec<Value>,
    /// Recorded 1 s BarRows, by the same rule.
    pub seconds: Vec<Value>,
    /// Each live fixture by product: its lines in file order, each with at (the
    /// knowable_utc) and rows (a chains line with its spot too, a by-order depth
    /// line with its orders) or shut.
    pub live: BTreeMap<String, Vec<Value>>,
    /// Some depth batch carries orders: the replay sends depth as order events.
    pub by_order: bool,
    /// (anchor, period): the minute of the earliest live batch and the seconds of one loop: the minutes the lines and bars cover.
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
        let mut sizes: Vec<(i64, Decimal)> = Vec::new();
        let mut by_order = false;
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
            let decimal = |text: &str, what: &str, place: &str| {
                Decimal::from_str(text)
                    .map_err(|_| format!("{file} {place}: {what} `{text}` is not a decimal"))
            };
            let price = |at: i64, seq: usize, text: &str, place: &str| {
                let dec = decimal(text, "price", place)?;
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
                        let place = format!("batch {b} row {j}");
                        let text = row["price"].as_str().unwrap_or_default();
                        points.push(price(at, points.len(), text, &place)?);
                        // protocol_row drops a null size; a size it keeps is a string.
                        if let Some(size) = row.get("size") {
                            let size = decimal(size.as_str().unwrap_or_default(), "size", &place)?;
                            sizes.push((at, size));
                        }
                    }
                    rows.push(row);
                }
                let mut line = json!({ "at": at, "rows": rows });
                if let Some(orders) = &batch.orders {
                    let events = (orders.iter().enumerate())
                        .map(|(j, event)| {
                            protocol_row("OrderEvent", event)
                                .map_err(|why| format!("{file} batch {b} event {j}: {why}"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    line["orders"] = json!(events);
                    by_order = true;
                }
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
        points.sort_by_key(|p| (p.0, p.1, p.2));
        let (minutes, seconds) = (bars(&points, &sizes, 60)?, bars(&points, &sizes, 1)?);
        let anchor = minute(first);
        // An instant on the end boundary opens no minute; a bar's own minute is covered.
        let bar_end = minutes
            .last()
            .map_or(0, |bar| bar["ts_utc"].as_i64().unwrap_or(0) + 60);
        let end = (last + 59).div_euclid(60) * 60;
        let clock = (anchor, (end.max(bar_end) - anchor).max(60));
        Ok(Self {
            item,
            bars: minutes,
            seconds,
            live,
            by_order,
            clock,
            unplayed,
        })
    }
}

/// Bars `width` seconds wide by `check`'s rule, `points` in time order: a
/// point opens the bar of its period at the price of the point before it (the
/// first at its own), and `high` and `low` are the extremes of that open and
/// the period's points; a period with no point has no bar. A period with
/// trades carries their summed `size` as `volume`.
fn bars(points: &[Point], sizes: &[(i64, Decimal)], width: i64) -> Result<Vec<Value>, String> {
    let period = |t: i64| t.div_euclid(width) * width;
    let mut volume: BTreeMap<i64, Decimal> = BTreeMap::new();
    for (at, size) in sizes {
        *volume.entry(period(*at)).or_default() += size;
    }
    // (ts_utc, open, high, low, close), each price its fixture's text and value.
    type Price = (String, Decimal);
    let mut out: Vec<(i64, Price, Price, Price, String)> = Vec::new();
    let mut prev: Option<Price> = None;
    for Point(at, _, _, text, dec) in points {
        let (t, dec) = (period(*at), *dec);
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
        prev = Some((text.clone(), dec));
    }
    if out.is_empty() {
        return Err("no price for candles: add a spot to the batches of a fixture".into());
    }
    Ok(out
        .into_iter()
        .map(|(ts_utc, open, high, low, close)| {
            let mut bar = json!({ "ts_utc": ts_utc, "open": open.0, "high": high.0, "low": low.0, "close": close });
            if let Some(size) = volume.get(&ts_utc) {
                bar["volume"] = json!(size.to_string());
            }
            bar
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
        let Some(lines) = recording.live.get(product) else {
            continue;
        };
        // Readiness serves a need naming fields only off what a source fills.
        let rows: Vec<&Value> = (lines.iter())
            .flat_map(|l| l["rows"].as_array().into_iter().flatten())
            .collect();
        let optional = DataProduct::of_wire(product).map_or(&[][..], fills_of);
        let fills: Vec<&str> = (optional.iter().copied())
            .filter(|column| rows.iter().any(|row| row.get(*column).is_some()))
            .collect();
        let fills = serde_json::to_string(&fills).map_err(|e| e.to_string())?;
        for span in spans {
            let class = if product == "chains" { "option" } else { class };
            let delay = match *span {
                "live" if product == "depth" && recording.by_order => {
                    ", delay_s = 0, by_order = true"
                }
                "live" => ", delay_s = 0",
                _ => "",
            };
            reads.push(format!(
                r#"{{ class = "{class}", product = "{product}", span = "{span}"{delay}, fills = {fills} }}"#
            ));
        }
    }
    let taji = serde_json::to_string(taji).map_err(|e| e.to_string())?;
    let manifest = format!(
        "id = \"taji-replay\"\nname = \"Taji replay\"\nversion = \"0.1.0\"\ntaji = {taji}\n\n\
         [process]\nrun = [\"replay.py\"]\npython = {{}}\n\n\
         [[sources]]\nid = \"taji-replay\"\nreads = [\n  {}\n]\nbars = {{ timeframes = [\"1s\", \"1m\"] }}\n",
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
        (
            "recording/bars_1s.jsonl".to_string(),
            lines(&recording.seconds),
        ),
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
        let root = Path::new(env!("TAJI_CHECKOUT"));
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
    /// A depth fixture with no orders, then a shut, and the print beside it.
    const BOOK: &str = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":60,\"rows\":[{\"side\":\"bid\",\"level\":0,\"price\":\"1.5\",\"size\":\"3\"}]}\n{\"knowable_utc\":120,\"shut\":\"gone\",\"rows\":[]}\n";
    const PRINT: &str = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":61,\"rows\":[{\"price\":\"1.5\",\"size\":\"1\"}]}\n";

    #[test]
    fn plugin_dev_recording_is_its_played_fixtures_lines_their_bars_and_the_minutes_they_cover() {
        let gex: &str = &repo("plugins/taji-gex/fixtures/chains.jsonl");
        let scaffold: &str = &repo(SCAFFOLD);
        let tape: &str = &repo(TAPE);
        let quotes = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":1,\"rows\":[]}\n";
        let flat = ["1796050800", "100.00", "100.00", "100.00", "100.00"];
        for (case, files, period, live, bars, first, unplayed) in [
            (
                "the gex fixture",
                vec![("chains", gex)],
                21660,
                vec![("chains", 18)],
                18,
                ["1796050800", "6000.00", "6000.00", "6000.00", "6000.00"],
                vec![],
            ),
            (
                "the scaffold's",
                vec![("chains", scaffold)],
                240,
                vec![("chains", 4)],
                4,
                flat,
                vec![],
            ),
            (
                "the tape beside the scaffold's, its prints in the first bar",
                vec![("chains", scaffold), ("trades", tape)],
                240,
                vec![("chains", 4), ("trades", 5)],
                4,
                ["1796050800", "100.00", "100.03", "99.97", "99.99"],
                vec![],
            ),
            (
                "a product that is not played, beside the scaffold's",
                vec![("chains", scaffold), ("quotes", quotes)],
                240,
                vec![("chains", 4)],
                4,
                flat,
                vec!["quotes"],
            ),
        ] {
            let r = Recording::of(&set(&files)).unwrap();
            assert_eq!(r.clock, (1796050800, period), "{case}");
            let lines: Vec<(&str, usize)> = (r.live.iter())
                .map(|(product, lines)| (product.as_str(), lines.len()))
                .collect();
            assert_eq!(lines, live, "{case}");
            assert_eq!(r.bars.len(), bars, "{case}");
            assert_eq!(bar(&r, 0), first, "{case}");
            assert_eq!(r.unplayed, unplayed, "{case}");
        }
        let r = Recording::of(&set(&[("chains", gex)])).unwrap();
        assert_eq!(r.item, "index:$SPX");
        assert_eq!(r.live["chains"][0]["spot"], "6000.00");
        let [_, open, _, _, close] = bar(&r, 1);
        assert_eq!([open, close], ["6000.00", "6002.50"]);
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

    /// A line on a minute boundary opens no minute: loop minute 5 would hold no trade and no bar.
    #[test]
    fn plugin_dev_recording_loops_the_minutes_its_lines_cover_not_the_boundary_after() {
        let trades = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":1796050810,\"rows\":[{\"price\":\"1.5\",\"size\":\"1\"}]}\n";
        let depth = |at: i64| {
            format!(
                "{{\"item\":\"future:ES\"}}\n{{\"knowable_utc\":{at},\"rows\":[{{\"side\":\"bid\",\"level\":0,\"price\":\"1.5\",\"size\":\"3\"}}]}}\n"
            )
        };
        let clock = |at: i64| {
            Recording::of(&set(&[("trades", trades), ("depth", &depth(at))]))
                .unwrap()
                .clock
        };
        assert_eq!(clock(1796050860), (1796050800, 60));
        assert_eq!(clock(1796050861), (1796050800, 120));
        let flow =
            |product: &str| repo(&format!("plugins/taji-orderflow/fixtures/{product}.jsonl"));
        let r = Recording::of(&set(&[
            ("depth", &flow("depth")),
            ("trades", &flow("trades")),
        ]))
        .unwrap();
        assert_eq!(r.clock, (1796137200, 600));
        assert_eq!(r.bars.len(), 10);
    }

    /// A second's bar is drawn as a minute's: opened at the price before it,
    /// its own prints' extremes and close, their summed size.
    #[test]
    fn plugin_dev_recording_seconds_and_minutes_carry_their_prints_and_traded_size() {
        let trades = "{\"item\":\"future:ES\"}\n\
            {\"knowable_utc\":1796050810,\"rows\":[{\"price\":\"1.5\",\"size\":\"12\"},{\"price\":\"1.75\",\"size\":\"3\"}]}\n\
            {\"knowable_utc\":1796050812,\"rows\":[{\"price\":\"1.25\",\"size\":\"5\"}]}\n";
        let r = Recording::of(&set(&[("trades", trades)])).unwrap();
        let row = |b: &Value| {
            ["ts_utc", "open", "high", "low", "close", "volume"]
                .map(|k| b[k].to_string().trim_matches('"').to_string())
        };
        assert_eq!(
            r.seconds.iter().map(row).collect::<Vec<_>>(),
            [
                ["1796050810", "1.5", "1.75", "1.5", "1.75", "15"],
                ["1796050812", "1.75", "1.75", "1.25", "1.25", "5"],
            ]
        );
        assert_eq!(r.bars.len(), 1);
        assert_eq!(r.bars[0]["volume"], "20");

        let two_minutes = "{\"item\":\"future:ES\"}\n\
            {\"knowable_utc\":1796050810,\"rows\":[{\"price\":\"1.5\",\"size\":\"12\"},{\"price\":\"1.75\",\"size\":\"3\"}]}\n\
            {\"knowable_utc\":1796050870,\"rows\":[{\"price\":\"1.5\",\"size\":\"5\"}]}\n";
        let r = Recording::of(&set(&[("trades", two_minutes)])).unwrap();
        assert_eq!(r.bars[0]["volume"], "15");
        assert_eq!(r.bars[1]["volume"], "5");
        let spot = Recording::of(&set(&[("chains", &repo(SCAFFOLD))])).unwrap();
        assert!(spot.bars.iter().all(|b| b.get("volume").is_none()));
    }

    #[test]
    fn plugin_dev_recording_refuses_a_fixture_it_cannot_play_saying_where_and_why() {
        let size = "{\"item\":\"future:ES\"}\n\
            {\"knowable_utc\":1796050810,\"rows\":[{\"price\":\"1.5\",\"size\":\"1\"},{\"price\":\"1.5\",\"size\":\"x\"}]}\n";
        let other: &str = &repo(SCAFFOLD).replacen("index:$TOY", "index:$OTHER", 1);
        let tape: &str = &repo(TAPE);
        let quotes = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":1,\"rows\":[]}\n";
        let no_spot = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":60,\"rows\":[]}\n";
        let event = "{\"item\":\"future:ES\"}\n{\"knowable_utc\":60,\"orders\":[{\"action\":\"clear\"}],\"rows\":[]}\n";
        let row = "{\"item\":\"index:$TOY\"}\n{\"knowable_utc\":60,\"spot\":\"1\",\"rows\":[{\"contract\":\"A\"},{\"iv\":\"1\"}]}\n";
        for (case, files, why) in [
            (
                "a size that is no decimal",
                vec![("trades", size)],
                "fixtures/trades.jsonl batch 0 row 1: size `x` is not a decimal",
            ),
            (
                "two items",
                vec![("chains", other), ("trades", tape)],
                "fixtures/chains.jsonl names index:$OTHER and fixtures/trades.jsonl names index:$TOY: plugin dev plays one item",
            ),
            (
                "a product that is not played, alone",
                vec![("quotes", quotes)],
                "no fixture to play: plugin dev plays chains, trades and depth",
            ),
            (
                "no price for a candle",
                vec![("chains", no_spot)],
                "no price for candles: add a spot to the batches of a fixture",
            ),
            (
                "an order event with no instant",
                vec![("depth", event), ("trades", PRINT)],
                "fixtures/depth.jsonl batch 0 event 0: no ts_event",
            ),
            (
                "a row with no contract",
                vec![("chains", row)],
                "fixtures/chains.jsonl batch 0 row 1: no contract",
            ),
        ] {
            let said = Recording::of(&set(&files)).err();
            assert_eq!(said.as_deref(), Some(why), "{case}");
        }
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

    /// `recording/` holds a file for each of `fixtures`' products and no
    /// other, each only keys its `$def` declares.
    fn lines_lie_within_their_defs(dir: &Path, fixtures: &[(&str, &str)]) {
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
            let path = dir.join(format!("recording/{product}.jsonl"));
            let given = fixtures.iter().any(|(name, _)| *name == product);
            assert_eq!(path.is_file(), given, "{product}");
            if !given {
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            let declared = schema()["$defs"][def]["properties"].as_object().unwrap();
            for line in text.lines() {
                let line: Value = serde_json::from_str(line).unwrap();
                assert!(
                    line.as_object()
                        .unwrap()
                        .keys()
                        .all(|k| ["at", "rows", "orders", "spot", "shut"].contains(&k.as_str())),
                    "{line}"
                );
                let event = schema()["$defs"]["OrderEvent"]["properties"]
                    .as_object()
                    .unwrap();
                for e in line["orders"].as_array().into_iter().flatten() {
                    assert!(
                        e.as_object().unwrap().keys().all(|k| event.contains_key(k)),
                        "{e}"
                    );
                }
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
        let declared = schema()["$defs"]["BarRow"]["properties"]
            .as_object()
            .unwrap();
        for file in ["bars", "bars_1s"] {
            let bars =
                std::fs::read_to_string(dir.join(format!("recording/{file}.jsonl"))).unwrap();
            assert!(bars.lines().count() > 0, "{file}");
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
    }

    #[test]
    fn plugin_dev_lay_reads_bars_and_each_recorded_product() {
        let gex: &str = &repo("plugins/taji-gex/fixtures/chains.jsonl");
        let scaffold: &str = &repo(SCAFFOLD);
        let tape: &str = &repo(TAPE);
        for (case, files, taji, index, read) in [
            (
                "the gex fixture",
                vec![("chains", gex)],
                ">=0.4, <0.5",
                r#"{"anchor":1796050800,"item":"index:$SPX","period":21660}"#,
                vec![
                    "index bars history",
                    "index bars live 0",
                    "option chains history",
                ],
            ),
            (
                "the tape",
                vec![("trades", tape)],
                ">=0.4, <0.5",
                r#"{"anchor":1796050800,"item":"index:$TOY","period":60}"#,
                vec![
                    "index bars history",
                    "index bars live 0",
                    "index trades live 0",
                ],
            ),
            (
                "the tape beside the scaffold",
                vec![("chains", scaffold), ("trades", tape)],
                ">=0.4, <0.5",
                r#"{"anchor":1796050800,"item":"index:$TOY","period":240}"#,
                vec![
                    "index bars history",
                    "index bars live 0",
                    "index trades live 0",
                    "option chains history",
                ],
            ),
            (
                "a depth fixture",
                vec![("depth", BOOK), ("trades", PRINT)],
                "*",
                r#"{"anchor":60,"item":"future:ES","period":60}"#,
                vec![
                    "future bars history",
                    "future bars live 0",
                    "future trades live 0",
                    "future depth now",
                    "future depth live 0",
                ],
            ),
        ] {
            let (tmp, m) = laid(&files, taji);
            assert_eq!(reads(&m), read, "{case}");
            assert_eq!(m.taji.as_deref(), Some(taji), "{case}");
            assert_eq!(
                m.sources[0].bars.as_ref().unwrap().timeframes,
                ["1s", "1m"],
                "{case}"
            );
            assert!(tmp.path().join("replay.py").is_file(), "{case}");
            lines_lie_within_their_defs(tmp.path(), &files);
            let held = std::fs::read_to_string(tmp.path().join("recording/index.json")).unwrap();
            assert_eq!(held, index, "{case}");
        }
    }

    #[test]
    fn plugin_dev_lay_of_a_depth_fixture_reads_it_live_by_order_where_it_holds_orders_and_lays_them()
     {
        let by_order = |m: &taji_plugin::Manifest| -> Vec<String> {
            (m.sources[0].reads.iter().flatten())
                .filter(|r| r.by_order)
                .map(|r| format!("{} {} {}", r.class, r.product, r.span))
                .collect()
        };
        let (tmp, m) = laid(&[("depth", BOOK), ("trades", PRINT)], "*");
        assert!(by_order(&m).is_empty(), "{:?}", by_order(&m));
        let depth = std::fs::read_to_string(tmp.path().join("recording/depth.jsonl")).unwrap();
        assert!(!depth.contains("orders"), "{depth}");

        let depth = concat!(
            "{\"item\":\"future:ES\"}\n",
            "{\"knowable_utc\":60,\"orders\":[{\"action\":\"clear\",\"ts_event\":59},{\"action\":\"add\",\"ts_event\":\"59\",\"order_id\":\"7\",\"side\":\"bid\",\"price\":\"1.5\",\"size\":\"3\",\"last\":true}],",
            "\"rows\":[{\"side\":\"bid\",\"level\":0,\"price\":\"1.5\",\"size\":\"3\"}]}\n",
            "{\"knowable_utc\":120,\"shut\":\"gone\",\"rows\":[]}\n",
        );
        let files = [("depth", depth), ("trades", PRINT)];
        let (tmp, m) = laid(&files, "*");
        assert_eq!(by_order(&m), ["future depth live"]);
        lines_lie_within_their_defs(tmp.path(), &files);
        let depth = std::fs::read_to_string(tmp.path().join("recording/depth.jsonl")).unwrap();
        let lines: Vec<Value> = depth
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            lines[0]["orders"],
            json!([
                { "action": "clear", "ts_event": "59" },
                { "action": "add", "ts_event": "59", "order_id": "7", "side": "bid", "price": "1.5", "size": "3", "last": true }
            ])
        );
        assert_eq!(
            lines[0]["rows"],
            json!([{ "side": "bid", "level": 0, "price": "1.5", "size": "3" }])
        );
        assert!(lines[1].get("orders").is_none());
    }

    /// Order flow's prints and footprint need `trades` with `size`, and the
    /// GEX layers `chains` with `iv` and `open_interest` (quoted, so the kernel
    /// holds the chain): the replay serves a need naming fields only where its
    /// manifest states it fills them.
    #[test]
    fn plugin_dev_lay_fills_the_columns_its_rows_state() {
        let fixture = |plugin: &str, product: &str| {
            repo(&format!("plugins/{plugin}/fixtures/{product}.jsonl"))
        };
        let fills = |files: &[(&str, &str)], product: &str| {
            let (_tmp, m) = laid(files, "*");
            (m.sources[0].reads.iter().flatten())
                .filter(|r| r.product == product)
                .map(|r| r.fills.clone())
                .collect::<Vec<_>>()
        };
        let flow = [
            ("depth", fixture("taji-orderflow", "depth")),
            ("trades", fixture("taji-orderflow", "trades")),
        ];
        let flow = flow.each_ref().map(|(p, text)| (*p, text.as_str()));
        assert_eq!(
            fills(&flow, "trades"),
            [["size", "exchange", "conditions", "aggressor"]]
        );
        assert_eq!(
            fills(&flow, "depth"),
            [
                ["side", "price", "size", "count"],
                ["side", "price", "size", "count"]
            ]
        );
        assert!(fills(&flow, "bars").iter().all(Vec::is_empty));
        let gex = fixture("taji-gex", "chains");
        assert_eq!(
            fills(&[("chains", &gex)], "chains"),
            [["bid", "ask", "open_interest", "iv"]]
        );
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
    }
}
