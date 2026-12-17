//! `scripts`: each `[[kernel.indicators]]` script compiled, put through the
//! write check (`Lane::check`), then through its three invariants over the
//! fixture's bars shifted to the rows' week, with the first run's rows fed to
//! its `data.product` entries as the kernel feeds them
//! (`indicators::product_cells`), and held to draw something the rows change.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};
use taji_brokerage::DataProduct;
use taji_indicators::manifest::{Asof, Data, Feed, PRODUCT_WIDTH};
use taji_indicators::stream::Bar;
use taji_plugin::Manifest;
use taji_script::{Lane, TICKED, fixture, fixture_feeds};

use super::{Played, fail};
use crate::indicators::{ProductRows, product_cells, product_columns, product_entry};

const WEEK: i64 = 604_800;

/// One `data.product` entry the plugin's rows serve.
struct Entry {
    name: String,
    /// `Some` where the plugin's own rows feed it.
    rows: Option<ProductRows>,
    open: bool,
}

/// The `scripts` step's line.
pub(super) fn step(dir: &Path, m: &Manifest, played: Option<&Played>) -> String {
    let (Ok(line) | Err(line)) = scripts(dir, m, played);
    line
}

fn scripts(dir: &Path, m: &Manifest, played: Option<&Played>) -> Result<String, String> {
    crate::plugin::assemblyscript(m)
        .map_err(|e| fail("scripts", &e, "name its .rs file as `source`"))?;
    let list = taji_host::scripts(dir, m)
        .map_err(|e| fail("scripts", &e, "change [[kernel.indicators]] as it says"))?;
    if list.is_empty() {
        return Ok("SKIP scripts: it ships no script".into());
    }
    run(m, list, played)
}

fn run(
    m: &Manifest,
    list: Vec<(String, String)>,
    played: Option<&Played>,
) -> Result<String, String> {
    let bad = |why: String, fix: &str| fail("scripts", &why, fix);
    let Some(played) = played else {
        return Ok("SKIP scripts: rows failed".into());
    };
    taji_host::register_products(m).map_err(|e| bad(e, "change [[products]] as it says"))?;
    crate::plugin::set_product_words(&m.id, Some(m));

    let stamped = played.stamped(m);
    let newest = stamped
        .values()
        .flatten()
        .filter_map(|row| row["knowable_utc"].as_i64())
        .max();
    let grid = fixture();
    let bars = shifted(
        grid,
        newest.unwrap_or_else(|| grid.last().map_or(0, |b| b.time + b.span)),
    );
    let mut batches = BTreeMap::new();
    for decl in &m.products {
        let product = format!("{}.{}", m.id, decl.name);
        let rows = Value::Array(stamped[&decl.name].clone());
        let batch = DataProduct::of_wire(&product)
            .ok_or_else(|| format!("no product {product}"))
            .and_then(|p| p.batch(&rows))
            .map_err(|e| {
                bad(
                    format!("{product} rows: {e}"),
                    "give each row its instant column, ts_utc or ts_ms, and the columns it declares",
                )
            })?;
        batches.insert(product, batch);
    }

    let lane = Lane::shared();
    for (name, source) in list {
        let path = (m.indicators.iter())
            .find(|i| i.name == name)
            .and_then(|i| i.source.as_deref())
            .unwrap_or(&name);
        let (scratch, manifest, report) = crate::customs::checked(&source).map_err(|found| {
            let said: Vec<String> = (found.iter())
                .map(|d| format!("{path}:{}:{}: {}", d.line, d.column, d.message))
                .collect();
            bad(said.join("; "), "fix the script as the message says")
        })?;
        if let Some((why, fix)) = crate::customs::failed(&report) {
            return Err(bad(
                format!("{name}: {why} on the write check's fixture"),
                fix,
            ));
        }
        let def = scratch.def();
        let manifest = if manifest.computed {
            lane.bound(def, &Value::Null).map_err(|f| {
                bad(
                    format!("{name}: {}", f.message),
                    "fix the script as it says",
                )
            })?
        } else {
            manifest
        };

        let mut entries = Vec::new();
        for (n, data) in &manifest.data {
            let Data::Product {
                product,
                words,
                symbol,
                asof,
            } = data
            else {
                continue;
            };
            let refused =
                |e: String| bad(format!("{name}: {e}"), "change the data entry as it says");
            let (served, canonical) = product_entry(n, product, words).map_err(refused)?;
            let mut rows = None;
            if symbol.is_none()
                && let Some(batch) = batches.get(product)
            {
                let (_, default) = product_entry(n, product, &Map::new()).map_err(refused)?;
                if canonical != default {
                    return Err(bad(
                        format!(
                            "{name}: data {n} reads {product} at {canonical}; check computes it at its default words {default}"
                        ),
                        "default the script's inputs to the product's default words",
                    ));
                }
                rows = Some(
                    ProductRows::of(std::slice::from_ref(batch), &served)
                        .map_err(|e| bad(format!("{name}: {product} rows: {e}"), "fix the rows"))?,
                );
            }
            entries.push(Entry {
                name: n.clone(),
                rows,
                open: *asof == Some(Asof::Open),
            });
        }
        let Some(first) = entries.iter().find(|e| e.rows.is_some()) else {
            continue;
        };

        let feeds = fixture_feeds(&manifest, &Value::Null, &bars, bars.len())
            .map_err(|e| bad(format!("{name}: {e}"), "fix the script as it says"))?;
        let bare: Vec<Vec<f64>> = (0..bars.len())
            .map(|i| feeds.iter().map(|col| col[i]).collect())
            .collect();
        let mut offsets = BTreeMap::new();
        let mut at = 0;
        for feed in manifest.feeds() {
            if let Feed::Product(n) = feed {
                offsets.insert(n, at);
            }
            at += feed.width();
        }
        let mut fed = bare.clone();
        for (i, bar) in bars.iter().enumerate() {
            let mut pooled = Vec::new();
            for e in entries.iter().filter(|e| e.rows.is_some()) {
                let o = offsets[e.name.as_str()];
                let was = i.checked_sub(1).and_then(|p| fed[p].get(o + 2)).copied();
                let mut cells = Vec::with_capacity(PRODUCT_WIDTH);
                let end = bar.time + bar.span;
                product_cells(
                    e.rows.as_ref(),
                    e.open,
                    bar.time,
                    end,
                    was,
                    &mut cells,
                    &mut pooled,
                );
                fed[i][o..o + PRODUCT_WIDTH].copy_from_slice(&cells);
            }
            fed[i].extend(pooled);
        }

        let columns = product_columns(&manifest)
            .map_err(|e| bad(format!("{name}: {e}"), "change the data entry as it says"))?;
        let (report, drawn) = lane.check_over(def, &Value::Null, &columns, &bars, &fed);
        if let Some((why, fix)) = crate::customs::failed(&report) {
            return Err(bad(format!("{name}: {why} on the plugin's rows"), fix));
        }
        let (_, undrawn) = lane.check_over(def, &Value::Null, &columns, &bars, &bare);
        if matches!((&drawn, &undrawn), (Some(a), Some(b)) if a.same(b)) {
            return Err(bad(
                format!("{name} draws the same with the fixture's rows as without"),
                &format!(
                    "read data.{}.last by the columns the manifest names",
                    first.name
                ),
            ));
        }
        drop(scratch);
    }
    Ok("PASS scripts".into())
}

/// `rows` by product name, each stamped as the seat stamps a row at its instant:
/// `knowable_utc` that instant (`ts_ms` floored to seconds, else `ts_utc`),
/// `recorded` false, `version` the manifest's, `stated` false. A row with no instant is left
/// unstamped, for the batch to refuse. `Played::stamped` raises it to what its run
/// had handed; `read`, which plays no feed, stamps with this alone.
pub(super) fn stamped(
    m: &Manifest,
    rows: &BTreeMap<String, Vec<Value>>,
) -> BTreeMap<String, Vec<Value>> {
    let [knowable, recorded, version, stated] = taji_plugin::KERNELS;
    (m.products.iter())
        .map(|decl| {
            let ms = decl.columns.iter().any(|c| c.name == "ts_ms");
            let stamped = (rows.get(&decl.name).into_iter().flatten())
                .map(|row| {
                    let mut row = row.clone();
                    let at = if ms {
                        row["ts_ms"].as_i64().map(|t| t.div_euclid(1000))
                    } else {
                        row["ts_utc"].as_i64()
                    };
                    if let (Some(at), Some(object)) = (at, row.as_object_mut()) {
                        object.insert(knowable.into(), at.into());
                        object.insert(recorded.into(), false.into());
                        object.insert(version.into(), m.version.clone().into());
                        object.insert(stated.into(), false.into());
                    }
                    row
                })
                .collect();
            (decl.name.clone(), stamped)
        })
        .collect()
}

/// `bars` moved whole weeks so that `t` falls in their last seven days (dates
/// through the calendar), cut to the first bar closing at or after `t`, then
/// half of [`TICKED`] more: the ticked tail holds `t`'s bar, and both halves of
/// `prefix` run.
fn shifted(bars: &[Bar], t: i64) -> Vec<Bar> {
    let close = |b: &Bar| b.time + b.span;
    let end = bars.last().map_or(0, close);
    let weeks = -(end - t).div_euclid(WEEK);
    let mut moved: Vec<Bar> = (bars.iter())
        .map(|b| {
            let ymd = b.date as i32;
            let day = jiff::civil::date(
                (ymd / 10_000) as i16,
                (ymd / 100 % 100) as i8,
                (ymd % 100) as i8,
            );
            let day = day
                .checked_add(jiff::Span::new().days(7 * weeks))
                .expect("a fixture date moves by whole weeks");
            Bar {
                time: b.time + weeks * WEEK,
                date: f64::from(
                    i32::from(day.year()) * 10_000
                        + i32::from(day.month()) * 100
                        + i32::from(day.day()),
                ),
                ..*b
            }
        })
        .collect();
    let keep = (moved.iter())
        .position(|b| close(b) >= t)
        .map_or(moved.len(), |k| k + 1 + TICKED / 2);
    moved.truncate(keep);
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_check_shifts_the_fixture_to_the_rows_week_and_cuts_after_its_bar() {
        let bars = shifted(fixture(), 1_796_051_100);
        assert_eq!(bars.len(), 739);
        assert_eq!(bars[728].time, 1_796_050_800);
        assert_eq!(bars[728].date, 20_261_130.0);
        assert!(bars[727].time + bars[727].span < 1_796_051_100);
        assert!(bars[728].time + bars[728].span >= 1_796_051_100);
        assert!(bars[0].time < bars[1].time && bars[0].regular_open.is_nan());
    }

    #[test]
    fn plugin_check_scripts_skips_a_plugin_with_no_script_and_one_whose_rows_failed() {
        let toy = |scripts: &str| {
            Manifest::try_parse(&format!(
                "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n[process]\nrun = [\"toy\"]\n{scripts}"
            ))
            .unwrap()
        };
        let none = toy("");
        assert_eq!(
            step(Path::new("."), &none, None),
            "SKIP scripts: it ships no script"
        );
        let some = toy("[[kernel.indicators]]\nname = \"a\"\nsource = \"Cargo.toml\"\n");
        let dir = Path::new(crate::CRATE_DIR);
        assert_eq!(step(dir, &some, None), "SKIP scripts: rows failed");
        let old = toy("[[kernel.indicators]]\nname = \"a\"\nsource = \"a.ts\"\n");
        assert_eq!(
            step(dir, &old, None),
            "FAIL scripts: plugin toy: indicator a is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md) — name its .rs file as `source`"
        );
    }
}
