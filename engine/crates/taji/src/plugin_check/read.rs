//! `read`: each product a `history` source row names is read over the first
//! run's span of its live rows, `[first instant, last + 1)`, on the first
//! fixture's item at default words, its `get`s answered from the fixtures as
//! the live run's are. Its rows are held to their columns (`fits`), to a second
//! run's read byte for byte, and, at each instant live also pushed, to live by
//! the kernel's rule: a `marks` or unshaped product's rows there as a set of
//! events in any order, any other's first row (the one the kernel keeps, of
//! live and of history alike) cell for cell; a read sharing no instant with
//! live fails, as nothing held it to live.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};
use taji_host::Runtime;
use taji_plugin::{Manifest, ProductDecl, Refusal, Shape};

use super::{Failed, Fixtures, Played, With, fail, fits, instant, scripts::stamped, start};

/// Says the `read` line of each product with a `history` source row.
pub(super) async fn step(
    dir: &Path,
    m: &Manifest,
    fixtures: &Fixtures,
    first: &Played,
    with: &With,
    python: &Result<Runtime, String>,
    say: &mut dyn FnMut(String),
) {
    let history: Vec<&ProductDecl> = (m.products.iter())
        .filter(|d| {
            let product = format!("{}.{}", m.id, d.name);
            (m.sources.iter())
                .flat_map(|s| s.reads.iter().flatten())
                .any(|r| r.span == "history" && r.product == product)
        })
        .collect();
    if history.is_empty() {
        say("SKIP read: no product declares a history source".into());
        return;
    }
    let item = fixtures.0.values().next().map_or("", |f| f.item.as_str());
    let (class, asked) = item.split_once(':').unwrap_or_default();
    let mut asks = Vec::new();
    for decl in history {
        let product = format!("{}.{}", m.id, decl.name);
        let live = first.rows.get(&decl.name).cloned().unwrap_or_default();
        let at = instants(m, decl, &live).into_iter().flatten();
        let Some((from, to)) = at.clone().min().zip(at.max().map(|t| t + 1)) else {
            say(format!(
                "SKIP read: {product}: live pushed no row to span a read"
            ));
            continue;
        };
        let body = json!({ "source": m.id, "product": product, "class": class, "asked": asked, "from": from, "to": to, "limit": null, "words": {} });
        asks.push((decl, live, body));
    }
    let bodies: Vec<&Value> = asks.iter().map(|(_, _, body)| body).collect();
    let answered = match answers(dir, m, fixtures, &bodies, "read", with, python).await {
        Ok(one) => answers(dir, m, fixtures, &bodies, "read-again", with, python)
            .await
            .map(|two| (one, two)),
        Err(why) => Err(why),
    };
    let (one, two) = match answered {
        Ok(both) => both,
        Err(why) => {
            let log = format!("see its log under {}", with.out(dir, "").1);
            say(fail("read", &why, &log));
            return;
        }
    };
    for (((decl, live, _), one), two) in asks.iter().zip(&one).zip(&two) {
        say(judge(m, decl, live, one, two));
    }
}

/// One run's answer to each of `bodies`, its home `<name>` where `with` writes.
pub(super) async fn answers(
    dir: &Path,
    m: &Manifest,
    fixtures: &Fixtures,
    bodies: &[&Value],
    name: &str,
    with: &With,
    python: &Result<Runtime, String>,
) -> Result<Vec<Result<Value, Refusal>>, String> {
    let (process, _, _) = start(dir, m, fixtures, name, with, python)
        .await
        .map_err(|(Failed::Hello { why, .. } | Failed::Rows { why, .. })| why)?;
    let mut out = Vec::new();
    for body in bodies {
        out.push(process.call("read", (*body).clone()).await);
    }
    process.stop().await;
    Ok(out)
}

/// Each of `rows`' instant, as the seat stamps it.
fn instants(m: &Manifest, decl: &ProductDecl, rows: &[Value]) -> Vec<Option<i64>> {
    let [knowable, ..] = taji_plugin::KERNELS;
    let held = BTreeMap::from([(decl.name.clone(), rows.to_vec())]);
    (stamped(m, &held)[&decl.name].iter())
        .map(|row| row[knowable].as_i64())
        .collect()
}

/// `rows` by instant, with `single` the first alone.
fn by_instant<'a>(
    decl: &ProductDecl,
    rows: &'a [Value],
    single: bool,
) -> BTreeMap<i64, Vec<&'a Value>> {
    let mut out: BTreeMap<i64, Vec<&Value>> = BTreeMap::new();
    for row in rows {
        if let Some(at) = instant(decl, row) {
            let held = out.entry(at).or_default();
            if !single || held.is_empty() {
                held.push(row);
            }
        }
    }
    out
}

/// `decl`'s `read` line: `one` and `two`, the two runs' answers, against `live`,
/// the rows the first run pushed.
fn judge(
    m: &Manifest,
    decl: &ProductDecl,
    live: &[Value],
    one: &Result<Value, Refusal>,
    two: &Result<Value, Refusal>,
) -> String {
    let product = format!("{}.{}", m.id, decl.name);
    let bad = |why: String, fix: &str| fail("read", &format!("{product}: {why}"), fix);
    let refused = |r: &Refusal, which: &str| {
        bad(
            format!(
                "{which} read was refused {} {}: {}",
                r.status, r.error, r.reason
            ),
            "answer history over [from, to) from the gets check answers from the fixtures",
        )
    };
    let one = match one {
        Ok(one) => one,
        Err(r) => return refused(r, "its"),
    };
    let Some(rows) = one["rows"].as_array() else {
        return bad(
            "its read answered no `rows` list".into(),
            "return the rows of [from, to)",
        );
    };
    for (i, row) in rows.iter().enumerate() {
        if let Err((why, fix)) = fits(decl, row) {
            return bad(format!("row {i} {why}"), fix);
        }
    }
    match two {
        Err(r) => return refused(r, "a second run's"),
        Ok(two) if serde_json::to_string(two).ok() != serde_json::to_string(one).ok() => {
            return bad(
                "a second run's read answered other bytes".into(),
                "compute each row from its batches alone: no clock, no randomness, nothing kept across runs",
            );
        }
        Ok(_) => {}
    }
    // The kernel keeps every row of an unshaped or `marks` product, and of any
    // other the first an instant, live and history alike.
    let single = decl.shape.is_some_and(|s| s != Shape::Marks);
    let pushed = by_instant(decl, live, single);
    let cell = |row: &Value, c: &str| row.get(c).cloned().unwrap_or(Value::Null);
    let mut equal = 0;
    for (at, read) in by_instant(decl, rows, single) {
        let Some(pushed) = pushed.get(&at) else {
            continue;
        };
        if single {
            let (row, pushed) = (read[0], pushed[0]);
            if let Some(c) =
                (decl.columns.iter()).find(|c| cell(row, &c.name) != cell(pushed, &c.name))
            {
                return bad(
                    format!(
                        "at {at} column `{}` reads {}, live pushed {}",
                        c.name,
                        cell(row, &c.name),
                        cell(pushed, &c.name)
                    ),
                    "compute history's row at an instant from what live had at that instant",
                );
            }
        } else {
            let sorted = |rows: &[&Value]| {
                let mut keys: Vec<String> = (rows.iter())
                    .map(|row| {
                        let cells: Vec<Value> =
                            decl.columns.iter().map(|c| cell(row, &c.name)).collect();
                        Value::Array(cells).to_string()
                    })
                    .collect();
                keys.sort();
                keys
            };
            if sorted(&read) != sorted(pushed) {
                return bad(
                    format!(
                        "at {at} its {} rows are not the {} live pushed",
                        read.len(),
                        pushed.len()
                    ),
                    "answer history at an instant with the events live pushed there",
                );
            }
        }
        equal += read.len();
    }
    if equal == 0 {
        return bad(
            format!(
                "none of its {} rows falls at an instant live pushed",
                rows.len()
            ),
            "answer history at the instants live pushes",
        );
    }
    format!(
        "PASS read: {product}: {} rows, {equal} equal to live",
        rows.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOY: &str = r#"
id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["toy"]

[grants]
reads = ["chains"]

[[sources]]
id = "toy"
reads = [
  { class = "index", product = "toy.levels", span = "history" },
  { class = "index", product = "toy.levels", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "A toy."
shape = "values"
columns = [
  { name = "ts_utc", type = "int" },
  { name = "spot", type = "decimal", unit = "price" },
  { name = "net", type = "float" },
]

[[ui.layers]]
id = "toy.walls"
label = "Walls"
product = "toy.levels"
renderer = "taji.levels"
"#;

    fn toy(store: bool) -> Manifest {
        let text = if store {
            TOY.replace("shape = \"values\"", "shape = \"values\"\nstore = true")
        } else {
            TOY.into()
        };
        Manifest::try_parse(&text).unwrap()
    }

    fn row(ts: i64, net: f64) -> Value {
        json!({ "ts_utc": ts, "spot": "6000.5", "net": net })
    }

    fn rows(rows: &[Value]) -> Result<Value, Refusal> {
        Ok(json!({ "rows": rows }))
    }

    fn judged(m: &Manifest, live: &[Value], one: &[Value], two: &[Value]) -> String {
        judge(m, &m.products[0], live, &rows(one), &rows(two))
    }

    /// The kernel keeps the first row at an instant, of history and of live
    /// alike, but every row of a `marks` product.
    #[test]
    fn plugin_check_read_holds_a_products_history_to_live_and_to_a_second_run() {
        let (plain, stored) = (toy(false), toy(true));
        let marks = (TOY.split("[[ui.layers]]").next().unwrap())
            .replace("shape = \"values\"", "shape = \"marks\"")
            .replace(
                "\"spot\", type = \"decimal\", unit = \"price\"",
                "\"price\", type = \"decimal\"",
            )
            .replace("\"net\", type = \"float\"", "\"size\", type = \"float\"");
        let marks = Manifest::try_parse(&marks).unwrap();
        let mark = |ts: i64, size: f64| json!({ "ts_utc": ts, "price": "6000.5", "size": size });
        let marked = [mark(100, 1.0), mark(100, 1.0), mark(100, 2.0)];
        let apart = "FAIL read: toy.levels: none of its 1 rows falls at an instant live pushed — answer history at the instants live pushes";
        // `again`, the second run's rows, where they are not the first's.
        for (case, m, live, read, again, line) in [
            (
                "live's rows and one before them",
                &plain,
                vec![row(100, 1.0), row(160, 2.0)],
                vec![row(40, 0.5), row(100, 1.0), row(160, 2.0)],
                None,
                "PASS read: toy.levels: 3 rows, 2 equal to live",
            ),
            (
                "a row off live",
                &stored,
                vec![row(100, 1.0), row(160, 2.0)],
                vec![row(100, 1.0), row(160, 2.5)],
                None,
                "FAIL read: toy.levels: at 160 column `net` reads 2.5, live pushed 2.0 — compute history's row at an instant from what live had at that instant",
            ),
            (
                "a second run that differs",
                &stored,
                vec![row(100, 1.0)],
                vec![row(100, 1.0)],
                Some(vec![row(100, 1.0000001)]),
                "FAIL read: toy.levels: a second run's read answered other bytes — compute each row from its batches alone: no clock, no randomness, nothing kept across runs",
            ),
            (
                "no instant shared with live",
                &plain,
                vec![row(100, 1.0)],
                vec![row(40, 0.5)],
                None,
                apart,
            ),
            (
                "no instant shared, of a stored product",
                &stored,
                vec![row(100, 1.0)],
                vec![row(40, 0.5)],
                None,
                apart,
            ),
            (
                "an instant's marks in another order",
                &marks,
                marked.to_vec(),
                vec![mark(100, 2.0), mark(100, 1.0), mark(100, 1.0)],
                None,
                "PASS read: toy.levels: 3 rows, 3 equal to live",
            ),
            (
                "a mark missing at an instant",
                &marks,
                marked.to_vec(),
                vec![mark(100, 1.0), mark(100, 2.0)],
                None,
                "FAIL read: toy.levels: at 100 its 2 rows are not the 3 live pushed — answer history at an instant with the events live pushed there",
            ),
            (
                "history's first row at an instant is the one kept",
                &stored,
                vec![row(100, 1.0)],
                vec![row(100, 1.0), row(100, 9.0)],
                None,
                "PASS read: toy.levels: 2 rows, 1 equal to live",
            ),
            (
                "live's first row at an instant is the one kept",
                &stored,
                vec![row(100, 1.0), row(100, 2.0)],
                vec![row(100, 1.0)],
                None,
                "PASS read: toy.levels: 1 rows, 1 equal to live",
            ),
        ] {
            let again = again.as_ref().unwrap_or(&read);
            assert_eq!(judged(m, &live, &read, again), line, "{case}");
        }
    }
}
