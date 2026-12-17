//! Contract 2's data purchase on `taji-gex` (`plugins/taji-gex`, built here
//! and laid under `TAJI_PLUGINS`) on the headless kernel, `metered-chains`
//! preferred for option chains: a backfill inside its open call quotes a chain
//! day on that metered stand-in, is refused at the plugin's budget of $0 naming
//! it, buys nothing, and reads back by `scan` the day the store holds;
//! `plugins/budget` is 403 `hand` to `wire-token`. Under a budget written as
//! Taji's window would set it, the backfill's first buy is paid and lands no
//! chain of its day, so it stops with no day bought: `POST /fetch` drops a
//! chain's `from` and `at`, and `metered-chains` stamps its chain at now
//! whatever span it is asked. Not here: a backfill whose bought days `scan`
//! reads.

use std::process::Command;

use serde_json::{Value, json};

use super::*;

/// 2026-12-01 00:00 New York, a Tuesday of [`CLOCK`]'s week: the backfill
/// lacks the 1st to the 3rd, before the 4th the store holds.
const FROM: i64 = 1_796_101_200;

/// `plugins/taji-gex` built (`cargo build --locked` in its directory, its own
/// workspace) and laid in `dir/taji-gex`: its manifest, skill files,
/// indicators, layers and program.
fn gex(dir: &Path) {
    let code = Path::new(env!("TAJI_CHECKOUT")).join("plugins/taji-gex");
    let built = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(&code)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let program = (String::from_utf8_lossy(&built.stdout).lines())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["reason"] == "compiler-artifact" && line["target"]["name"] == "taji-gex")
        .and_then(|line| line["executable"].as_str().map(PathBuf::from))
        .expect("taji-gex's program among the artifacts");
    let laid = dir.join("taji-gex");
    std::fs::create_dir_all(&laid).unwrap();
    for name in [
        "taji-plugin.toml",
        "SKILL.md",
        "levels.md",
        "indicators",
        "ui",
    ] {
        taji::paths::copy_tree(&code.join(name), &laid.join(name)).unwrap();
    }
    taji::paths::copy_tree(&program, &laid.join(program.file_name().unwrap())).unwrap();
}

/// `desk`'s `taji-gex/levels`.
fn levels(kernel: &Kernel, desk: &str) -> Value {
    let (code, levels) = kernel.json("GET", &format!("/read/desk/{desk}/taji-gex/levels"), "");
    assert_eq!(code, 200, "{levels}");
    levels
}

/// Each held chain's provider and symbol.
fn held(kernel: &Kernel) -> Vec<(Value, Value)> {
    let (code, held) = kernel.json("GET", "/held?product=chains", "");
    assert_eq!(code, 200, "{held}");
    (held.as_array().unwrap().iter())
        .map(|row| (row["provider"].clone(), row["symbol"].clone()))
        .collect()
}

/// taji-gex's row's data budget and spend.
fn budget_and_spend(kernel: &Kernel) -> (Value, Value) {
    let (code, rows) = kernel.json("GET", "/read/plugins", "");
    assert_eq!(code, 200, "{rows}");
    let row = (rows.as_array().unwrap().iter())
        .find(|row| row["id"] == "taji-gex")
        .unwrap();
    (row["data_budget"].clone(), row["spent_usd"].clone())
}

/// `desk`'s backfill from [`FROM`], answered 202, then its outcome once it ends.
fn backfill(kernel: &Kernel, desk: &str) -> Value {
    let backfill = json!({ "symbol": "equity:FAKE", "from": FROM }).to_string();
    let route = format!("/verb/desk/{desk}/taji-gex/backfill");
    let before = levels(kernel, desk)["backfill"].clone();
    let (code, said) = kernel.json("POST", &route, &backfill);
    assert_eq!(code, 202, "{said}");
    taji_types::testing::until("the backfill ended", || {
        let now = &levels(kernel, desk)["backfill"];
        *now != before && !now["refused"].is_null()
    });
    levels(kernel, desk)["backfill"].clone()
}

/// A backfill of FAKE's chain days on a desk whose store holds 2026-12-04
/// quotes 2026-12-01 on `metered-chains` at $1.50, which taji-gex's budget of
/// $0 refuses, naming it, the device's $10 well above; nothing is bought or
/// spent, and the held day is read back by `scan`; asked by the window's page it
/// is 403 `scope` at the door. Under a budget of $5 its
/// first buy is paid, Taji then holds no chain of 2026-12-01, and no day is
/// reported bought.
#[test]
fn heavy_a_backfill_past_a_zero_budget_buys_nothing_and_scans_the_held_day() {
    let root = tempfile::tempdir().unwrap();
    let plugins = root.path().join("plugins");
    gex(&plugins);
    // A page bundle of its own, so `ui/open` mints a page in a tree that never built `ui/`.
    let ui = root.path().join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<!doctype html>").unwrap();
    let mut kernel = boot_with(root, |command| {
        command.env("TAJI_PLUGINS", &plugins);
        command.env("TAJI_UI_DIR", &ui);
        // A Windows runner has no isolation to start a process plugin in.
        #[cfg(windows)]
        command.env("TAJI_UNSANDBOXED", "1");
    });
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let desk = desks[0]["id"].as_str().unwrap().to_string();

    let fake = ("fake".into(), "equity:FAKE".into());
    let (code, _) = (kernel.ask("GET", "/get/chains?symbols=equity:FAKE&provider=fake", ""))
        .expect("get/chains answers");
    assert_eq!(code, 200);
    taji_types::testing::until("FAKE's chain held", || held(&kernel) == [fake.clone()]);
    let watch = format!("desk/{desk}/taji-gex/watch");
    for (verb, body) in [
        ("link/data/budget", json!({ "data_budget": "10" })),
        (
            "link/prefer",
            json!({ "kind": "data", "class": "option", "value": ["metered-chains"] }),
        ),
        (watch.as_str(), json!({ "symbols": ["equity:FAKE"] })),
    ] {
        let (code, said) = kernel.json("POST", &format!("/verb/{verb}"), &body.to_string());
        assert_eq!(code, 200, "{verb}: {said}");
    }
    let budget = json!({ "id": "taji-gex", "data_budget": "5" }).to_string();
    let (code, said) = kernel.json("POST", "/verb/plugins/budget", &budget);
    assert_eq!((code, &said["error"]), (403, &json!("hand")), "{said}");

    // The window's page, a plugin's own pane among its callers, starts no backfill.
    let page = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/open", "{}").1,
    ));
    let (code, said) = kernel.rest_holding(&page, |kernel| {
        let backfill = json!({ "symbol": "equity:FAKE", "from": FROM }).to_string();
        let route = format!("/verb/desk/{desk}/taji-gex/backfill");
        kernel.json("POST", &route, &backfill)
    });
    assert_eq!((code, &said["error"]), (403, &json!("scope")), "{said}");

    let outcome = &backfill(&kernel, &desk);
    assert_eq!(
        outcome["refused"],
        json!({ "status": 402, "error": "budget", "reason":
            "the data budget of taji-gex refuses $1.5, $0 spent of $0; raise it in Taji's window: Plugins" }),
        "{outcome}"
    );
    assert_eq!(
        (&outcome["held"], &outcome["bought"]),
        (&json!(["2026-12-04"]), &json!([])),
        "{outcome}"
    );
    let days = outcome["days"].as_array().unwrap();
    assert_eq!(
        (days.iter())
            .map(|day| (&day["date"], &day["spot"]))
            .collect::<Vec<_>>(),
        [(&json!("2026-12-04"), &json!("101.15"))],
        "{outcome}"
    );

    assert_eq!(budget_and_spend(&kernel), (json!("0"), json!("0")));

    let state = kernel.root.path().join("state");
    taji::plugin::budget::set(&state, "taji-gex", Decimal::from(5)).unwrap();
    let outcome = &backfill(&kernel, &desk);
    assert_eq!(
        (&outcome["refused"]["status"], &outcome["refused"]["error"]),
        (&json!(502), &json!("not_landed")),
        "{outcome}"
    );
    assert_eq!(
        (&outcome["quote_usd"], &outcome["bought"]),
        (&json!("4.5"), &json!([])),
        "{outcome}"
    );
    assert_eq!(budget_and_spend(&kernel), (json!("5"), json!("1.5")));
    assert_eq!(held(&kernel), [fake]);
}

/// Constraint A3: the agent's read of a process plugin's node names that
/// plugin on the approval of its next order, and on no later one.
#[test]
fn heavy_an_agents_read_of_a_process_plugins_node_names_it_on_its_next_order() {
    let root = tempfile::tempdir().unwrap();
    let plugins = root.path().join("plugins");
    gex(&plugins);
    let mut kernel = boot_with(root, |command| {
        command.env("TAJI_PLUGINS", &plugins);
        // A Windows runner has no isolation to start a process plugin in.
        #[cfg(windows)]
        command.env("TAJI_UNSANDBOXED", "1");
    });
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let desk = desks[0]["id"].as_str().unwrap().to_string();
    super::generative::approvals_on(&kernel);
    let agent = kernel.rest_agent_token();

    levels(&kernel, &desk);
    let unread = super::generative::place_and_decline(&mut kernel, &agent);
    assert_eq!(unread["origin"], json!([]), "{unread}");

    kernel.rest_holding(&agent, |kernel| levels(kernel, &desk));
    let read_first = super::generative::place_and_decline(&mut kernel, &agent);
    assert_eq!(
        read_first["origin"],
        json!([{
            "origin": "plugin",
            "name": "taji-gex",
            "badge": null,
            "lead": "Read taji-gex: ",
            "said": "Read taji-gex: computed by taji-gex, not a Taji study",
            "reach": null,
        }]),
        "{read_first}"
    );
    let next = super::generative::place_and_decline(&mut kernel, &agent);
    assert_eq!(next["origin"], json!([]), "{next}");
}
