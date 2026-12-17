//! The kernel's own fixtures: `bars`, the indicator write's bars
//! ([`taji_script::fixture`]) moved [`WEEKS`] on, in eight batches, each
//! knowable at its last bar's close and stating every column a `get` of `bars`
//! answers, and `chains`, the scaffold's. A written version is checked on them
//! for what it reads of either, and on its own `fixtures/` for any other
//! product it reads.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_indicators::stream::Bar;
use taji_plugin::Manifest;

use super::{Batch, Entry, Fixture, Fixtures};

/// The item the kernel's `bars` are of.
const BARS: &str = "equity:TOY";
const BATCHES: usize = 8;
/// Whole weeks the indicator write's bars are moved on, keeping each bar's
/// weekday and hour, so the scaffold's chains (2026-11-30) fall in their
/// fourth batch: a prefix run, cut where the earliest fixture's first half
/// ends, then holds batches of both.
const WEEKS: i64 = 148;

/// The kernel's `bars` and `chains`, by product.
#[must_use]
pub fn kernel() -> &'static Fixtures {
    static KERNEL: OnceLock<Fixtures> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let chains = super::parse(
            "chains",
            include_str!("../plugin/scaffold/chains.jsonl.tmpl"),
        )
        .expect("the scaffold's chains fixture parses");
        Fixtures(BTreeMap::from([
            ("bars".to_string(), bars()),
            ("chains".to_string(), chains),
        ]))
    })
}

/// `dir`'s own fixtures with each of [`kernel`]'s that `manifest` reads in
/// place of `dir`'s of that product, which is not read.
///
/// # Errors
/// The `rows` line refusing one of `dir`'s own, naming a product `manifest`
/// reads that neither holds, or refusing a check on no fixture.
pub fn with(dir: &Path, manifest: &Manifest) -> Result<Fixtures, String> {
    let fixtures = super::own(dir, manifest, kernel())?;
    let held: Vec<&str> = kernel().0.keys().map(String::as_str).collect();
    match (manifest.grants.reads.iter()).find(|product| !fixtures.0.contains_key(*product)) {
        Some(product) => Err(super::fail(
            "rows",
            &format!(
                "`{product}` is a product taji-plugin.toml reads, and no fixture holds it: the kernel's are {}",
                held.join(" and ")
            ),
            &format!("write fixtures/{product}.jsonl, or stop reading `{product}`"),
        )),
        None => super::some(dir, fixtures),
    }
}

fn bars() -> Fixture {
    let bars: Vec<Bar> = (taji_script::fixture().iter())
        .map(|bar| Bar {
            time: bar.time + WEEKS * 7 * 86_400,
            ..*bar
        })
        .collect();
    let batches: Vec<Batch> = (bars.chunks(bars.len().div_ceil(BATCHES)))
        .map(|chunk| Batch {
            knowable_utc: chunk.last().map_or(0, closes),
            spot: None,
            scope: None,
            shut: None,
            orders: None,
            rows: chunk.iter().map(row).collect(),
        })
        .collect();
    Fixture {
        item: BARS.to_string(),
        entries: (0..batches.len()).map(Entry::Batch).collect(),
        batches,
    }
}

fn closes(bar: &Bar) -> i64 {
    bar.time + bar.span
}

/// `bar` as a `get` of `bars` answers it with `rows: true`.
fn row(bar: &Bar) -> Value {
    let symbol = BARS.split_once(':').map_or(BARS, |(_, symbol)| symbol);
    let micros = |s: i64| s * 1_000_000;
    json!({
        "symbol": symbol,
        "provider": null,
        "start_dt": micros(bar.time),
        "knowable": micros(closes(bar)),
        "open": decimal(bar.open, 2),
        "high": decimal(bar.high, 2),
        "low": decimal(bar.low, 2),
        "close": decimal(bar.close, 2),
        "volume": decimal(bar.volume, 0),
        "vwap": null,
        "trade_count": null,
        "up_volume": null,
        "down_volume": null,
    })
}

/// `x` at `dp` places as the kernel's Arrow reply decodes a decimal: no
/// trailing zero.
fn decimal(x: f64, dp: u32) -> String {
    (Decimal::try_from(x).expect("a fixture bar's figure is finite"))
        .round_dp(dp)
        .normalize()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(reads: &[&str]) -> Manifest {
        let reads: Vec<String> = reads.iter().map(|r| format!("\"{r}\"")).collect();
        Manifest::try_parse(&format!(
            "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[grants]\nreads = [{}]\n",
            reads.join(", ")
        ))
        .unwrap()
    }

    /// What a real plugin is answered, which spawns one: a Unix shell script.
    #[cfg(unix)]
    mod real {
        use std::collections::BTreeSet;
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        use taji_trading::hub::HistoryPlane;
        use taji_trading::hub::fake::{store, stored_hub, stored_minutes_on};

        use super::*;
        use crate::wire::{Reply, Request};

        /// The wall instant the kernel answers at, past every bar below.
        const NOW: i64 = 1_800_000_000;
        const HANG: Duration = Duration::from_secs(60);

        /// Each column of the first row of a plugin's `get` of `bars` with `rows:
        /// true`, asked of a kernel that answers it from Alpaca's stored minutes:
        /// a process `get` reads the store alone, which ranks the admitted sources
        /// stating bars.
        fn a_real_gets_columns() -> BTreeSet<String> {
            let _vendors = crate::wire::fixture::composed();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (_cache, store) = store();
            let times = [NOW - 3_600, NOW - 3_540];
            stored_minutes_on(
                &store,
                "TOY",
                &times,
                taji_alpaca::provider(),
                taji_types::Adjustment::SplitSpinoff,
            );
            let plane: Arc<dyn HistoryPlane> = stored_hub(&runtime, &store);
            let served = plane.clone();
            let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> = Arc::new(move |request| {
                crate::wire::data::intercept(&request, &store, &served, NOW, &|_| None)
                    .expect("a data route")
            });
            let wired = crate::wire::ws::Wired::default();
            wired.set(("token".into(), answer, plane)).ok().unwrap();

            let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let dir = plugins.path().join("asker");
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(
                dir.join("taji-plugin.toml"),
                "id = \"asker\"\nname = \"Asker\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"asker.sh\"]\n\n[grants]\nreads = [\"bars\"]\n",
            )
            .unwrap();
            let answered = dir.join("answered.json");
            let query = format!(
                "symbols=equity:TOY&timeframe=1m&from={}&to={}",
                times[0] - 60,
                times[1] + 60
            );
            taji_plugin::script::write_script(
                &dir.join("asker.sh"),
                &format!(
                    concat!(
                        "#!/bin/sh\n",
                        "printf '{{\"hello\":\"taji-plugin/1\",\"id\":\"asker\"}}\\n'\n",
                        "printf '{{\"ask\":1,\"get\":{{\"product\":\"bars\",\"query\":\"{query}\",\"rows\":true}}}}\\n'\n",
                        "while IFS= read -r line; do\n",
                        "  case \"$line\" in\n",
                        "    *'\"ask\":1,'*) printf '%s\\n' \"$line\" > '{tmp}' && mv '{tmp}' '{answered}' ;;\n",
                        "  esac\n",
                        "done\n",
                    ),
                    query = query,
                    tmp = dir.join("answering").display(),
                    answered = answered.display(),
                ),
            );
            let hosted = taji_host::load(
                &dir,
                state.path(),
                &Err(String::new()),
                &crate::wire::ws::process_asks(wired, None, Arc::new(Vec::new)),
                taji_host::Kind::Dev,
                taji_host::proxy::system,
                |_| Ok(taji_host::Backend::Unsandboxed),
            )
            .map_err(|(_, why)| why)
            .unwrap();
            taji_plugin::Plugin::build(
                &hosted,
                &mut taji_plugin::Build::new(taji_plugin::Post::new(|_| {})),
            );
            runtime.block_on(hosted.process().start()).unwrap();
            let since = Instant::now();
            let said = loop {
                if let Ok(text) = std::fs::read_to_string(&answered) {
                    break serde_json::from_str::<Value>(&text).unwrap();
                }
                assert!(since.elapsed() < HANG, "the plugin's get was not answered");
                std::thread::sleep(Duration::from_millis(50));
            };
            runtime.block_on(hosted.process().stop());
            let row = &said["ok"]["rows"][0];
            assert_eq!(row["provider"], "alpaca", "{said}");
            row.as_object().unwrap().keys().cloned().collect()
        }

        #[test]
        fn heavy_the_kernels_bars_state_every_column_a_real_get_of_bars_answers_a_plugin() {
            let columns = a_real_gets_columns();
            let bars = &kernel().0["bars"];
            for row in bars.batches.iter().flat_map(|b| &b.rows) {
                let keys: BTreeSet<String> = row.as_object().unwrap().keys().cloned().collect();
                assert_eq!(keys, columns, "{row}");
            }
        }
    }

    #[test]
    fn the_kernels_bars_are_the_indicator_writes_in_eight_batches_each_knowable_at_its_last_close()
    {
        let written = taji_script::fixture();
        let bars = &kernel().0["bars"];
        assert_eq!(bars.item, "equity:TOY");
        assert_eq!(bars.batches.len(), 8);
        assert_eq!(bars.entries, (0..8).map(Entry::Batch).collect::<Vec<_>>());
        let rows: Vec<&Value> = bars.batches.iter().flat_map(|b| &b.rows).collect();
        assert_eq!(rows.len(), written.len());
        for (row, bar) in rows.iter().zip(written) {
            assert_eq!(
                row["start_dt"],
                json!((bar.time + WEEKS * 7 * 86_400) * 1_000_000)
            );
            assert_eq!(row["close"], json!(decimal(bar.close, 2)));
        }
        for batch in &bars.batches {
            let ipc = super::super::reply::ipc("bars", &bars.item, Some(batch)).unwrap();
            assert_eq!(taji_host::decode(&ipc).unwrap().rows, batch.rows);
            let last = batch.rows.last().unwrap();
            assert_eq!(
                json!(batch.knowable_utc * 1_000_000),
                last["knowable"],
                "{last}"
            );
            assert_eq!(
                batch.knowable_utc,
                last["start_dt"].as_i64().unwrap() / 1_000_000 + 900
            );
        }
        assert_eq!(rows[0]["open"], "100", "{}", rows[0]);
    }

    #[test]
    fn with_lays_the_kernels_fixtures_a_version_reads_over_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let alone = with(tmp.path(), &reading(&["bars"])).unwrap();
        assert_eq!(alone.0.keys().collect::<Vec<_>>(), ["bars"]);
        assert_eq!(alone.0["bars"], kernel().0["bars"]);

        std::fs::create_dir(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/chains.jsonl"),
            "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":100,\"rows\":[]}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("fixtures/trades.jsonl"),
            "{\"item\":\"equity:TOY\"}\n{\"knowable_utc\":100,\"rows\":[]}\n",
        )
        .unwrap();
        let laid = with(tmp.path(), &reading(&["bars", "chains", "trades"])).unwrap();
        assert_eq!(
            laid.0.keys().collect::<Vec<_>>(),
            ["bars", "chains", "trades"]
        );
        assert_eq!(laid.0["bars"], kernel().0["bars"]);
        assert_eq!(laid.0["chains"], kernel().0["chains"]);
        assert_eq!(laid.0["trades"].item, "equity:TOY");

        assert_eq!(
            with(tmp.path(), &reading(&["chains", "trades", "quotes"])).unwrap_err(),
            "FAIL rows: `quotes` is a product taji-plugin.toml reads, and no fixture holds it: the kernel's are bars and chains — write fixtures/quotes.jsonl, or stop reading `quotes`"
        );
        assert!(
            with(tmp.path(), &reading(&["chains"]))
                .unwrap_err()
                .starts_with("FAIL rows: fixtures/trades.jsonl: `trades` is not a product taji-plugin.toml reads"),
        );
    }

    #[test]
    fn the_prefix_run_of_a_version_reading_the_kernels_bars_and_chains_holds_each() {
        let tmp = tempfile::tempdir().unwrap();
        let (half, last) = with(tmp.path(), &reading(&["bars", "chains"]))
            .unwrap()
            .halved()
            .unwrap();
        for product in ["bars", "chains"] {
            assert!(
                !half.0[product].batches.is_empty(),
                "no {product} batch at or before {last}"
            );
        }
    }

    #[test]
    fn with_refuses_a_version_that_reads_nothing_and_holds_no_fixture() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            with(tmp.path(), &reading(&[])).unwrap_err(),
            format!(
                "FAIL rows: no fixture in {} — write fixtures/<product>.jsonl for a product its manifest reads",
                tmp.path().join("fixtures").display()
            )
        );
    }

    #[test]
    fn with_reads_no_own_fixture_of_a_product_the_kernel_lays() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("fixtures")).unwrap();
        for product in ["bars", "chains"] {
            std::fs::write(
                tmp.path().join(format!("fixtures/{product}.jsonl")),
                "{\"item\":\"equity:TOY\"}\nnot a batch\n",
            )
            .unwrap();
        }
        let laid = with(tmp.path(), &reading(&["bars", "chains"])).unwrap();
        assert_eq!(laid.0["bars"], kernel().0["bars"]);
        assert_eq!(laid.0["chains"], kernel().0["chains"]);
    }
}
