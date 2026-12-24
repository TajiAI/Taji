//! `expected`: runs each `expected/<case>/` against the plugin with no network,
//! feeding a source its recorded `bodies/` on `ReadAsk` and a backend its own
//! `fixtures/<product>.jsonl` (never replaced by the kernel's bars).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;
use taji_host::Runtime;
use taji_plugin::Manifest;

use crate::expected::{PluginCase, compare_plugin, load_plugin_dir, validate_plugin_against};

use super::{Fixtures, With, fail, fits, parse, read};

/// Refuses `expected/` on a window-only pane with no `[process]`.
pub(super) fn pane_only(dir: &Path, say: &mut dyn FnMut(String)) {
    if dir.join("expected").exists() {
        say(fail(
            "expected",
            "a pane computes nothing",
            "put the case on its backend",
        ));
    }
}

/// Runs every case under `<dir>/expected/`; says nothing when absent or empty.
pub(super) async fn step(
    dir: &Path,
    m: &Manifest,
    with: &With,
    python: &Result<Runtime, String>,
    say: &mut dyn FnMut(String),
) {
    let cases = match load_plugin_dir(dir) {
        Ok(cases) if cases.is_empty() => return,
        Ok(cases) => cases,
        Err(why) => {
            say(fail(
                "expected",
                &why,
                "fix the files under expected/<case>/",
            ));
            return;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;
    for case in &cases {
        match run_case(dir, m, case, with, python).await {
            Ok(()) => passed += 1,
            Err((why, fix)) => {
                failed += 1;
                say(fail("expected", &why, fix));
            }
        }
    }
    if failed == 0 && passed > 0 {
        let noun = if passed == 1 { "case" } else { "cases" };
        say(format!("PASS expected: {passed} {noun}"));
    }
}

async fn run_case(
    dir: &Path,
    m: &Manifest,
    case: &PluginCase,
    with: &With,
    python: &Result<Runtime, String>,
) -> Result<(), (String, &'static str)> {
    let name = &case.name;
    let answer = &case.answer;
    let Some(decl) = m.products.iter().find(|p| p.name == answer.product) else {
        return Err((
            format!("{name}: unknown product `{}`", answer.product),
            "name one of the manifest's [[products]]",
        ));
    };
    validate_plugin_against(answer, decl).map_err(|why| {
        (
            format!("{name}: {why}"),
            "match expected/<case>/answer.json to the product's declared columns and words",
        )
    })?;

    let full_product = format!("{}.{}", m.id, decl.name);
    let (source_id, class, asked) = resolve_source(m, name, &full_product, answer)?;

    let mut fixture_map = BTreeMap::new();
    for (product, text) in &case.fixtures {
        if !m.reads(product) {
            return Err((
                format!(
                    "{name}: fixtures/{product}.jsonl: `{product}` is not a product taji-plugin.toml reads"
                ),
                "name it after a product of [grants] reads, or delete it",
            ));
        }
        let parsed = parse(product, text).map_err(|why| {
            (
                format!("{name}: fixtures/{product}.jsonl {why}"),
                "write fixtures/<product>.jsonl as check's fixture: line 1 {\"item\"}, then ascending batches",
            )
        })?;
        fixture_map.insert(product.clone(), parsed);
    }
    // The kernel's own bars never replace a case's fixtures.
    let case_fixtures = Fixtures(fixture_map);

    let mut ask = json!({
        "source": source_id,
        "product": full_product,
        "class": class,
        "asked": asked,
        "from": answer.from,
        "to": answer.to,
        "limit": null,
        "words": answer.words,
    });
    if !case.bodies.is_empty() {
        ask["bodies"] = json!(case.bodies);
    }

    let run_name = format!("expected-{name}");
    let answers = read::answers(dir, m, &case_fixtures, &[&ask], &run_name, with, python)
        .await
        .map_err(|why| {
            (
                format!("{name}: got {why} ({}: {})", answer.by.label(), answer.said),
                answer.by.fix(),
            )
        })?;
    let Some(result) = answers.into_iter().next() else {
        return Err((
            format!(
                "{name}: got no answer ({}: {})",
                answer.by.label(),
                answer.said
            ),
            answer.by.fix(),
        ));
    };

    let body = match result {
        Ok(val) => val,
        Err(r) => {
            return Err((
                format!(
                    "{name}: got {} {}: {} ({}: {})",
                    r.status,
                    r.error,
                    r.reason,
                    answer.by.label(),
                    answer.said
                ),
                answer.by.fix(),
            ));
        }
    };
    let Some(rows) = body["rows"].as_array() else {
        return Err((
            format!(
                "{name}: read answered no `rows` list ({}: {})",
                answer.by.label(),
                answer.said
            ),
            answer.by.fix(),
        ));
    };
    for (i, row) in rows.iter().enumerate() {
        fits(decl, row).map_err(|(why, fix)| (format!("{name}: row {i} {why}"), fix))?;
    }
    compare_plugin(name, answer, decl, rows).map_err(|why| (why, answer.by.fix()))
}

fn resolve_source<'a>(
    m: &'a Manifest,
    case: &str,
    full_product: &str,
    answer: &crate::expected::PluginAnswer,
) -> Result<(&'a str, &'a str, Option<String>), (String, &'static str)> {
    let history_reads = m.sources.iter().flat_map(|s| {
        s.reads
            .iter()
            .flatten()
            .filter(|r| r.span == "history" && r.product == full_product)
            .map(move |r| (s.id.as_str(), r.class.as_str()))
    });
    match &answer.symbol {
        Some(subject) => {
            let Some(class) = subject.class().map(|c| c.wire()) else {
                return Err((
                    format!("{case}: symbol `{subject}` has no instrument class"),
                    "name an instrument item such as equity:TOY",
                ));
            };
            let Some((source_id, matched_class)) = history_reads.clone().find(|&(_, c)| c == class)
            else {
                return Err((
                    format!("{case}: `{full_product}` has no history source for class `{class}`"),
                    "add a matching history read to [[sources]] or change the case's symbol",
                ));
            };
            Ok((source_id, matched_class, Some(subject.key())))
        }
        None => {
            let Some((source_id, class)) = history_reads.clone().next() else {
                return Err((
                    format!("{case}: `{full_product}` has no history source"),
                    "add a history read to [[sources]] for this product",
                ));
            };
            Ok((source_id, class, None))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;
    use taji_host::Kind;

    use super::super::{Upto, With, report};

    const SOURCE_TOML: &str = r#"
id = "shorts"
name = "Short interest"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.ts"]

[process.bun]

[grants.net]
hosts = ["api.example.com"]

[[sources]]
id = "shorts"
reads = [{ class = "equity", product = "shorts.interest", span = "history" }]

[[products]]
name = "interest"
description = "Synthetic short interest."
shape = "values"
columns = [
  { name = "ts_utc", type = "int" },
  { name = "short_interest", type = "int" },
]
"#;

    const SOURCE_SCRIPT: &str = r#"
import { plugin } from "@taji/process";

const p = plugin();

p.read("shorts.interest", async (ask) => {
  const csv = ask.bodies?.["short_interest.csv"];
  if (csv === undefined) {
    const res = await fetch("https://api.example.com/short_interest");
    return [{ ts_utc: 1769731200, short_interest: res.status }];
  }
  const lines = csv.trim().split("\n").slice(1);
  const rows = lines.map((line) => {
    const [date, val] = line.split(",");
    return { ts_utc: Math.floor(Date.parse(`${date}T00:00:00Z`) / 1000), short_interest: Number(val) };
  });
  const from = ask.from ?? 0;
  const to = ask.to ?? Number.MAX_SAFE_INTEGER;
  return rows.filter((r) => r.ts_utc >= from && r.ts_utc < to);
});

p.run();
"#;

    /// One that ignores `bodies` and asks its vendor.
    const FETCHES: &str = r#"
import { plugin } from "@taji/process";
const p = plugin();
p.read("shorts.interest", async () => {
  const res = await fetch("https://api.example.com/short_interest");
  return [{ ts_utc: 1769731200, short_interest: res.status }];
});
p.run();
"#;

    const BACKEND_TOML: &str = r#"
id = "be"
name = "Backend"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.ts"]

[process.bun]

[grants]
reads = ["bars"]

[[sources]]
id = "be"
reads = [
  { class = "equity", product = "be.close_x2", span = "history" },
  { class = "equity", product = "be.close_x2", span = "live", delay_s = 0 },
]

[[products]]
name = "close_x2"
description = "Twice each bar's close."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "val", type = "float" },
]
"#;

    const BACKEND_SCRIPT: &str = r#"
import { plugin } from "@taji/process";

const p = plugin();

async function bars(item: string, upto?: number) {
  const seen = new Map<number, number>();
  let at = upto === undefined ? "" : `&at=${upto}`;
  for (;;) {
    const batch = await p.get("bars", `symbols=${item}&timeframe=15m&from=0${at}`, { rows: true });
    if (batch.rows.length === 0) break;
    let oldest = Number.MAX_SAFE_INTEGER;
    for (const r of batch.rows) {
      const ts = Math.floor(Number(r.start_dt) / 1_000_000);
      const know = Math.floor(Number(r.knowable) / 1_000_000);
      if (!seen.has(ts)) seen.set(ts, Number(r.close) * 2);
      if (know < oldest) oldest = know;
    }
    if (oldest === Number.MAX_SAFE_INTEGER) break;
    at = `&at=${oldest - 1}`;
  }
  return [...seen.entries()].sort((a, b) => a[0] - b[0]).map(([ts_utc, val]) => ({ ts_utc, val }));
}

p.stream(async (sub) => {
  const rows = await bars(`${sub.class}:${sub.asked}`);
  for (let i = 0; i < rows.length; i += 128) p.push(sub.sub, rows.slice(i, i + 128));
  p.end(sub.sub, 503, "done");
});

p.read("be.close_x2", async (ask) => {
  const rows = await bars(`${ask.class}:${ask.asked}`, ask.to === null ? undefined : ask.to);
  const from = ask.from ?? 0;
  const to = ask.to ?? Number.MAX_SAFE_INTEGER;
  return rows.filter((r) => r.ts_utc >= from && r.ts_utc < to);
});

p.run();
"#;

    fn write_case(
        dir: &Path,
        name: &str,
        answer: serde_json::Value,
        bodies: &[(&str, &str)],
        fixtures: &[(&str, &str)],
    ) {
        let base = dir.join("expected").join(name);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(
            base.join("answer.json"),
            serde_json::to_string_pretty(&answer).unwrap(),
        )
        .unwrap();
        if !bodies.is_empty() {
            std::fs::create_dir_all(base.join("bodies")).unwrap();
            for (rel, text) in bodies {
                std::fs::write(base.join("bodies").join(rel), text).unwrap();
            }
        }
        if !fixtures.is_empty() {
            std::fs::create_dir_all(base.join("fixtures")).unwrap();
            for (prod, text) in fixtures {
                std::fs::write(base.join("fixtures").join(format!("{prod}.jsonl")), text).unwrap();
            }
        }
    }

    fn source_with(upto: Upto) -> With {
        With {
            fixtures: None,
            strict: true,
            upto,
            kind: Kind::Written { version: 0 },
            out: None,
            state: None,
        }
    }

    #[test]
    fn pane_without_process_refuses_expected_directory() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("taji-plugin.toml"),
            r#"
id = "view"
name = "View"
version = "0.1.0"
taji = ">=0.4, <0.5"

[[ui.panes]]
kind = "view.main"
label = "View"
description = "Synthetic pane."
"#,
        )
        .unwrap();
        write_case(
            tmp.path(),
            "bad",
            json!({
                "product": "none",
                "by": "hand",
                "said": "not valid on pane",
                "rows": [{"ts_utc": 1_769_731_200}]
            }),
            &[],
            &[],
        );
        let said = report(tmp.path(), &source_with(Upto::Read)).printed();
        assert!(
            said.iter().any(
                |l| l == "FAIL expected: a pane computes nothing — put the case on its backend"
            ),
            "{said:?}"
        );
    }

    /// A source is fed its case's bodies and a backend its fixtures, with no
    /// network, and a case that misses says what it wanted, what it got and on
    /// whose word.
    #[cfg(not(windows))]
    #[test]
    fn heavy_a_case_is_answered_from_its_own_files_and_a_miss_says_what_it_got() {
        const PASSED: (&str, &str) = ("PASS expected: 1 case", "");
        const TRADER: &str = "(the trader said so: 1,500 short on 30 January) — correct the code; change this answer only on the trader's word";
        let short = |by: &str, said: &str, at: i64| {
            json!({
                "product": "interest",
                "symbol": "equity:TOY",
                "words": {},
                "from": 1_768_435_200,
                "to": 1_769_904_000,
                "by": by,
                "said": said,
                "rows": [{"ts_utc": at, "short_interest": 1500}]
            })
        };
        let trader = short("trader", "1,500 short on 30 January", 1_769_731_200);
        let prints = "settlement_date,short_interest\n2026-01-15,1200\n2026-01-30,1500\n";
        let doubled = SOURCE_SCRIPT.replace("Number(val)", "Number(val) * 2");
        // Distinct synthetic bars whose close (777) does not exist in the kernel's bars.
        let bars_jsonl = concat!(
            "{\"item\":\"equity:TOY\"}\n",
            "{\"knowable_utc\":1767624300,\"rows\":[",
            "{\"start_dt\":1767623400000000,\"knowable\":1767624300000000,\"open\":\"777\",\"high\":\"777\",\"low\":\"777\",\"close\":\"777\",\"volume\":\"100\"}",
            "]}\n"
        );
        for (case, toml, script, upto, name, answer, body, fixture, (begins, ends)) in [
            (
                "a source's bodies",
                SOURCE_TOML,
                SOURCE_SCRIPT,
                Upto::Hello,
                "two-prints",
                &trader,
                Some(prints),
                None,
                PASSED,
            ),
            (
                "a fetch in their place, which reaches no network",
                SOURCE_TOML,
                FETCHES,
                Upto::Hello,
                "two-prints",
                &trader,
                Some("settlement_date,short_interest\n2026-01-30,1500\n"),
                None,
                ("FAIL expected: two-prints: got ", TRADER),
            ),
            (
                "another figure",
                SOURCE_TOML,
                &doubled,
                Upto::Hello,
                "two-prints",
                &trader,
                Some(prints),
                None,
                (
                    "FAIL expected: two-prints: `short_interest` at 2026-01-30 expected 1500, got 3000 ",
                    TRADER,
                ),
            ),
            (
                "no row of the day",
                SOURCE_TOML,
                SOURCE_SCRIPT,
                Upto::Hello,
                "missing-date",
                &short("hand", "row should be present", 1_769_817_600),
                Some("settlement_date,short_interest\n2026-01-15,1200\n"),
                None,
                (
                    "FAIL expected: missing-date: `short_interest` at 2026-01-31 expected 1500, got no row ",
                    "(worked by hand: row should be present) — work it again by hand, then correct the code or the answer",
                ),
            ),
            (
                "a backend's bars",
                BACKEND_TOML,
                BACKEND_SCRIPT,
                Upto::Read,
                "own-bars",
                &json!({
                    "product": "close_x2",
                    "symbol": "equity:TOY",
                    "words": {},
                    "from": 1_767_620_000,
                    "to": 1_767_630_000,
                    "by": "hand",
                    "said": "777 * 2 = 1554",
                    "rows": [{"ts_utc": 1_767_623_400, "val": 1554}]
                }),
                None,
                Some(bars_jsonl),
                PASSED,
            ),
        ] {
            eprintln!("case: {case}");
            let tmp = tempfile::tempdir().unwrap();
            std::fs::write(tmp.path().join("taji-plugin.toml"), toml).unwrap();
            std::fs::write(tmp.path().join("main.ts"), script).unwrap();
            write_case(
                tmp.path(),
                name,
                answer.clone(),
                body.map(|text| ("short_interest.csv", text)).as_slice(),
                fixture.map(|text| ("bars", text)).as_slice(),
            );
            let mut with = source_with(upto);
            if upto == Upto::Read {
                let m = crate::plugin_check::manifest(tmp.path(), with.kind).unwrap();
                with.fixtures = Some(crate::plugin_check::with(tmp.path(), &m).unwrap());
            }
            let rep = report(tmp.path(), &with);
            let said = rep.printed();
            let fails = usize::from(begins.starts_with("FAIL"));
            assert_eq!(rep.fails(), fails, "{case}: {said:?}");
            let told = |l: &String| match l.strip_prefix(begins) {
                Some(rest) if ends.is_empty() => rest.is_empty(),
                rest => rest.is_some_and(|rest| rest.ends_with(ends)),
            };
            assert!(said.iter().any(told), "{case}: {said:?}");
        }
    }
}
