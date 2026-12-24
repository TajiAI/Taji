//! The generative gate's rows (`scripts/generative_gate.sh m1` to `m9`, `m14`, `m18`):
//! each question answered over the wire with no agent, on the planted drift,
//! gap, breakouts, fundamentals and volatility `fake` serves ([`drift`]),
//! each by its shipped playbook; a table cancelled mid-read; the planted
//! levels M4's Index day trade reads, `fake.levels`; M4's alerts on a
//! product's column and a stored table's value, watchlist columns, a
//! built-in's badge and the origin of what the agent read; a playbook saved
//! on the desk, read back and run; the catalog; desks built from a recipe
//! or a playbook, planned dry, and timed; and M6's written indicators,
//! compiled, refused, held to an expected answer and faulting alone, a
//! stored TypeScript one and a plugin's script; and M7's plugins the agent
//! writes, in Python and in TypeScript: seated and serving on the packages
//! they declare, refused at their line, faulting at it, tested by a study,
//! and named on the next order's approval; sources reaching a stand-in
//! vendor ([`super::vendor`]) through their proxy and their key's relay,
//! held to an expected answer off a recorded body, refused what written
//! code may not have, and their rows on the times they state; M8's pane
//! over a written product faulting on a throw and live again on the version
//! before; and M9's written pane, seated, refused at its line, served
//! through the frame runtime, and its fault read in health at its source
//! line; and M14's: every shipped playbook run on its planted case, the
//! kernel's `x-taji-untrusted` stamp, and the recorder's bytes; and M18's
//! table kept `pre_open`, computed again at 09:00 New York, and the tape a
//! kernel keeps with no window open, read back off the store.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use arrow::array::{AsArray, Float64Array};
use arrow::datatypes::Int64Type;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

use super::indicators::{bind, indicators, quit, served};
use super::vendor::Vendor;
use super::*;

#[path = "../../examples/headless/drift.rs"]
pub(super) mod drift;

pub const COVERS: &[(&str, fn())] = &[
    ("/read/playbooks", is_this_real),
    ("desk/{desk}/playbooks/{playbook}/run", is_this_real),
    ("desk/{desk}/studies/run", look_ahead),
    ("desk/{desk}/instruments/compare", compare_instruments),
    ("/read/desk/{desk}/studies", look_ahead),
    ("/read/desk/{desk}/badge", look_ahead),
    ("desk/{desk}/tables/{table}/cancel", table_cancel),
    ("desk/{desk}/playbooks/write", saved_playbooks),
    ("desk/{desk}/playbooks/{playbook}/seat", saved_playbooks),
    ("/read/desk/{desk}/playbooks", saved_playbooks),
    ("/read/desk/{desk}/recipe", desk),
    ("clock/start", product_alert),
    ("ui/pane_fault", pane_fault),
];

fn first_desk(kernel: &Kernel) -> String {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    desks[0]["id"].as_str().unwrap().to_string()
}

/// Every planted symbol, `equity:FAKE00` on.
fn symbols() -> Vec<String> {
    (0..drift::SYMBOLS)
        .map(|k| format!("equity:{}", drift::symbol(k)))
        .collect()
}

/// `answer`'s last study's id: a run's, or the study `answer` is.
fn study_of(answer: &Value) -> String {
    answer["studies"]
        .as_array()
        .and_then(|s| s.last())
        .unwrap_or(answer)["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"))
        .to_string()
}

/// `answer`'s last study, followed until it ends: its card.
fn ended(kernel: &Kernel, desk: &str, answer: &Value) -> Value {
    let id = study_of(answer);
    let study = kernel.settled(&format!("study {id} ended"), || {
        let (code, study) = kernel.json("GET", &format!("/read/desk/{desk}/studies/{id}"), "");
        assert_eq!(code, 200, "{study}");
        (study["state"] != "running").then_some(study)
    });
    assert_eq!(study["state"], "done", "{study}");
    study["card"].clone()
}

/// The shipped playbook `id` run with `params`: its card.
fn playbook(kernel: &Kernel, desk: &str, id: &str, params: Value) -> Value {
    run(kernel, desk, id, params).1
}

/// The shipped playbook `id` run with `params`: its answer, and its card
/// once its last study ends.
fn run(kernel: &Kernel, desk: &str, id: &str, params: Value) -> (Value, Value) {
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/{id}/run"),
        &json!({"params": params}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let card = ended(kernel, desk, &ran);
    (ran, card)
}

/// [`drift::SLOW`]'s bars reads answered from here on.
fn release(kernel: &Kernel) {
    std::fs::write(kernel.root.path().join(drift::RELEASE), "").unwrap();
}

/// Today in New York, `YYYY-MM-DD`: a report date the fake's chain has an
/// expiry after.
fn today() -> String {
    let now = taji_types::clock::now();
    now.in_tz("America/New_York").unwrap().date().to_string()
}

/// Rows under the floor: each row's cases.
fn cases(rows: &Value) -> Vec<Vec<Value>> {
    (rows.as_array().unwrap().iter())
        .map(|row| {
            assert_eq!(row["finding"]["state"], "insufficient", "{row}");
            assert!(
                row["verdict"].as_str().unwrap().starts_with("insufficient"),
                "{row}"
            );
            row["finding"]["cases"].as_array().unwrap().clone()
        })
        .collect()
}

/// `is-this-real`'s params: a 3% daily rise of `on[0]`, replayed on each of `on`.
fn rise(on: &[String]) -> Value {
    json!({"when": {
        "trigger": {"symbol": on[0], "when": "moving_up_pct", "value": 3, "bars": 1,
                    "interval": "D", "session": "regular"},
        "symbols": on,
        "timeframe": "D",
    }})
}

/// `is-this-real` on a 3% daily rise replayed on every planted symbol finds
/// the drift after it at both its horizons; a symbol `fake` does not list is
/// a gap naming the providers tried.
#[test]
fn is_this_real() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let (code, index) = kernel.json("GET", "/read/playbooks", "");
    assert_eq!(code, 200, "{index}");
    assert!(
        (index.as_array().unwrap().iter()).any(|p| p["id"] == "is-this-real"),
        "{index}"
    );

    let mut on = symbols();
    on.push("equity:NOFAKE".into());
    let card = playbook(&kernel, &desk, "is-this-real", rise(&on));
    assert_eq!(card["symbols"].as_array().unwrap().len(), drift::SYMBOLS);
    let rows = card["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{card}");
    for row in rows {
        assert_eq!(row["all"]["test"]["verdict"], "more_often", "{row}");
    }
    let gaps = card["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{card}");
    assert_eq!(gaps[0]["symbol"], "equity:NOFAKE", "{card}");
    assert!(
        (gaps[0]["tried"].as_array().unwrap().iter()).any(|t| t["provider"] == "fake"),
        "{}",
        gaps[0]
    );
}

/// `event-reaction`: each economic release is an event on every planted
/// symbol, all entering on one bar, so a release is one period; six read
/// `insufficient` with their cases.
#[test]
fn event_reaction() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let card = playbook(
        &kernel,
        &desk,
        "event-reaction",
        json!({"release": "cpi.mom", "symbols": symbols()}),
    );
    for cases in cases(&card["rows"]) {
        assert_eq!(cases.len(), drift::releases().len(), "{card}");
        for case in &cases {
            assert_eq!(case["events"], drift::SYMBOLS, "{case}");
        }
    }
}

/// `earnings-hold`: the window from the last close before each report, bmo
/// and amc alike, holds that jump, so every period is up; its card leads
/// with each event, so over the floor it lists every reaction and no mean.
#[test]
fn earnings_hold() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let card = playbook(
        &kernel,
        &desk,
        "earnings-hold",
        json!({"symbols": symbols(), "report": today()}),
    );
    let row = &card["rows"][0];
    let all = &row["all"];
    assert_eq!(all["test"]["verdict"], "more_often", "{card}");
    assert!(all["n"].as_u64().unwrap() >= 30, "{card}");
    assert_eq!(all["hits"], all["n"], "{card}");
    assert_eq!(row["finding"]["state"], "each_event", "{row}");
    assert_eq!(
        row["finding"]["cases"]
            .as_array()
            .map(Vec::len)
            .map(|n| n as u64),
        all["n"].as_u64()
    );
    assert!(
        row["finding"].get("mean").is_none() && row["edge"].is_null(),
        "{row}"
    );
}

/// `analogue`'s params: four cycles, each five symbols' jumps in one `group`.
fn analogue_params() -> Value {
    let days = drift::sessions();
    let list: Vec<Value> = (2..6)
        .flat_map(|cycle| {
            (0..5).map(move |k| {
                let jump = drift::jumps(k).nth(cycle).unwrap();
                json!({"symbol": format!("equity:{}", drift::symbol(k)),
                       "at_utc": drift::close_utc(days[jump]), "group": format!("cycle {cycle}")})
            })
        })
        .collect();
    json!({"anchors": {"list": list}, "span": [5, 20]})
}

/// `analogue`: four cycles, each five symbols' jumps in one `group`, read as
/// four periods of five events whose paths all end up.
#[test]
fn analogue() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let card = playbook(&kernel, &desk, "analogue", analogue_params());
    let cases = &cases(&card["rows"])[0];
    assert_eq!(cases.len(), 4, "{card}");
    for case in cases {
        assert_eq!((&case["events"], &case["hit"]), (&json!(5), &json!(true)));
    }
    assert!(card["rows"][0]["paths"].is_object(), "{card}");
    assert!(card["listed"].is_string(), "{card}");
}

/// A sided study's edge is netted of the spread `fake` quotes at each entry
/// (Evidence6): `exceeds` has no side, so its card is before costs.
#[test]
fn card_nets_costs() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let days = drift::sessions();
    let list: Vec<Value> = (days[10..22].iter())
        .map(|&day| {
            json!({"symbol": format!("equity:{}", drift::symbol(0)),
                           "at_utc": drift::open_utc(day)})
        })
        .collect();
    let card = |hit: Value| {
        let spec = json!({"events": {"list": list}, "hit": hit, "horizons": [1],
                          "threshold": 0.001});
        let (code, ran) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/studies/run"),
            &spec.to_string(),
        );
        assert_eq!(code, 200, "{ran}");
        ended(&kernel, &desk, &ran)
    };
    // `fake::QUOTE`'s bid and ask.
    let (bid, ask) = (101.10_f64, 101.20_f64);
    let planted = (ask - bid) / ((bid + ask) / 2.0);

    let up = card(json!("up"));
    let net = &up["rows"][0]["edge"]["net"];
    assert!(net["n"].as_u64().unwrap() > 0, "{up}");
    assert!(
        (net["spread"].as_f64().unwrap() - planted).abs() < 1e-9,
        "{up}"
    );
    assert!(
        up["costs"].as_str().unwrap().contains("net of half"),
        "{up}"
    );

    let exceeds = card(json!("exceeds"));
    assert_eq!(exceeds["costs"], "Before costs.", "{exceeds}");
    assert!(exceeds["rows"][0]["edge"]["net"].is_null(), "{exceeds}");
}

/// A statistics row stamped a month after the close it states enters only
/// once it was stamped: before, it scores nothing. The column's badge reads
/// `untested`, then the newer study.
#[test]
fn look_ahead() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let stated = drift::close_utc(drift::sessions()[drift::late()]);
    let run = |to: i64| {
        let spec = json!({
            "events": {"product": "statistics", "where": {"stat": {"eq": "iv_percentile"}},
                       "symbols": [format!("equity:{}", drift::symbol(0))]},
            "horizons": [1], "from_utc": stated - 10 * 86_400, "to_utc": to,
        });
        let (code, ran) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/studies/run"),
            &spec.to_string(),
        );
        assert_eq!(code, 200, "{ran}");
        (ran["id"].clone(), ended(&kernel, &desk, &ran))
    };
    let badge = format!("/read/desk/{desk}/badge?product=statistics&column=stat");
    let (code, untested) = kernel.json("GET", &badge, "");
    assert_eq!(
        (code, &untested["text"]),
        (200, &json!("untested")),
        "{untested}"
    );
    let (_, before) = run(stated + drift::LATE_BY - 86_400);
    assert_eq!(before["rows"][0]["events"], 0, "{before}");
    let (id, after) = run(stated + 2 * drift::LATE_BY);
    let cases = &cases(&after["rows"])[0];
    assert_eq!(cases.len(), 1, "{after}");
    assert!(
        cases[0]["at"].as_i64().unwrap() >= stated + drift::LATE_BY,
        "{after}"
    );
    let (code, listed) = kernel.json("GET", &format!("/read/desk/{desk}/studies"), "");
    assert_eq!(code, 200, "{listed}");
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
    // The newest study naming the column is the badge's.
    let (code, tested) = kernel.json("GET", &badge, "");
    assert_eq!((code, &tested["study"]), (200, &id), "{tested}");
    assert!(
        (tested["text"].as_str().unwrap()).starts_with("tested on "),
        "{tested}"
    );
}

/// `gap-day`'s params: [`drift::GAP`] from its first planted session.
fn gap_params() -> Value {
    json!({"symbol": format!("equity:{}", drift::GAP),
           "from_utc": drift::open_utc(drift::gap_sessions()[0])})
}

/// `gap-day` on the planted gap, its last session forming at 11:00: its
/// events are `taji.sessions` rows like today's, the planted fill rate is
/// what `touches` counts, the path's quantiles stand over the floor, and
/// today's session is `today`, which a read of the study places again.
#[test]
fn gap_day() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let days = drift::gap_sessions();
    let (ran, card) = run(&kernel, &desk, "gap-day", gap_params());
    let forming = drift::open_utc(days[days.len() - 1]);
    let session = &ran["read"]["session"][0];
    assert_eq!(session["ts_utc"].as_f64(), Some(forming as f64), "{ran}");
    assert_eq!(
        (session["gap_pct"].as_f64(), &session["outside"]),
        (Some(4.0), &json!("above"))
    );
    let study = &ran["studies"][0];
    assert_eq!(
        study["spec"]["events"]["product"], "taji.sessions",
        "{study}"
    );

    // Every like day before today, and of them those that fill.
    let like: Vec<bool> = (0..days.len() - 1)
        .filter_map(|i| match drift::day(i) {
            drift::Day::Gap { pct, fills } if pct > 3.0 => Some(fills),
            _ => None,
        })
        .collect();
    let fills = like.iter().filter(|&&f| f).count();
    let row = &card["rows"][0];
    assert_eq!(row["horizon"], "session", "{row}");
    assert_eq!(
        (row["events"].as_u64(), row["all"]["n"].as_u64()),
        (Some(like.len() as u64), Some(like.len() as u64))
    );
    assert_eq!(row["all"]["hits"], fills, "{}", row["lead"]);
    assert!(
        row["lead"].as_str().unwrap().starts_with(&format!(
            "traded through its row's prior_close {fills} of {} times",
            like.len()
        )),
        "{}",
        row["lead"]
    );
    let paths = &row["paths"];
    assert_eq!(paths["n"], like.len(), "{paths}");
    assert_eq!(paths["quantiles"].as_array().map(Vec::len), Some(389));
    assert_eq!(row["distribution"]["unit"], "percent", "{row}");

    // Entered on the second minute; its bars stop at 11:00.
    let today = &paths["today"];
    assert_eq!(today["at"], forming + 60, "{today}");
    let offset = drift::FORMING_MINUTES - 2;
    assert_eq!(
        (today["offset"].as_i64(), today["through_utc"].as_i64()),
        (Some(offset), Some(forming + 60 * (offset + 1)))
    );
    assert!(today["percentile"].is_number(), "{today}");

    let (code, read) = kernel.json(
        "GET",
        &format!(
            "/read/desk/{desk}/studies/{}",
            study["id"].as_str().unwrap()
        ),
        "",
    );
    assert_eq!(code, 200, "{read}");
    assert_eq!(read["card"]["rows"][0]["paths"]["today"], *today, "{read}");
}

/// `earnings-hold` on one planted symbol lists each report's reaction and,
/// beside them, the move its options price now, read off `fake`'s chain:
/// the 101 straddle's mids over its 101.15 spot, about 6.08%.
#[test]
fn earnings_implied_move() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let symbol = format!("equity:{}", drift::symbol(0));
    let (ran, card) = run(
        &kernel,
        &desk,
        "earnings-hold",
        json!({"symbols": [symbol], "report": today()}),
    );
    let implied = &ran["read"]["implied_move"];
    assert_eq!(implied.as_array().map(Vec::len), Some(1), "{ran}");
    assert_eq!(implied[0]["stat"], "implied_move", "{implied}");
    let price = implied[0]["price"].as_f64().unwrap();
    assert!((price - 6.15 / 101.15).abs() < 1e-4, "{implied}");
    assert!(
        ran["text"]
            .as_str()
            .unwrap()
            .contains("implied_move, read as of "),
        "{ran}"
    );
    for case in &cases(&card["rows"])[0] {
        assert_eq!(case["hit"], true, "{case}");
    }
}

/// The shipped playbook `id` run with `params`, read back until its steps
/// end: the run, its last study ended `done`.
/// 23:00 UTC on the planted calendar's last session, after its close: a table
/// as of then reads each planted symbol's last bar, where as of today its
/// newest is a year stale and no `last`.
fn last_evening() -> String {
    let last = drift::sessions().last().expect("planted sessions");
    format!("{last}T23:00:00Z")
}

fn played(kernel: &Kernel, desk: &str, id: &str, params: Value) -> Value {
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/{id}/run"),
        &json!({"params": params}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let path = format!(
        "/read/desk/{desk}/playbooks/runs/{}",
        ran["id"].as_str().unwrap()
    );
    let ran = kernel.settled(&path, || {
        let (code, ran) = kernel.json("GET", &path, "");
        assert_eq!(code, 200, "{ran}");
        ran["text"].is_string().then_some(ran)
    });
    for study in ran["studies"].as_array().unwrap() {
        assert_eq!(study["state"], "done", "{study}");
    }
    ran
}

/// `table`'s rows: each symbol and its cells' values, null where unsourced.
fn rows(table: &Value) -> Vec<(String, Vec<Option<f64>>)> {
    (table["rows"].as_array().unwrap().iter())
        .map(|row| {
            let cells = (row["cells"].as_array().unwrap().iter())
                .map(|cell| cell["value"].as_f64())
                .collect();
            (row["symbol"].as_str().unwrap().to_string(), cells)
        })
        .collect()
}

fn names(table: &Value) -> Vec<&str> {
    (table["columns"].as_array().unwrap().iter())
        .map(|c| c["name"].as_str().unwrap())
        .collect()
}

/// Every planted breakout symbol, `equity:FAKEBO00` on.
fn breakouts() -> Vec<String> {
    (0..drift::BREAKOUTS)
        .map(|k| format!("equity:{}", drift::breakout(k)))
        .collect()
}

/// `breakout-swing` on the planted breakouts: tonight's table keeps
/// `FAKEBO00` alone, whose last close cleared its 50-session high, and the
/// rule replayed on every symbol follows through at both horizons more
/// often than any session does.
#[test]
fn breakout_swing() {
    let kernel = boot_at(&last_evening());
    let desk = first_desk(&kernel);
    let on = breakouts();
    let ran = played(&kernel, &desk, "breakout-swing", json!({"symbols": on}));
    let table = &ran["table"];
    assert_eq!(names(table), ["last", "high", "volume_vs_20d"], "{table}");
    let kept = rows(table);
    assert_eq!(kept.len(), 1, "{table}");
    let (symbol, cells) = &kept[0];
    assert_eq!(symbol, &on[0]);
    assert_eq!(cells[0], cells[1], "the close is the high: {table}");
    let card = &ran["card"];
    let rows = card["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{card}");
    for row in rows {
        assert!(row["all"]["n"].as_u64().unwrap() >= 30, "{row}");
        assert_eq!(row["all"]["test"]["verdict"], "more_often", "{row}");
    }
}

/// `value-screen`'s params: every planted symbol from the first session.
fn value_params() -> Value {
    json!({"universe": {"list": symbols()}, "from_utc": drift::open_utc(drift::sessions()[0])})
}

/// `value-screen` on the planted fundamentals: the cut keeps the symbols
/// whose ratios pass and that made money every one of ten fiscal years (a
/// quarterly loss each year does not count against it), ranks the planted
/// cheap-and-good first, names the rows not point-in-time, and its record
/// replays the ranking each year.
#[test]
fn value_screen() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let ran = played(&kernel, &desk, "value-screen", value_params());
    let table = &ran["table"];
    assert_eq!(
        names(table),
        [
            "roe",
            "debt_to_equity",
            "operating_margin",
            "pe",
            "profitable_years",
            "score"
        ],
        "{table}"
    );
    let passing: Vec<String> = (0..drift::SYMBOLS)
        .filter(|&k| {
            let q = drift::quality(k);
            q.roe > 15.0 && q.debt_to_equity < 0.5 && q.losses == 0
        })
        .map(|k| format!("equity:{}", drift::symbol(k)))
        .collect();
    let kept = rows(table);
    let mut screened: Vec<String> = kept.iter().map(|(s, _)| s.clone()).collect();
    assert_eq!(
        screened[0],
        format!("equity:{}", drift::symbol(drift::CHEAP_AND_GOOD)),
        "{table}"
    );
    let q = drift::quality(drift::CHEAP_AND_GOOD);
    let top = [q.roe, q.debt_to_equity, q.operating_margin, q.pe, 10.0];
    assert_eq!(kept[0].1[..5], top.map(Some), "{table}");
    screened.sort();
    assert_eq!(screened, passing, "{table}");
    assert!(
        kept.iter().all(|(_, cells)| cells[4] == Some(10.0)),
        "{table}"
    );
    let roe = &table["columns"][0]["how"];
    assert!(
        roe.as_str()
            .unwrap()
            .ends_with("Not point-in-time: fundamentals rows from fake."),
        "{roe}"
    );
    let study = &ran["studies"][0];
    assert_eq!(study["spec"]["events"]["rank"], table["id"], "{study}");
    assert_eq!(study["spec"]["events"]["each"], "year", "{study}");
    let card_rows = ran["card"]["rows"].as_array().unwrap();
    assert!(!card_rows.is_empty(), "{ran}");
    for row in card_rows {
        assert!(row["events"].as_u64().unwrap() > 0, "{row}");
        assert!(row["all"]["n"].as_u64().unwrap() > 0, "{row}");
    }
}

/// `earnings-season`'s params on the planted drift: every symbol, its last
/// 300 sessions, which hold the card's 30 samples.
fn earnings_params() -> Value {
    let sessions = drift::sessions();
    json!({"universe": {"list": symbols()},
           "from_utc": drift::open_utc(sessions[sessions.len() - 300])})
}

/// `earnings-season` on the planted drift: its rows run by score; each
/// row's implied move waits on a next report, which no source linked here
/// states (`fake`'s `details` are no tie's), so each is a `details` gap
/// naming the providers tried; and the score, which tops each week the
/// symbols whose last five sessions held a jump, leads the planted drift
/// after it in the weekly replay.
#[test]
fn earnings_season() {
    let kernel = boot_at(&last_evening());
    let desk = first_desk(&kernel);
    let ran = played(&kernel, &desk, "earnings-season", earnings_params());
    let table = &ran["table"];
    assert_eq!(
        names(table),
        ["surprise", "momentum", "volume", "implied_move", "score"],
        "{table}"
    );
    let kept = rows(table);
    assert_eq!(kept.len(), drift::SYMBOLS, "{table}");
    assert!(kept.iter().all(|(_, cells)| cells[3].is_none()), "{table}");
    let scores: Vec<f64> = kept.iter().map(|(_, cells)| cells[4].unwrap()).collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{table}");
    let gaps = table["gaps"].as_array().unwrap();
    let details: Vec<&Value> = (gaps.iter())
        .filter(|g| g["need"]["product"] == "details")
        .collect();
    assert_eq!(details.len(), drift::SYMBOLS, "{table}");
    assert!(
        (details[0]["tried"].as_array().unwrap().iter()).any(|t| t["provider"] == "fake"),
        "{}",
        details[0]
    );
    let row = &ran["card"]["rows"][0];
    assert!(row["all"]["n"].as_u64().unwrap() >= 30, "{row}");
    assert_eq!(row["all"]["test"]["verdict"], "more_often", "{row}");
}

/// `premium` on the planted volatility: today's implied volatility is the
/// trending regime's, so the like days are trending ones, and nearly all of
/// them moved more than options priced over 20 sessions, more often than any
/// session did at the same price.
#[test]
fn premium() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let ran = played(
        &kernel,
        &desk,
        "premium",
        json!({"symbol": format!("equity:{}", drift::VOL)}),
    );
    assert_eq!(ran["read"]["iv"].as_f64(), Some(drift::IV[0]), "{ran}");
    let study = &ran["studies"][0]["spec"];
    assert_eq!(
        study["threshold"],
        json!({"column": "price", "per_year": 252.0}),
        "{study}"
    );
    let row = &ran["card"]["rows"][0];
    let (n, hits) = (
        row["all"]["n"].as_u64().unwrap(),
        row["all"]["hits"].as_u64().unwrap(),
    );
    assert!(n >= 30, "{row}");
    assert!(hits as f64 / n as f64 >= 0.8, "{row}");
    assert_eq!(row["all"]["test"]["verdict"], "more_often", "{row}");
    assert!(
        row["lead"]
            .as_str()
            .unwrap()
            .contains(&format!("{hits} of {n}")),
        "{}",
        row["lead"]
    );
}

/// Where a shipped playbook runs on the planted data: whether its kernel's
/// clock is [`last_evening`]'s, where a table reads each symbol's last bar,
/// and its params; `None` for a playbook with no planted case.
fn planted(id: &str) -> Option<(bool, Value)> {
    let now = |params| Some((false, params));
    match id {
        "analogue" => now(analogue_params()),
        "breakout-swing" => Some((true, json!({"symbols": breakouts()}))),
        "earnings-hold" => now(json!({"symbols": symbols(), "report": today()})),
        "earnings-season" => Some((true, earnings_params())),
        "event-reaction" => now(json!({"release": "cpi.mom", "symbols": symbols()})),
        "gap-day" => now(gap_params()),
        "index-day-trade" => now(index_params()),
        "is-this-real" => now(rise(&symbols())),
        // No `taji-orderflow` runs here: its read pointed at a planted values product.
        "order-flow" => now(json!({"symbol": format!("equity:{}", drift::GAP),
                                   "product": "fake.levels", "column": "net"})),
        "premium" => now(json!({"symbol": format!("equity:{}", drift::VOL)})),
        "value-screen" => now(value_params()),
        _ => None,
    }
}

/// `id`'s run ended whole, and with no study it answers a filled table, a
/// read or a docked view, else each of its studies' cards states its evidence:
/// costs, survivorship, the fixed line, its variant, and each horizon's
/// distinct days, at most its events.
fn evidenced(id: &str, ran: &Value) {
    assert!(ran["reason"].is_null(), "{id} stopped: {ran}");
    let studies = ran["studies"].as_array().unwrap();
    if studies.is_empty() {
        let table = ran["table"]["rows"]
            .as_array()
            .is_some_and(|r| !r.is_empty());
        let read = ran["read"].as_object().is_some_and(|r| !r.is_empty());
        assert!(
            table || read || !ran["view"]["pane"].is_null(),
            "{id} answered no studies, table, read or view: {ran}"
        );
        return;
    }
    for study in studies {
        let card = &study["card"];
        for member in ["costs", "survivorship", "fixed"] {
            assert!(
                card[member].as_str().is_some_and(|s| !s.is_empty()),
                "{id}: no {member}: {card}"
            );
        }
        assert!(card["variant"].as_u64() >= Some(1), "{id}: {card}");
        let rows = card["rows"].as_array().unwrap();
        assert!(!rows.is_empty(), "{id}: no horizon: {card}");
        for row in rows {
            let days = row["days"].as_u64();
            assert!(days.is_some(), "{id}: no days: {row}");
            assert!(days <= row["events"].as_u64(), "{id}: {row}");
        }
    }
}

/// Every playbook `GET /read/playbooks` lists, each on its planted case and a
/// Desk of its own, all at once, runs to an answer whose cards state their
/// evidence ([`evidenced`]); a listed playbook with no planted case fails by
/// its id.
#[test]
fn every_shipped_playbook_runs() {
    let (now, evening) = std::thread::scope(|s| {
        let evening = s.spawn(|| boot_at(&last_evening()));
        (boot(), evening.join().unwrap())
    });
    let (code, index) = now.json("GET", "/read/playbooks", "");
    assert_eq!(code, 200, "{index}");
    let ids: Vec<&str> = (index.as_array().unwrap().iter())
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(!ids.is_empty(), "{index}");
    let unplanted: Vec<&&str> = ids.iter().filter(|id| planted(id).is_none()).collect();
    assert!(
        unplanted.is_empty(),
        "shipped playbooks with no planted case: {unplanted:?}"
    );
    let runs: Vec<(&str, &Kernel, String, Value)> = (ids.iter())
        .map(|&id| {
            let (late, params) = planted(id).unwrap();
            let kernel = if late { &evening } else { &now };
            let (code, founded) = kernel.json(
                "POST",
                "/verb/desks/new",
                &json!({ "name": id }).to_string(),
            );
            assert_eq!(code, 200, "{id}: {founded}");
            let desk = founded["desk"].as_str().unwrap().to_owned();
            (id, kernel, desk, params)
        })
        .collect();
    let failed: Vec<&str> = std::thread::scope(|s| {
        let ran: Vec<_> = (runs.iter())
            .map(|(id, kernel, desk, params)| {
                let one = std::thread::Builder::new().name((*id).to_owned());
                let run = move || evidenced(id, &played(kernel, desk, id, params.clone()));
                (*id, one.spawn_scoped(s, run).unwrap())
            })
            .collect();
        (ran.into_iter())
            .filter_map(|(id, run)| run.join().is_err().then_some(id))
            .collect()
    });
    assert!(
        failed.is_empty(),
        "shipped playbooks that did not run: {failed:?}"
    );
}

/// `path`'s status and its `x-taji-untrusted`, if any.
fn untrusted(kernel: &Kernel, path: &str) -> (u16, Option<String>) {
    untrusted_of(kernel, "GET", path, "")
}

/// [`untrusted`] of `method path` sending `body`.
fn untrusted_of(kernel: &Kernel, method: &str, path: &str, body: &str) -> (u16, Option<String>) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    stream.set_read_timeout(Some(kernel::HANG)).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nhost: 127.0.0.1\r\nx-taji-token: {}\r\ncontent-length: {}\r\n\r\n{body}",
        kernel.token,
        body.len()
    )
    .unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let answer = String::from_utf8_lossy(&answer);
    let head = answer
        .split_once("\r\n\r\n")
        .map_or(&*answer, |(head, _)| head);
    let status = head[9..12].parse().unwrap();
    let field = (head.lines()).find_map(|line| line.strip_prefix("x-taji-untrusted: "));
    (status, field.map(str::to_owned))
}

/// The kernel stamps a Desk's own words `desk` and `fake`'s headlines
/// `vendor; source=news`, read or fetched; `fake`'s bars, all numbers, carry no stamp.
/// A desk-saved playbook read says `desk`, a plugin route's refusal `plugin; source=<id>`.
#[test]
fn untrusted_stamp() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let desk_text = Some("desk".to_owned());
    for path in ["/read/desks".to_owned(), format!("/read/desk/{desk}")] {
        assert_eq!(
            untrusted(&kernel, &path),
            (200, desk_text.clone()),
            "{path}"
        );
    }
    let news = "/get/news?symbols=equity:FAKE&from=2026-11-01&to=2026-11-14&provider=fake";
    assert_eq!(
        untrusted(&kernel, news),
        (200, Some("vendor; source=news".to_owned()))
    );
    let fetch = json!({
        "desk_id": desk, "product": "news", "symbols": "equity:FAKE",
        "from": "2026-11-01", "to": "2026-11-14", "provider": "fake",
    });
    assert_eq!(
        untrusted_of(&kernel, "POST", "/fetch", &fetch.to_string()),
        (200, Some("vendor; source=news".to_owned()))
    );
    let bars =
        "/get/bars?symbols=equity:FAKE&timeframe=D&from=2026-11-09&to=2026-11-14&provider=fake";
    assert_eq!(untrusted(&kernel, bars), (200, None));
    let write = json!({"id": "highest", "question": "Which is highest?",
        "params": {}, "steps": [{"table": {"as": "t", "universe": {"list": ["equity:FAKE"]}, "columns": ["last"]}}],
        "when": "Asked which is highest.", "say": "Each last.", "never": "A target.",
        "keep": "The table."});
    let (code, saved) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/write"),
        &write.to_string(),
    );
    assert_eq!(code, 200, "{saved}");
    assert_eq!(
        untrusted(&kernel, &format!("/read/desk/{desk}/playbooks")),
        (200, desk_text)
    );
    assert_eq!(
        untrusted(&kernel, "/get/taji.sessions"),
        (400, Some("plugin; source=taji".to_owned()))
    );
}

/// Once the store's files exist, writing `fake`'s bars grows `bytes` in
/// `GET /read/recorder`.
#[test]
fn recorder_bytes() {
    let kernel = boot();
    let deadline = Instant::now() + kernel::HANG;
    let before = loop {
        let (code, recordings) = kernel.json("GET", "/read/recorder", "");
        assert_eq!(code, 200, "{recordings}");
        if let Some(bytes) = recordings["bytes"].as_u64().filter(|&b| b > 0) {
            break bytes;
        }
        assert!(Instant::now() < deadline, "{recordings}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(!kernel.bars("D", "2026-11-09", "2026-11-14").is_empty());
    let deadline = Instant::now() + kernel::HANG;
    loop {
        let (code, recordings) = kernel.json("GET", "/read/recorder", "");
        assert_eq!(code, 200, "{recordings}");
        if recordings["bytes"].as_u64() > Some(before) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "bytes did not grow past {before}: {recordings}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A table whose first symbol's bars wait is still reading when its run
/// first answers: `tables/<table>/cancel` stops it after that symbol, the
/// rest each a gap, and it ends `cancelled`; a second cancel finds it ended.
#[test]
fn table_cancel() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let universe = [
        format!("equity:{}", drift::SLOW),
        format!("equity:{}", drift::symbol(0)),
        format!("equity:{}", drift::symbol(1)),
    ];
    let recipe =
        json!({"steps": [{"table": {"universe": {"list": universe}, "columns": ["last"]}}]});
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({"recipe": recipe}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    assert_eq!(ran["tables"][0]["state"], "running", "{ran}");
    let id = ran["tables"][0]["id"].as_str().unwrap();
    let cancel = format!("/verb/desk/{desk}/tables/{id}/cancel");
    let (code, cancelled) = kernel.json("POST", &cancel, "");
    assert_eq!(code, 200, "{cancelled}");
    release(&kernel);
    let path = format!(
        "/read/desk/{desk}/playbooks/runs/{}",
        ran["id"].as_str().unwrap()
    );
    let table = kernel.settled("the table ended", || {
        let (_, ran) = kernel.json("GET", &path, "");
        Some(ran["tables"][0].clone()).filter(|table| table["state"] != "running")
    });
    assert_eq!(table["state"], "cancelled", "{table}");
    let (code, stored) = kernel.json("GET", &format!("/read/desk/{desk}/tables/{id}"), "");
    assert_eq!(code, 200, "{stored}");
    let unread: Vec<&str> = (stored["gaps"].as_array().unwrap().iter())
        .filter(|g| g["why"].as_str().unwrap().starts_with("cancelled"))
        .map(|g| g["symbol"].as_str().unwrap())
        .collect();
    assert_eq!(unread, universe[1..], "{stored}");
    let (code, again) = kernel.json("POST", &cancel, "");
    assert_eq!(
        (code, &again["error"]),
        (409, &json!("not_running")),
        "{again}"
    );
}

/// A table kept `pre_open` reads its `due` and is computed again once the
/// clock passes 09:00 New York on a session day, not before.
#[test]
fn kept_pre_open() {
    // Mon 2026-12-07, 08:59:50 New York.
    let nine = jiff::Timestamp::from_second(1_796_652_000).unwrap();
    let kernel = boot_from(nine.as_second() - 10);
    let desk = first_desk(&kernel);
    let symbol = format!("equity:{}", drift::symbol(0));
    let recipe =
        json!({"steps": [{"table": {"universe": {"list": [symbol]}, "columns": ["last"]}}]});
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({"recipe": recipe}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let path = format!(
        "/read/desk/{desk}/playbooks/runs/{}",
        ran["id"].as_str().unwrap()
    );
    let ran = kernel.settled(&path, || {
        let (code, ran) = kernel.json("GET", &path, "");
        assert_eq!(code, 200, "{ran}");
        ran["text"].is_string().then_some(ran)
    });
    let id = ran["table"]["id"].as_str().unwrap();
    let (code, kept) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/layout/keep"),
        &json!({"pane": ran["view"]["pane"], "due": "pre_open"}).to_string(),
    );
    assert_eq!(code, 200, "{kept}");
    let table = |kernel: &Kernel| {
        let (code, table) = kernel.json("GET", &format!("/read/desk/{desk}/tables/{id}"), "");
        assert_eq!(code, 200, "{table}");
        table
    };
    let first = table(&kernel);
    assert_eq!(first["due"], "pre_open", "{first}");
    let computed = first["computed_utc"].as_i64().unwrap();
    assert!(computed < nine.as_second(), "{first}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(
        table(&kernel)["computed_utc"],
        computed,
        "not due before 09:00"
    );

    let _ = start(&kernel, nine.as_second() - 10);
    let again = kernel.settled("run again past 09:00", || {
        Some(table(&kernel)).filter(|again| again["computed_utc"] != computed)
    });
    assert!(
        again["computed_utc"].as_i64().unwrap() >= nine.as_second(),
        "{again}"
    );
    assert_eq!(again["due"], "pre_open", "{again}");
}

/// With `recorder_tape` naming SPY and no window, the kernel on
/// `plugins/samplefeed` alone (a `.python` plugin streaming equity quotes,
/// no depth or prints) lists SPY's `quotes` tape held with its provider,
/// `since` and rows once its first fifteen are kept, and `depth` and `trades`
/// refused with a reason; `get/quotes?…&tape=1s` answers the rows off the
/// store. Prints the tape's text bytes a row.
#[test]
fn tape_kept_with_no_pane() {
    let root = tempfile::tempdir().unwrap();
    let plugin = root.path().join("plugins/samplefeed");
    std::fs::create_dir_all(&plugin).unwrap();
    let shipped = Path::new(env!("TAJI_CHECKOUT")).join("plugins/samplefeed");
    for file in ["taji-plugin.toml", "samplefeed.py"] {
        std::fs::copy(shipped.join(file), plugin.join(file)).unwrap();
    }
    let plugins = root.path().join("plugins");
    let kernel = Kernel::boot(
        Path::new(env!("CARGO_BIN_EXE_taji")),
        root,
        |command| {
            command
                .env("TAJI_CLOCK", clock())
                .env("TAJI_PLUGINS", &plugins);
            #[cfg(windows)]
            command.env("TAJI_UNSANDBOXED", "1");
        },
        |kernel| {
            kernel
                .ask("GET", "/read/recorder", "")
                .is_some_and(|(code, _)| code == 200)
        },
    );
    let (code, set) = kernel.json(
        "POST",
        "/verb/ui/settings/set",
        &json!({"key": "recorder_tape", "value": ["equity:SPY"]}).to_string(),
    );
    assert_eq!(code, 200, "{set}");

    let tape = |recordings: &Value, product: &str| -> Vec<Value> {
        (recordings["rows"].as_array().unwrap().iter())
            .filter(|row| row["product"] == product && row["symbol"] == "equity:SPY")
            .cloned()
            .collect()
    };
    // The fold keeps fifteen rows at a time.
    let deadline = Instant::now() + kernel::HANG;
    let (recordings, quotes) = loop {
        let (code, recordings) = kernel.json("GET", "/read/recorder", "");
        assert_eq!(code, 200, "{recordings}");
        let held = tape(&recordings, "quotes");
        if let [row] = held.as_slice()
            && row["rows"].as_u64() > Some(0)
        {
            break (recordings, row.clone());
        }
        assert!(Instant::now() < deadline, "no quotes kept: {recordings}");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(quotes["provider"], "samplefeed", "{quotes}");
    assert_eq!(quotes["refused"], Value::Null, "{quotes}");
    assert!(quotes["since"].is_string(), "{quotes}");
    for product in ["depth", "trades"] {
        let rows = tape(&recordings, product);
        assert!(
            matches!(rows.as_slice(), [row] if row["refused"].as_str().is_some_and(|r| !r.is_empty())
                && row["provider"].is_null() && row["rows"] == 0),
            "{product}: {recordings}"
        );
    }
    let rows = quotes["rows"].as_u64().unwrap();
    let bytes = recordings["tape_bytes"].as_u64().unwrap();
    assert!(bytes > 0, "{recordings}");
    assert_eq!(recordings["tape_days"], 30, "{recordings}");
    println!(
        "tape_kept_with_no_pane: tape_bytes {bytes} / rows {rows} = {} a row",
        bytes / rows
    );

    // `to` past the newest row's second, which is the clock's own.
    let now = taji_types::clock::now().as_second();
    let path = format!(
        "/get/quotes?symbols=equity:SPY&from={}&to={}&tape=1s",
        now - 600,
        now + 60
    );
    let (code, body) = kernel.ask("GET", &path, "").expect("get/quotes answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let meta = reader.schema().metadata().clone();
    let of_spy =
        |key: &str| serde_json::from_str::<Value>(&meta[key]).unwrap()["equity:SPY"].clone();
    assert_eq!(
        (of_spy("source"), of_spy("provider")),
        (json!("store"), json!("samplefeed")),
        "{meta:?}"
    );
    let served: usize = reader.flatten().map(|batch| batch.num_rows()).sum();
    assert!(served as u64 >= rows, "{served} rows of {rows} held");
}

/// A playbook saved on the desk reads back as posted, is listed after the
/// shipped ones and runs; a second write of its id replaces it, and seating
/// the first takes it back; a shipped
/// id, a route word and an id outside the pattern are refused.
#[test]
fn saved_playbooks() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let universe: Vec<String> = (0..2)
        .map(|k| format!("equity:{}", drift::symbol(k)))
        .collect();
    let mine = |id: &str, question: &str| {
        json!({"id": id, "question": question,
            "params": {"symbols": {"about": "The symbols ranked.", "default": universe}},
            "steps": [{"table": {"as": "t", "universe": {"list": "$symbols"}, "columns": ["last"]}}],
            "when": "Asked which is highest.", "say": "Each last.", "never": "A target.",
            "keep": "The table."})
    };
    let write = format!("/verb/desk/{desk}/playbooks/write");
    let posted = mine("highest", "Which is highest?");
    let (code, saved) = kernel.json("POST", &write, &posted.to_string());
    assert_eq!(code, 200, "{saved}");
    let (code, back) = kernel.json("GET", &format!("/read/desk/{desk}/playbooks/highest"), "");
    assert_eq!(code, 200, "{back}");
    assert_eq!(back, saved);
    for (member, value) in posted.as_object().unwrap() {
        assert_eq!(&back[member], value, "{member}");
    }
    assert_eq!(back["origin"], "yours", "{back}");

    let (code, index) = kernel.json("GET", &format!("/read/desk/{desk}/playbooks"), "");
    assert_eq!(code, 200, "{index}");
    let rows = index.as_array().unwrap();
    assert_eq!(rows.last().unwrap()["id"], "highest", "{index}");
    assert!(
        rows[..rows.len() - 1].iter().all(|p| p["origin"] == "taji"),
        "{index}"
    );

    let ran = played(&kernel, &desk, "highest", json!({}));
    assert_eq!(ran["tables"].as_array().unwrap().len(), 1, "{ran}");
    assert_eq!(ran["table"]["rows"].as_array().unwrap().len(), 2, "{ran}");

    let (code, again) = kernel.json("POST", &write, &mine("highest", "Which now?").to_string());
    assert_eq!(code, 200, "{again}");
    let (_, index) = kernel.json("GET", &format!("/read/desk/{desk}/playbooks"), "");
    let yours: Vec<&Value> = (index.as_array().unwrap().iter())
        .filter(|p| p["origin"] == "yours")
        .collect();
    assert_eq!(yours.len(), 1, "{index}");
    assert_eq!(yours[0]["question"], "Which now?", "{index}");

    let seat = format!("/verb/desk/{desk}/playbooks/highest/seat");
    let (code, said) = kernel.json("POST", &seat, &json!({ "version": 1 }).to_string());
    assert_eq!(
        (code, &said["head"], &said["seated"]),
        (200, &json!(2), &json!(1)),
        "{said}"
    );
    let (_, back) = kernel.json("GET", &format!("/read/desk/{desk}/playbooks/highest"), "");
    assert_eq!(back["question"], "Which is highest?", "{back}");

    for (id, why) in [
        ("is-this-real", "is-this-real is taken"),
        ("runs", "runs is taken"),
        ("No_Way", "an id is [a-z][a-z0-9-], 64 at most"),
    ] {
        let (code, refused) = kernel.json("POST", &write, &mine(id, "Which?").to_string());
        assert_eq!((code, &refused["reason"]), (400, &json!(why)), "{refused}");
    }
}

/// `symbol`'s 5m bars opening in `[from, to)` off one read, as (start, close).
fn closes_5m(kernel: &Kernel, symbol: &str, from: i64, to: i64) -> Vec<(i64, f64)> {
    let path = format!(
        "/get/bars?symbols=equity:{symbol}&timeframe=5m&from={from}&to={to}&limit=10000&provider=fake"
    );
    let (code, body) = kernel.ask("GET", &path, "").expect("get/bars answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    assert!(
        !reader.schema().metadata().contains_key("cursor"),
        "one page"
    );
    let mut out = Vec::new();
    for batch in reader.flatten() {
        let close = batch.column_by_name("close").unwrap().as_any();
        let close = close.downcast_ref::<Decimal128Array>().unwrap();
        let start = batch.column_by_name("start_dt").unwrap();
        let start = arrow::array::cast::as_primitive_array::<
            arrow::datatypes::TimestampMicrosecondType,
        >(start);
        for k in 0..batch.num_rows() {
            out.push((
                start.value(k) / 1_000_000,
                close.value_as_string(k).parse::<f64>().unwrap(),
            ));
        }
    }
    out
}

/// [`drift::GAP`]'s 5m closes in each of its sessions, off one read: a read
/// a session would scale the test's time with the machine's load.
fn gap_closes(kernel: &Kernel) -> Vec<Vec<f64>> {
    let days = drift::gap_sessions();
    let mut closes = vec![Vec::new(); days.len()];
    let (from, to) = (
        drift::open_utc(days[0]),
        drift::close_utc(days[days.len() - 1]),
    );
    for (at, close) in closes_5m(kernel, drift::GAP, from, to) {
        let i = (days.iter())
            .position(|&day| (drift::open_utc(day)..drift::close_utc(day)).contains(&at))
            .unwrap_or_else(|| panic!("a bar at {at} outside every session"));
        closes[i].push(close);
    }
    closes
}

/// `fake.levels` reads [`drift::levels`]: a row per session of the planted
/// gap at its open. On its 5m closes each planted crossing's session opens
/// over its call wall from a prior close under it and closes back under it,
/// crossing back once, inside six bars where [`drift::crossing`] says it
/// falls back; every other session stays under its wall, the late row's and
/// the forming session's under the wall before it, the forming one's wall
/// crossed on the bar opening at [`drift::FORMING_WALL_MINUTE`]. At least 30 cross, and price falls back more
/// often where `net` is above 0.
#[test]
fn levels_planted() {
    let kernel = boot();
    let days = drift::gap_sessions();
    let rows = super::reference::table(
        &kernel,
        &format!(
            "/get/fake.levels?symbols=equity:{}&from={}&provider=fake",
            drift::GAP,
            drift::open_utc(days[0])
        ),
    );
    assert_eq!(rows.len(), days.len());
    let cell = |column: &str, i: usize| -> f64 { rows.cell(column, i).parse().unwrap() };
    // [net > 0, net <= 0]: crossings, and those that fall back.
    let (mut crossed, mut fell, mut late) = ([0; 2], [0; 2], 0);
    let mut prior: Option<f64> = None;
    let sessions = gap_closes(&kernel);
    for (i, &day) in days.iter().enumerate() {
        let planted = drift::levels(i);
        assert_eq!(cell("ts_utc", i), drift::open_utc(day) as f64);
        assert_eq!(cell("knowable_utc", i), planted.knowable_utc as f64);
        assert_eq!(cell("net", i), planted.net);
        for (column, want) in [
            ("spot", planted.spot),
            ("call_wall", planted.call_wall),
            ("put_wall", planted.put_wall),
        ] {
            assert!(
                (cell(column, i) - want).abs() < 0.006,
                "{column} of session {i}"
            );
        }

        let closes = &sessions[i];
        assert!(!closes.is_empty(), "session {i} has bars");
        let wall = planted.call_wall;
        match drift::crossing(i) {
            Some(c) if c.n == drift::LATE_CROSSING => {
                assert!(cell("knowable_utc", i) > drift::close_utc(day) as f64);
                let before = drift::levels(i - 1).call_wall;
                assert!(closes.iter().all(|&c| c < before), "late session {i}");
                late += 1;
            }
            Some(c) => {
                assert!(prior.unwrap() < wall && closes[0] >= wall, "session {i}");
                let back: Vec<usize> = (1..closes.len())
                    .filter(|&k| (closes[k] >= wall) != (closes[k - 1] >= wall))
                    .collect();
                let [back] = back[..] else {
                    panic!("session {i} crosses back once: {back:?}");
                };
                assert_eq!(back <= 6, c.falls_back, "session {i}, back at bar {back}");
                let side = usize::from(!c.net_positive);
                crossed[side] += 1;
                fell[side] += usize::from(c.falls_back);
            }
            None if i + 1 == days.len() => {
                let at = drift::FORMING_WALL_MINUTE;
                assert_eq!(planted.knowable_utc, drift::open_utc(day) + at * 60);
                let before = drift::levels(i - 1).call_wall;
                assert!(closes.iter().all(|&c| c < before), "forming session");
                assert!(closes[(at / 5) as usize] >= wall, "forming session");
            }
            None => {
                let under = prior.is_none_or(|p| p < wall) && closes.iter().all(|&c| c < wall);
                assert!(under, "session {i} stays under {wall}");
            }
        }
        prior = closes.last().copied();
    }
    assert_eq!(late, 1);
    assert!(crossed[0] + crossed[1] >= 30, "{crossed:?}");
    assert!(
        fell[0] as f64 / crossed[0] as f64 > fell[1] as f64 / crossed[1] as f64,
        "{fell:?} of {crossed:?}"
    );
}

/// `index-day-trade`'s params: `fake.levels`' walls on [`drift::GAP`] from
/// its first planted session, [`drift::VIX`] its VIX.
fn index_params() -> Value {
    json!({
        "symbol": format!("equity:{}", drift::GAP),
        "product": "fake.levels",
        "layer": "fake.walls",
        "vix": format!("equity:{}", drift::VIX),
        "from_utc": drift::open_utc(drift::gap_sessions()[0]),
    })
}

/// `index-day-trade` on `fake.levels` reads today's row and recovers each
/// planted crossing of the call wall, in all and on its side of the `net`
/// split, those back under the wall within six bars its hits; the late row's
/// crossing, knowable only after its session, scores nothing. Both sides
/// stand under the floor, so each lists its touches. Its VIX split, pointed at
/// `FAKEVIX`'s daily bars, sorts each crossing by the day before's close.
#[test]
fn index_day_trade() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let days = drift::gap_sessions();
    let (ran, card) = run(&kernel, &desk, "index-day-trade", index_params());
    let today = ran["read"]["today"].as_array().unwrap().last().unwrap();
    assert_eq!(
        today["ts_utc"].as_f64(),
        Some(drift::open_utc(days[days.len() - 1]) as f64),
        "{today}"
    );

    // [net > 0, net <= 0]: crossings, and those that fall back.
    let (mut crossed, mut fell) = ([0_u64; 2], [0_u64; 2]);
    // [VIX closed above 20 the day before, not]: the same, off `drift::vix_close`.
    let (mut vix_crossed, mut vix_fell) = ([0_u64; 2], [0_u64; 2]);
    let mut late = None;
    for (i, &day) in days.iter().enumerate() {
        match drift::crossing(i) {
            Some(c) if c.n == drift::LATE_CROSSING => late = Some(day),
            Some(c) => {
                let side = usize::from(!c.net_positive);
                crossed[side] += 1;
                fell[side] += u64::from(c.falls_back);
                let vix = usize::from(drift::vix_close(i - 1) <= 20.0);
                vix_crossed[vix] += 1;
                vix_fell[vix] += u64::from(c.falls_back);
            }
            None => {}
        }
    }
    let late = late.expect("a late crossing");
    let tally = |row: &Value| (row["all"]["n"].as_u64(), row["all"]["hits"].as_u64());
    let row = &card["rows"][0];
    assert_eq!(
        tally(row),
        (Some(crossed[0] + crossed[1]), Some(fell[0] + fell[1])),
        "{}",
        row["lead"]
    );
    let sides = card["splits"][0]["rows"].as_array().unwrap();
    assert_eq!(
        sides.iter().map(|row| &row["above"]).collect::<Vec<_>>(),
        [&json!(true), &json!(false)],
        "{card}"
    );
    for (side, row) in sides.iter().enumerate() {
        assert_eq!(
            tally(row),
            (Some(crossed[side]), Some(fell[side])),
            "side {side}: {}",
            row["lead"]
        );
    }
    assert!(vix_crossed.iter().all(|&n| n > 0), "{vix_crossed:?}");
    let vix = card["splits"][2]["rows"].as_array().unwrap();
    assert_eq!(
        card["splits"][2]["sides"],
        json!([
            "VIX closed above 20 the day before",
            "VIX closed 20 or under the day before"
        ])
    );
    for (side, row) in vix.iter().enumerate() {
        assert_eq!(
            tally(row),
            (Some(vix_crossed[side]), Some(vix_fell[side])),
            "vix side {side}: {}",
            row["lead"]
        );
    }
    for case in cases(&card["splits"][0]["rows"]).concat() {
        let at = case["at"].as_i64().unwrap();
        assert!(
            !(drift::open_utc(late)..drift::close_utc(late)).contains(&at),
            "the late crossing scored: {case}"
        );
    }
}

/// The film's call-wall study: price crossing up `fake.levels`' call wall on
/// [`drift::GAP`]'s 5m closes over its planted sessions, a hit a close back
/// under it within six bars, split three ways, with the days most like today.
fn call_wall_spec() -> Value {
    let days = drift::gap_sessions();
    let last = days.len() - 1;
    let wall = json!({"name": "fake.levels", "column": "call_wall"});
    let net = json!({"name": "fake.levels", "column": "net"});
    let fake = json!({"close": {"symbol": "equity:FAKE"}});
    json!({
        "events": {"trigger": {"symbol": format!("equity:{}", drift::GAP), "when": "crosses_up", "of": "price",
                               "price": {"product": wall}, "interval": "5m", "session": "regular"},
                   "timeframe": "5m"},
        "measure": {"path": {"span": [0, 6]}},
        "hit": {"touches": {"level": {"column": "call_wall"}, "closes": "below"}},
        "from_utc": drift::open_utc(days[0]), "to_utc": drift::close_utc(days[last]), "bins": 0.25,
        "splits": [{"of": {"product": net}, "above": 0, "as": ["Positive gamma", "Negative gamma"]},
                   {"of": "time", "above": 4},
                   {"of": fake, "above": 0}],
        "near": [{"as": "regime", "of": {"product": net}},
                 {"as": "distance to the wall", "of": {"distance": wall}},
                 {"as": "time", "of": "time"}, {"as": "VIX", "of": fake},
                 {"as": "overnight gap", "of": "gap"}, {"as": "trend", "of": {"trend": 12}}],
    })
}

/// A trade idea on the call-wall study's sessions, from the agent: the
/// planted symbol as an item, bracketed over every full path and routed to
/// the sim row, whose fee is a measured $0, beside an event row unpriced; a
/// split side above the floor lists no sessions; the call is an `acted` row.
#[test]
fn compare_instruments() {
    let mut kernel = boot();
    let desk = first_desk(&kernel);
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/studies/run"),
        &call_wall_spec().to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let card = ended(&kernel, &desk, &ran);
    let ask = |split: Value| {
        json!({
            "study": ran["id"], "split": split, "side": "buy",
            "entry": "100", "stop": "99.5", "take": "100.5",
            "candidates": [
                {"kind": "item", "symbol": format!("equity:{}", drift::GAP), "qty": "100", "price": "100"},
                {"kind": "event", "label": "Event · FAKEGAP over 100.5 at close ×100"},
            ],
        })
        .to_string()
    };
    let compare = |kernel: &mut Kernel, split: Value| {
        let agent = kernel.rest_agent_token();
        let full = std::mem::replace(&mut kernel.token, agent);
        let answer = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/instruments/compare"),
            &ask(split),
        );
        kernel.token = full;
        answer
    };

    let (code, compared) = compare(&mut kernel, Value::Null);
    assert_eq!(code, 200, "{compared}");
    let lines = card["rows"][0]["paths"]["lines"].as_array().unwrap();
    let sessions = compared["sessions"].as_u64().unwrap();
    assert_eq!(sessions, lines.len() as u64, "{compared}");
    assert!(
        compared["id"].as_str().unwrap().starts_with("cmp-"),
        "{compared}"
    );
    let item = &compared["rows"][0];
    assert_eq!(
        (&item["at_risk"], &item["reward"], &item["pays"]),
        (&json!("50.00"), &json!("50.00"), &json!("bracket")),
        "{item}"
    );
    let n = |k: &str| item["terms"][k]["n"].as_u64().unwrap();
    assert_eq!(n("took") + n("stopped") + n("between"), sessions, "{item}");
    assert_eq!(item["costs"], "0.00", "{item}");
    assert!(item["ev_per_usd"].is_string(), "{item}");
    let event = &compared["rows"][1];
    assert_eq!(
        (
            &event["pays"],
            &event["at_risk"],
            &event["terms"],
            &event["why"]
        ),
        (
            &json!("binary"),
            &Value::Null,
            &Value::Null,
            &json!("no linked provider quotes event contracts")
        ),
        "{event}"
    );

    let (index, above, n) = (card["splits"].as_array().unwrap().iter().enumerate())
        .find_map(|(k, split)| {
            (split["rows"].as_array().unwrap().iter())
                .find(|row| row["finding"]["state"] == "rate")
                .map(|row| (k, row["above"].clone(), row["all"]["n"].clone()))
        })
        .expect("a split side above the floor");
    // A side above the floor keeps its own events' path lines, so it answers over them.
    let (code, side) = compare(&mut kernel, json!({"index": index, "above": above}));
    assert_eq!(code, 200, "{side}");
    assert_eq!(side["sessions"], n, "the side's own events: {side}");

    let events = kernel.read("/read/events");
    let acted = (events["rows"].as_array().unwrap().iter())
        .filter(|row| row["kind"] == "acted" && row["title"] == "compare instruments")
        .count();
    assert_eq!(acted, 2, "the whole's and the side's: {events}");
}

/// The film's call-wall study on the planted gap: price crossing up
/// `fake.levels`' call wall on 5m closes, a hit a close back under it within
/// six bars. Its one row counts each planted crossing and those that fall
/// back; its moves bin as the planted closes do; each path has its line; the
/// `net` split recovers each regime's crossings; the days most like today are
/// counted ones from other sessions, their features as planted; today's line
/// and features stand at 11:00; and a second desk's run is the same card.
#[test]
fn call_wall_study() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let days = drift::gap_sessions();
    let last = days.len() - 1;
    let spec = call_wall_spec();
    let study = |desk: &str| {
        let (code, ran) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/studies/run"),
            &spec.to_string(),
        );
        assert_eq!(code, 200, "{ran}");
        (
            ran["id"].as_str().unwrap().to_owned(),
            ended(&kernel, desk, &ran),
        )
    };
    let (id, card) = study(&desk);

    // [net > 0, net <= 0]: crossings, and those that fall back; each counted one's move.
    let closes = gap_closes(&kernel);
    let (mut crossed, mut fell) = ([0_u64; 2], [0_u64; 2]);
    let mut moves = Vec::new();
    for (i, session) in closes.iter().enumerate() {
        match drift::crossing(i) {
            Some(c) if c.n != drift::LATE_CROSSING => {
                let side = usize::from(!c.net_positive);
                crossed[side] += 1;
                fell[side] += u64::from(c.falls_back);
                moves.push(session[7] - session[1]);
            }
            _ => {}
        }
    }
    let rows = card["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{card}");
    let row = &rows[0];
    let pair = |tally: &Value| {
        (
            tally["n"].as_u64().unwrap(),
            tally["hits"].as_u64().unwrap(),
        )
    };
    assert_eq!(
        pair(&row["all"]),
        (crossed[0] + crossed[1], fell[0] + fell[1]),
        "{}",
        row["lead"]
    );

    let bin = |p: f64| (p / 0.25 + 1e-9).floor() as i64;
    let low = moves.iter().map(|&p| bin(p)).min().unwrap();
    let high = moves.iter().map(|&p| bin(p)).max().unwrap();
    let mut counts = vec![0_u64; (high - low + 1) as usize];
    for &p in &moves {
        counts[(bin(p) - low) as usize] += 1;
    }
    let distribution = &row["distribution"];
    let served: Vec<u64> = (distribution["counts"].as_array().unwrap().iter())
        .map(|c| c.as_u64().unwrap())
        .collect();
    assert_eq!(served, counts, "{distribution}");
    assert_eq!(distribution["from"].as_f64(), Some(low as f64 * 0.25));
    assert_eq!(distribution["base"].as_array().unwrap().len(), counts.len());

    let paths = &row["paths"];
    let lines = paths["lines"].as_array().unwrap();
    assert_eq!(lines.len() as u64, paths["n"].as_u64().unwrap(), "{paths}");
    let end = paths["quantiles"].as_array().unwrap().last().unwrap();
    let q = |k: usize| end[k].as_f64().unwrap();
    let ends: Vec<f64> = (lines.iter())
        .map(|line| {
            line["returns"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .as_f64()
                .unwrap()
        })
        .collect();
    let within = |lo: f64, hi: f64| ends.iter().filter(|&&e| lo <= e && e <= hi).count() as u64;
    assert_eq!(
        paths["inside"],
        json!([within(q(1), q(3)), within(q(0), q(4))]),
        "{paths}"
    );
    let lined: Vec<i64> = lines
        .iter()
        .map(|line| line["at"].as_i64().unwrap())
        .collect();

    let splits = card["splits"].as_array().unwrap();
    let sides = |k: usize| -> Vec<(bool, (u64, u64))> {
        (splits[k]["rows"].as_array().unwrap().iter())
            .map(|row| (row["above"].as_bool().unwrap(), pair(&row["all"])))
            .collect()
    };
    assert_eq!(
        sides(0),
        [
            (true, (crossed[0], fell[0])),
            (false, (crossed[1], fell[1]))
        ],
        "{}",
        splits[0]
    );
    assert_eq!(
        splits[0]["sides"],
        json!(["Positive gamma", "Negative gamma"])
    );
    let total = crossed[0] + crossed[1];
    // Every entry is the session's second bar, minute 5; FAKE's close is always above 0.
    for k in [1, 2] {
        let above = sides(k)[0];
        assert_eq!((above.0, above.1.0), (true, total), "{}", splits[k]);
    }

    let fake_5m = closes_5m(
        &kernel,
        "FAKE",
        drift::open_utc(days[0]),
        drift::close_utc(days[last]),
    );
    // FAKE's close of its 5m bar ending at `end`.
    let fake_at = |end: i64| {
        let (_, close) = fake_5m
            .iter()
            .find(|(at, _)| at + 300 == end)
            .unwrap_or_else(|| panic!("a FAKE 5m bar ending {end}"));
        *close
    };
    let near = &card["near"];
    assert_eq!(
        near["on"],
        json!([
            "regime",
            "distance to the wall",
            "time",
            "VIX",
            "overnight gap",
            "trend"
        ])
    );
    let near_days = near["days"].as_array().unwrap();
    assert_eq!(near_days.len(), 5, "{near}");
    let opens: Vec<i64> = (near_days.iter())
        .map(|day| day["open_utc"].as_i64().unwrap())
        .collect();
    let mut distinct = opens.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 5, "{opens:?}");
    let matched: Vec<u64> = (near_days.iter())
        .map(|day| day["matched"].as_u64().unwrap())
        .collect();
    assert!(matched.windows(2).all(|w| w[0] >= w[1]), "{matched:?}");
    let today_open = drift::open_utc(days[last]);
    for day in near_days {
        let at = day["at"].as_i64().unwrap();
        assert!(lined.contains(&at), "{day}");
        let open = day["open_utc"].as_i64().unwrap();
        assert_ne!(open, today_open, "{day}");
        let i = (days.iter())
            .position(|&d| drift::open_utc(d) == open)
            .expect("a planted session");
        let f = |k: usize| day["features"][k].as_f64().unwrap();
        assert_eq!(f(2), 5.0, "{day}");
        assert_eq!(f(3), fake_at(at + 300), "{day}");
        let gap = drift::gap_price(i, 0) / drift::gap_price(i - 1, 390) - 1.0;
        assert!((f(4) - gap).abs() < 1e-4, "{day}: gap {gap}");
    }

    let today = &near["today"];
    assert_eq!(today["open_utc"].as_i64(), Some(today_open), "{today}");
    let line = today["line"].as_array().unwrap();
    let minutes = (drift::FORMING_MINUTES - 5) as f64;
    assert_eq!(line.last().unwrap()[0].as_f64(), Some(minutes), "{today}");
    let f = |k: usize| today["features"][k].as_f64().unwrap();
    assert_eq!(f(2), minutes, "{today}");
    assert_eq!(
        f(3),
        fake_at(today_open + drift::FORMING_MINUTES * 60),
        "{today}"
    );
    let forming = &closes[last];
    let wall_today = drift::levels(last).call_wall;
    assert!((f(1) - (forming[17] - wall_today)).abs() < 0.006, "{today}");
    assert!(
        (f(5) - (forming[17] / forming[5] - 1.0)).abs() < 1e-4,
        "{today}"
    );

    // The forming session crossed its wall inside the span: today's entry, and the bands its offsets 0..=6 read.
    let forming = paths["today"].as_object().expect("a forming entry");
    assert_eq!(
        forming["symbol"],
        format!("equity:{}", drift::GAP),
        "{paths}"
    );
    let bands = super::reference::table(
        &kernel,
        &format!("/get/taji.paths?symbols=equity:{}&study={id}", drift::GAP),
    );
    assert_eq!(bands.len(), 7, "{paths}");

    let (code, made) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "again"}).to_string(),
    );
    assert_eq!(code, 200, "{made}");
    let again = study(made["desk"].as_str().unwrap()).1;
    assert_eq!(again, card);
}

/// The agent's market buy of one FAKE, staged on the sim row.
const STAGE: &str = r#"{"symbol":"equity:FAKE","side":"buy","qty":1,"order_type":"market","price":"100.00","spot":"100.00"}"#;

/// `taji_sim`'s approvals turned on, so an order the agent places parks.
pub(super) fn approvals_on(kernel: &Kernel) {
    let (code, row) = kernel.json(
        "POST",
        "/verb/link/accounts/taji_sim/approvals",
        r#"{"on":true}"#,
    );
    assert_eq!(code, 200, "{row}");
}

/// The approval the agent's place of its draft of [`STAGE`] parks, read,
/// then withdrawn under `agent`'s token, the kernel's token as it was after:
/// an account holds five.
pub(super) fn place_and_decline(kernel: &mut Kernel, agent: &str) -> Value {
    kernel.rest_holding(agent, |kernel| {
        let (code, staged) = kernel.json("POST", "/verb/trading/taji_sim/draft/stage", STAGE);
        assert_eq!(code, 200, "{staged}");
        let place = json!({ "rev": staged["rev"] }).to_string();
        let (code, said) = kernel.json("POST", "/verb/trading/taji_sim/draft/place", &place);
        assert_eq!(code, 202, "{said}");
        let id = said["approval"].as_str().unwrap();
        let (code, held) = kernel.json("GET", &format!("/read/approvals/{id}"), "");
        assert_eq!(code, 200, "{held}");
        let declined = kernel.json("POST", &format!("/verb/approvals/{id}/decline"), "");
        assert_eq!(declined.0, 200, "{}", declined.1);
        held
    })
}

/// A Desk custom the agent's token reads (`get/indicators` of its binding,
/// `GET /` with it bound, a playbook run's table of it and that run's
/// read-back) is listed with its badge on the approval of the agent's next
/// order, and on no later one; a page's read marks nothing; the held decision
/// is the same with marks and without.
#[test]
fn origin() {
    let mut kernel = super::rest::bundled(|command| {
        command
            .env("TAJI_SYMBOL", "equity:FAKE")
            .env("TAJI_TIMEFRAME", "1m");
    });
    let desk = first_desk(&kernel);
    let chart = format!("desk/{desk}/chart");
    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": super::indicators::script("") }),
    );
    assert_eq!(code, 200, "{said}");
    let binding = &*bind(&kernel, &chart, "close_line", json!({}));
    approvals_on(&kernel);

    let full = kernel.token.clone();
    let agent = kernel.rest_agent_token();
    let page = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/open", "{}").1,
    ));
    let place = |kernel: &mut Kernel| place_and_decline(kernel, &agent);
    let read = |kernel: &mut Kernel, token: &str| {
        kernel.token = token.to_string();
        super::indicators::drawn(kernel, &chart, binding);
        kernel.token = full.clone();
    };

    read(&mut kernel, &page);
    let unread = place(&mut kernel);
    assert_eq!(unread["origin"], json!([]), "{unread}");

    read(&mut kernel, &agent);
    let read_first = place(&mut kernel);
    let said = "Read close_line@1, written on this desk: untested";
    assert_eq!(
        read_first["origin"],
        json!([{
            "origin": "yours",
            "name": "close_line@1",
            "badge": {"tested": false, "text": "untested", "study": null, "at_utc": null},
            "lead": "Read close_line@1, written on this desk: ",
            "said": said,
            "reach": null,
        }]),
        "{read_first}"
    );
    let next = place(&mut kernel);
    assert_eq!(next["origin"], json!([]), "{next}");

    kernel.token = agent.clone();
    assert_eq!(kernel.ask("GET", "/", "").unwrap().0, 200);
    kernel.token = full.clone();
    let rooted = place(&mut kernel);
    assert_eq!(rooted["origin"][0]["said"], said, "{rooted}");

    let recipe = json!({"steps": [{"table": {"universe": {"list": ["equity:FAKE"]},
                                             "columns": [{"plot": "close_line@1"}],
                                             "timeframe": "1m"}}]});
    let run = |kernel: &mut Kernel, token: &str| {
        kernel.token = token.to_string();
        let (code, mut ran) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/playbooks/run"),
            &json!({ "recipe": recipe }).to_string(),
        );
        assert_eq!(code, 200, "{ran}");
        let path = format!(
            "/read/desk/{desk}/playbooks/runs/{}",
            ran["id"].as_str().unwrap()
        );
        // The wasm compile can outlast the run's answer wait.
        if ran["table"].is_null() {
            ran = kernel.settled("the run's table", || {
                Some(kernel.json("GET", &path, "").1).filter(|ran| !ran["table"].is_null())
            });
        }
        kernel.token = full.clone();
        let origin = &ran["table"]["columns"][0]["origin"]["name"];
        assert_eq!(origin, "close_line@1", "{ran}");
        path
    };
    let back = run(&mut kernel, &page);
    let unran = place(&mut kernel);
    assert_eq!(unran["origin"], json!([]), "{unran}");
    run(&mut kernel, &agent);
    let ran = place(&mut kernel);
    assert_eq!(ran["origin"][0]["said"], said, "{ran}");
    kernel.token = agent.clone();
    assert_eq!(kernel.ask("GET", &back, "").unwrap().0, 200);
    kernel.token = full.clone();
    let read_back = place(&mut kernel);
    assert_eq!(read_back["origin"][0]["said"], said, "{read_back}");

    let decision = |held: &Value| {
        [
            "route", "body", "account", "summary", "state", "why", "agent",
        ]
        .map(|field| held[field].to_string())
        .join("\n")
    };
    for held in [&read_first, &next, &rooted, &unran, &ran, &read_back] {
        assert_eq!(decision(held), decision(&unread));
    }
}

/// Each Desk's id, in the list's order.
fn desk_ids(kernel: &Kernel) -> Vec<String> {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    (desks.as_array().unwrap().iter())
        .map(|desk| desk["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Each entry of the desks directory, by name.
fn desk_dirs(kernel: &Kernel) -> std::collections::BTreeSet<String> {
    let root = kernel.root.path().join("state").join("desks");
    (std::fs::read_dir(root).unwrap().map(Result::unwrap))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// The active Desk's id.
fn active(kernel: &Kernel) -> String {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let row = (desks.as_array().unwrap().iter()).find(|desk| desk["active"] == true);
    row.unwrap_or_else(|| panic!("{desks}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What a refused or dry `desks/new` must leave as it was: each Desk's id,
/// the desks directory's entries and the active Desk.
fn held(kernel: &Kernel) -> (Vec<String>, std::collections::BTreeSet<String>, String) {
    (desk_ids(kernel), desk_dirs(kernel), active(kernel))
}

/// The id a pane of `kind` in the layout read names at `pointer` in its props.
fn tool(layout: &Value, kind: &str, pointer: &str) -> String {
    (layout["panes"].as_array().unwrap().iter())
        .find(|pane| pane["kind"] == kind)
        .and_then(|pane| pane["props"].pointer(pointer)?.as_str())
        .unwrap_or_else(|| panic!("{kind}: {layout}"))
        .to_owned()
}

/// The stored table `id` once its first compute lands.
fn computed(kernel: &Kernel, desk: &str, id: &str) -> Value {
    kernel.settled(&format!("table {id}'s first compute"), || {
        let (code, stored) = kernel.json("GET", &format!("/read/desk/{desk}/tables/{id}"), "");
        assert_eq!(code, 200, "{stored}");
        (stored["computed_utc"].as_i64() > Some(0)).then_some(stored)
    })
}

/// `recipe` as the kernel's canonical type, so a figure compares by value.
fn typed(recipe: &Value) -> taji::recipe::Recipe {
    serde_json::from_value(recipe.clone()).unwrap_or_else(|e| panic!("{e}: {recipe}"))
}

/// The kernel's label for [`recipe`]'s table column, which a read states.
const LABEL: &str = "2 symbols: Last · Last";

/// A recipe over two symbols, canonical and fully stated: a chart with a
/// custom bound, a table tool ranked and a study on its rank in two panes,
/// an alert and a watchlist column on the table, and a saved playbook.
fn recipe(universe: &[String]) -> Value {
    json!({
        "layouts": [{"name": "Main", "tree": {"split": {"dir": "col", "at": 14,
            "a": {"stack": {"panes": [{"kind": "chart", "symbol": universe[0], "timeframe": "D",
                "indicators": [{"definition": "mine", "params": {}, "visible": true}]}],
                "active": 0}},
            "b": {"stack": {"panes": [
                {"kind": "taji.table", "props": {"source": {"table": "t"}}},
                {"kind": "taji.card", "props": {"study": "record", "table": "t"}}],
                "active": 0}}}}}],
        "active": 0,
        "tools": [
            {"table": {"as": "t", "universe": {"list": universe}, "columns": ["last"]}},
            {"rank": {"of": "t", "weights": {"last": 1.0}}},
            {"study": {"as": "record", "events": {"rank": "t", "top": 1, "each": "week"},
                       "measure": "forward", "horizons": [5], "from_utc": 1_767_225_600}},
        ],
        "customs": [{"name": "mine", "source": include_str!("../../../taji-script/examples/ma_src.rs")}],
        "alerts": [{"symbol": universe[0], "when": "below", "price": 1000.0, "session": "regular",
                    "of": {"tool": {"table": "t", "column": "last", "label": LABEL}},
                    "trigger": "once", "expires_utc": null, "message": "", "name": null,
                    "notify": {"schedule": "24/7", "sound": true, "sound_secs": 0, "toast": true}}],
        "watchlist": [{"symbol": universe[0]}],
        "watchlists": {"columns": [{"tool": {"table": "t", "column": "last", "label": LABEL}}]},
        "playbooks": [{"id": "lasts", "question": "What did each close at?", "params": {},
            "steps": [{"table": {"as": "t", "universe": {"list": universe}, "columns": ["last"]}}],
            "card": null, "when": "Asked for closes.", "say": "Each last.", "never": "A target.",
            "keep": "The table.", "desk": null}],
    })
}

/// The playbook `highest` over `universe`, whose `## Desk` is one table pane
/// on its step's table, `$symbols` defaulting to `universe`.
fn highest(universe: &[String]) -> Value {
    json!({"id": "highest", "question": "Which is highest?",
        "params": {"symbols": {"default": universe}},
        "steps": [{"table": {"as": "t", "universe": {"list": "$symbols"}, "columns": ["last"]}}],
        "when": "Asked which is highest.", "say": "Each last.", "never": "A target.",
        "keep": "The table.",
        "desk": {"layouts": [{"name": "Main", "tree": {"stack": {"panes": [
            {"kind": "taji.table", "props": {"source": {"table": "t"}}}]}}}]}})
}

/// A desk built from a recipe sent canonical and fully stated answers it as
/// built and reads back equal to both, its saved playbook among it, its
/// tools computed by the first pass, and becomes active, as one built from
/// a saved playbook's `## Desk` does; a bad recipe, a dry run and a build
/// on an unwritable desks directory leave the Desks, their directories and
/// the active Desk as they were.
#[test]
fn desk() {
    let kernel = boot();
    let universe = &symbols()[..2];
    let recipe = recipe(universe);
    let new = |body: Value| kernel.json("POST", "/verb/desks/new", &body.to_string());
    let before = held(&kernel);
    let was = before.2.clone();
    let unchanged = || assert_eq!(held(&kernel), before);

    let mut bad = recipe.clone();
    bad["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"][0]["props"]["source"]["table"] =
        json!("u");
    bad["tools"][0]["table"]["columns"] = json!([{"statistic": "nope"}]);
    let (code, refused) = new(json!({"name": "Bad", "recipe": bad}));
    assert_eq!(
        (code, &refused["error"]),
        (400, &json!("bad_recipe")),
        "{refused}"
    );
    let reason = refused["reason"].as_str().unwrap();
    for path in ["layouts[0].pane[1]: no table tool u", "tools.t: "] {
        assert!(reason.contains(path), "{path}: {reason}");
    }
    unchanged();

    let (code, dry) = new(json!({"name": "Dry", "recipe": recipe, "dry": true}));
    assert_eq!(code, 200, "{dry}");
    assert_eq!((&dry["desk"], &dry["path"]), (&Value::Null, &Value::Null));
    assert_eq!(typed(&dry["recipe"]), typed(&recipe), "{dry}");
    assert!(!dry["items"].as_array().unwrap().is_empty(), "{dry}");
    unchanged();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let root = kernel.root.path().join("state").join("desks");
        let mode = |mode| std::fs::set_permissions(&root, std::fs::Permissions::from_mode(mode));
        for body in [
            json!({"name": "Unwritable", "instructions": "Read me."}),
            json!({"name": "Unwritable", "recipe": recipe}),
        ] {
            mode(0o555).unwrap();
            let (code, refused) = new(body);
            mode(0o755).unwrap();
            assert_eq!((code, &refused["error"]), (500, &json!("io")), "{refused}");
            unchanged();
        }
    }

    let (code, built) = new(json!({"name": "Built", "recipe": recipe}));
    assert_eq!(code, 200, "{built}");
    let desk = built["desk"].as_str().unwrap().to_owned();
    assert_eq!(active(&kernel), desk);
    assert_eq!(typed(&built["recipe"]), typed(&recipe), "{built}");
    let (code, read) = kernel.json("GET", &format!("/read/desk/{desk}/recipe"), "");
    assert_eq!(code, 200, "{read}");
    assert_eq!(typed(&read["recipe"]), typed(&recipe), "{read}");

    let (code, layout) = kernel.json("GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let table = computed(
        &kernel,
        &desk,
        &tool(&layout, "taji.table", "/source/table"),
    );
    assert_eq!(table["rows"].as_array().unwrap().len(), 2, "{table}");

    // A playbook saved on the first Desk builds its `## Desk`, its steps the
    // tools, `$symbols` bound to its default.
    let saved = highest(universe);
    let write = format!("/verb/desk/{was}/playbooks/write");
    let (code, written) = kernel.json("POST", &write, &saved.to_string());
    assert_eq!(code, 200, "{written}");
    let (code, played) = new(json!({"name": "Played", "playbook": {"id": "highest", "desk": was}}));
    assert_eq!(code, 200, "{played}");
    assert_eq!(active(&kernel), played["desk"].as_str().unwrap());
    assert_eq!(
        played["recipe"]["tools"],
        json!([{"table": {"as": "t", "universe": {"list": universe}, "columns": ["last"]}}]),
        "{played}"
    );
}

/// How far ahead of the planted cross a live alert test's clock starts, once
/// its setup is done and its watches judged.
const LEAD_S: i64 = 1;

/// [`boot`] on a clock standing still at `at`, UTC seconds, until [`start`].
fn boot_from(at: i64) -> Kernel {
    let pin = jiff::Timestamp::from_second(at).unwrap();
    boot_with(tempfile::tempdir().unwrap(), |command| {
        command.env("TAJI_CLOCK", format!("{pin}@ready"));
    })
}

/// Starts `kernel`'s clock, standing at `at`; the kernel's now, give or take
/// the verb's answer.
fn start(kernel: &Kernel, at: i64) -> impl Fn() -> i64 {
    let (code, started) = kernel.json("POST", "/verb/clock/start", "");
    assert_eq!(code, 200, "{started}");
    let started = Instant::now();
    move || at + started.elapsed().as_secs() as i64
}

/// The Desk's watch `id` as the Alerts list reads it.
fn watch(kernel: &Kernel, desk: &str, id: &str) -> Value {
    let (code, rows) = kernel.json("GET", &format!("/read/desk/{desk}/watches"), "");
    assert_eq!(code, 200, "{rows}");
    (rows.as_array().unwrap().iter())
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} in {rows}"))
}

/// An alert on `fake.levels`' call wall on FAKE's live 1m bars: judged on
/// the session's first row, its wall over the quote, it fires once on the
/// minute the planted second row is knowable by, its wall under it, and its
/// note names the operand and its badge.
#[test]
fn product_alert() {
    let at = drift::LIVE_CROSS - LEAD_S;
    let kernel = boot_from(at);
    let desk = first_desk(&kernel);
    let [first, second] = drift::live_levels();
    let (code, added) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/watches/add"),
        &json!({"symbol": "equity:FAKE", "when": "crosses", "of": "price",
                "price": {"product": {"name": "fake.levels", "column": "call_wall"}},
                "interval": "1m", "session": "regular"})
        .to_string(),
    );
    assert_eq!(code, 200, "{added}");
    let id = added["id"].as_str().unwrap();
    let level = |row: &Value| row["level"].as_f64().unwrap_or(f64::NAN);
    let deadline = Instant::now() + kernel::HANG;
    loop {
        let row = watch(&kernel, &desk, id);
        if (level(&row) - first.call_wall).abs() < 0.006 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "not judged on the first row: {row}"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    let now = start(&kernel, at);
    let row = loop {
        let row = watch(&kernel, &desk, id);
        if !row["fires"].as_array().unwrap().is_empty() {
            break row;
        }
        assert!(now() < drift::LIVE_CROSS + 30, "{row}");
        std::thread::sleep(Duration::from_millis(250));
    };
    assert_eq!(row["state"], "triggered", "{row}");
    let fires = row["fires"].as_array().unwrap();
    assert_eq!(fires.len(), 1, "{row}");
    assert!(
        fires[0]["at_utc"].as_i64().unwrap() >= drift::LIVE_CROSS,
        "{row}"
    );
    assert!((level(&row) - second.call_wall).abs() < 0.006, "{row}");

    let (code, notes) = kernel.json("GET", &format!("/read/desk/{desk}/notes"), "");
    assert_eq!(code, 200, "{notes}");
    let note = (notes.as_array().unwrap().iter())
        .find(|note| note["author"] == format!("watch:{id}"))
        .unwrap_or_else(|| panic!("{notes}"));
    let label = row["price"]["product"]["label"].as_str().unwrap();
    assert_eq!(label, "Call wall", "{row}");
    assert_eq!(
        note["text"],
        format!(
            "{}: {} · {label}: untested",
            row["message"].as_str().unwrap(),
            drift::LIVE_SPOT
        ),
        "{note}"
    );
}

/// The stored table `id` as `kernel` reads it.
fn table(kernel: &Kernel, desk: &str, id: &str) -> Value {
    let (code, table) = kernel.json("GET", &format!("/read/desk/{desk}/tables/{id}"), "");
    assert_eq!(code, 200, "{table}");
    table
}

/// A `{tool}` alert on a 1m table of FAKE's last close fires at the first
/// recompute its bound holds at, which no pane shows any more; one holding
/// when it is added fires neither then nor at a recompute that leaves it
/// holding; nor does one on a planted table, never computed, fire at its
/// first compute.
#[test]
fn tool_alert() {
    let at = drift::LIVE_CROSS - LEAD_S;
    let kernel = boot_from(at);
    let desk = first_desk(&kernel);
    let recipe = json!({"steps": [{"table": {"universe": {"list": ["equity:FAKE"]},
                                             "columns": ["last"], "timeframe": "1m"}}]});
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({"recipe": recipe}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let kept = ran["table"]["id"].as_str().unwrap();
    let first = table(&kernel, &desk, kept);
    let last = first["rows"][0]["cells"][0]["value"].as_f64().unwrap();

    // A table as a Desk's build plants it: stored, never computed.
    let (code, built) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "Built", "recipe": {
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                {"kind": "taji.table", "props": {"source": {"table": "t"}}}]}}}],
            "tools": [{"table": {"as": "t", "universe": {"list": ["equity:FAKE"]},
                                 "columns": ["last"], "timeframe": "1m"}}]}})
        .to_string(),
    );
    assert_eq!(code, 200, "{built}");
    let built_desk = built["desk"].as_str().unwrap().to_owned();
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{built_desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let planted = tool(&layout, "taji.table", "/source/table");

    let above = |desk: &str, table: &str, price: f64| {
        let (code, added) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/watches/add"),
            &json!({"symbol": "equity:FAKE", "when": "above", "price": price,
                    "of": {"tool": {"table": table, "column": "last"}}})
            .to_string(),
        );
        assert_eq!(code, 200, "{added}");
        added["id"].as_str().unwrap().to_string()
    };
    // FAKE's 1m closes rise a cent a minute inside the hour.
    let rises = above(&desk, kept, last + 0.005);
    let holds = above(&desk, kept, 0.0);
    let seeded = above(&built_desk, &planted, 0.0);
    let (code, closed) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/layout/close_pane"),
        &json!({"pane_id": ran["view"]["pane"]}).to_string(),
    );
    assert_eq!(code, 200, "{closed}");

    // A poll's first judgement of a watch sets its `spot`.
    for (desk, id) in [(&desk, &rises), (&desk, &holds), (&built_desk, &seeded)] {
        kernel.settled(&format!("{id} judged"), || {
            watch(&kernel, desk, id)["spot"].is_number().then_some(())
        });
    }
    let now = start(&kernel, at);

    let fires = |desk: &str, id: &str| watch(&kernel, desk, id)["fires"].as_array().unwrap().len();
    while fires(&desk, &rises) == 0 {
        assert!(
            now() < drift::LIVE_CROSS + 30,
            "{}",
            watch(&kernel, &desk, &rises)
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    let again = table(&kernel, &desk, kept);
    assert!(
        again["computed_utc"].as_i64() > first["computed_utc"].as_i64(),
        "{again}"
    );
    assert!(again["rows"][0]["cells"][0]["value"].as_f64() > Some(last + 0.005));
    let computed = table(&kernel, &built_desk, &planted);
    assert!(computed["computed_utc"].as_i64() > Some(0), "{computed}");
    assert_eq!(fires(&desk, &rises), 1);
    assert_eq!(fires(&desk, &holds), 0);
    assert_eq!(fires(&built_desk, &seeded), 0);
}

/// A watchlist with a `fake.levels` call wall column and a stored table's
/// `last` column, of FAKE alone: each listed symbol's product cell is its
/// newest row knowable now, its tool cell its row of the table; null, never
/// zero, where there is no row.
#[test]
fn watch_columns() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let gap = format!("equity:{}", drift::GAP);
    let recipe =
        json!({"steps": [{"table": {"universe": {"list": ["equity:FAKE"]}, "columns": ["last"]}}]});
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({"recipe": recipe}).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let table = &ran["table"];
    let last = &table["rows"][0]["cells"][0];
    assert!(last["value"].is_number(), "{table}");
    let listed = [gap.as_str(), "equity:FAKE", "equity:FAKE00"];
    let verb = |verb: &str, body: Value| {
        let path = format!("/verb/desk/{desk}/watchlist/{verb}");
        let (code, said) = kernel.json("POST", &path, &body.to_string());
        assert_eq!(code, 200, "{verb}: {said}");
    };
    verb("clear", json!({}));
    for symbol in listed {
        verb("add", json!({"symbol": symbol}));
    }
    verb(
        "set",
        json!({"columns": [
            {"product": {"name": "fake.levels", "column": "call_wall"}},
            {"tool": {"table": table["id"], "column": "last"}},
        ]}),
    );

    let rows = kernel.settled("the watchlist's added columns", || {
        let (code, list) = kernel.json("GET", &format!("/read/desk/{desk}/watchlist"), "");
        assert_eq!(code, 200, "{list}");
        let rows = list["rows"].as_array().unwrap().clone();
        rows[0]["added"][0].is_object().then_some(rows)
    });
    let symbols: Vec<&str> = rows.iter().map(|r| r["symbol"].as_str().unwrap()).collect();
    assert_eq!(symbols, listed);
    let newest = [
        drift::levels(drift::gap_sessions().len() - 1),
        drift::live_levels()[1],
    ];
    for (row, levels) in rows.iter().zip(newest) {
        let cell = &row["added"][0];
        assert_eq!(cell["at_utc"], levels.knowable_utc, "{row}");
        let wall = cell["value"].as_f64().unwrap();
        assert!((wall - levels.call_wall).abs() < 0.006, "{row}");
    }
    assert_eq!(rows[2]["added"][0], Value::Null, "{}", rows[2]);
    assert_eq!(rows[1]["added"][1], *last, "{}", rows[1]);
    for row in [&rows[0], &rows[2]] {
        assert_eq!(row["added"][1], Value::Null, "{row}");
    }
}

/// A study whose trigger names an indicator without its `params` is
/// refused with that fault, never replayed as a price.
#[test]
fn a_trigger_missing_params_is_refused() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let symbol = format!("equity:{}", drift::symbol(0));
    let spec = json!({
        "events": {"trigger": {"symbol": symbol, "when": "crosses_up",
                               "of": {"indicator": {"name": "rsi", "plot": "rsi"}},
                               "price": 3, "interval": "D", "session": "regular"},
                   "symbols": [symbol], "timeframe": "D"},
        "horizons": [5],
    });
    let (code, said) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/studies/run"),
        &spec.to_string(),
    );
    assert_eq!(code, 400, "{said}");
    assert!(
        said.to_string().contains("missing field `params`"),
        "{said}"
    );
}

/// A built-in's badge reads `untested`, and still does once a study naming
/// it is cancelled; once one ends `done` with a card, it reads that study's
/// `tested on <symbols>, <trigger words>: <lead>: <verdict>`.
#[test]
fn badge() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let path = format!("/read/desk/{desk}/badge?indicator=rsi");
    let badge = || {
        let (code, badge) = kernel.json("GET", &path, "");
        assert_eq!(code, 200, "{badge}");
        badge
    };
    let untested = json!({"tested": false, "text": "untested", "study": null, "at_utc": null});
    assert_eq!(badge(), untested);
    let days = drift::sessions();
    let run = |symbols: &[String]| {
        let rsi = json!({"indicator": {"name": "rsi", "params": {"length": 14}, "plot": "rsi"}});
        let spec = json!({
            "events": {"trigger": {"symbol": symbols[0], "when": "crosses_up", "of": rsi,
                                   "price": 50, "interval": "D", "session": "regular"},
                       "symbols": symbols, "timeframe": "D"},
            "horizons": [5],
            "from_utc": drift::open_utc(days[0]),
            "to_utc": drift::close_utc(days[days.len() - 1]),
        });
        let (code, ran) = kernel.json(
            "POST",
            &format!("/verb/desk/{desk}/studies/run"),
            &spec.to_string(),
        );
        assert_eq!(code, 200, "{ran}");
        ran
    };
    let planted = format!("equity:{}", drift::symbol(0));

    let slow = run(&[format!("equity:{}", drift::SLOW), planted.clone()]);
    assert_eq!(slow["state"], "running", "{slow}");
    let study = format!("/desk/{desk}/studies/{}", slow["id"].as_str().unwrap());
    let (code, said) = kernel.json("POST", &format!("/verb{study}/cancel"), "");
    assert_eq!(code, 200, "{said}");
    release(&kernel);
    let ran = kernel.settled("the slow study ended", || {
        let (code, ran) = kernel.json("GET", &format!("/read{study}"), "");
        assert_eq!(code, 200, "{ran}");
        (ran["state"] != "running").then_some(ran)
    });
    assert_eq!(ran["state"], "cancelled", "{ran}");
    assert_eq!(badge(), untested);

    let done = run(std::slice::from_ref(&planted));
    let card = ended(&kernel, &desk, &done);
    let row = &card["rows"][0];
    let tested = badge();
    assert_eq!(
        (&tested["tested"], &tested["study"]),
        (&json!(true), &done["id"]),
        "{tested}"
    );
    let text = tested["text"].as_str().unwrap();
    assert!(
        text.starts_with(&format!("tested on {planted}, ")),
        "{text}"
    );
    let found = format!(
        ": {}: {}",
        row["lead"].as_str().unwrap(),
        row["verdict"].as_str().unwrap()
    );
    assert!(text.ends_with(&found), "{text} ends {found}");
}

/// The catalog lists every kind a desk is composed of, each row with its
/// readiness and, where it takes words, their schema; `kind` keeps those
/// kinds' rows and `q` the ten best sharing a word with it.
#[test]
fn catalog() {
    let kernel = boot();
    let read = |query: &str| {
        let (code, rows) = kernel.json("GET", &format!("/read/catalog{query}"), "");
        assert_eq!(code, 200, "{query}: {rows}");
        rows["rows"].as_array().unwrap().clone()
    };
    let all = read("");
    for kind in ["pane", "layer", "indicator", "product", "playbook"] {
        let rows: Vec<&Value> = all.iter().filter(|row| row["kind"] == kind).collect();
        assert!(!rows.is_empty(), "no {kind} row");
        for row in &rows {
            assert!(row["readiness"].is_array(), "{row}");
        }
        if kind != "pane" {
            for row in &rows {
                assert!(row["schema"].is_object(), "{row}");
            }
        }
    }
    let table = (all.iter()).find(|row| row["kind"] == "pane" && row["id"] == "taji.table");
    assert!(table.unwrap()["schema"].is_object(), "{table:?}");

    let narrowed = read("?kind=pane,playbook");
    assert_eq!(
        narrowed.len(),
        (all.iter())
            .filter(|row| row["kind"] == "pane" || row["kind"] == "playbook")
            .count()
    );
    assert!(
        (narrowed.iter()).all(|row| row["kind"] == "pane" || row["kind"] == "playbook"),
        "{narrowed:?}"
    );
    let found = read("?q=earnings");
    assert!((1..=10).contains(&found.len()), "{found:?}");
    assert!(
        (found.iter()).any(|row| row["kind"] == "playbook" && row["id"] == "earnings-season"),
        "{found:?}"
    );
    let (code, refused) = kernel.json("GET", "/read/catalog?kind=nope", "");
    assert_eq!(
        (code, &refused["error"]),
        (400, &json!("bad_ask")),
        "{refused}"
    );
}

/// A recipe posted `dry` answers every item's state and sentence with who
/// is asked and who would serve: the chart ready on `fake`, the details pane
/// short of `details`, which only providers unlinked or off would serve; it
/// builds and frames nothing.
#[test]
fn desk_dry() {
    let kernel = boot();
    let mut recipe = recipe(&symbols()[..2]);
    let stack = &mut recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
    stack
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "details"}));
    let was = held(&kernel);
    let fence = first_desk(&kernel);
    let mut feed = super::stream::open(&kernel, "/ws/live", json!({}));
    super::stream::until(&mut feed, "hello", |(h, _)| h["type"] == "hello");

    let (code, dry) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "Dry", "recipe": recipe, "dry": true}).to_string(),
    );
    assert_eq!(code, 200, "{dry}");
    assert_eq!((&dry["desk"], &dry["path"]), (&Value::Null, &Value::Null));
    assert!(dry["text"].is_string(), "{dry}");
    let items = dry["items"].as_array().unwrap();
    for item in items {
        assert!(
            ["ready", "no_data", "not_built"].contains(&item["state"].as_str().unwrap()),
            "{item}"
        );
        assert!(!item["sentence"].as_str().unwrap().is_empty(), "{item}");
        for need in item["needs"].as_array().unwrap() {
            assert!(
                need["asks"].is_array() && need["would"].is_array(),
                "{need}"
            );
        }
    }
    let asks = |item: &Value, who: &str| {
        (item["needs"].as_array().unwrap().iter())
            .any(|need| (need["asks"].as_array().unwrap().iter()).any(|p| p == who))
    };
    let ready = (items.iter()).find(|item| item["state"] == "ready" && asks(item, "fake"));
    assert!(ready.is_some(), "no ready item asking fake: {dry}");
    let short = (items.iter()).find(|item| {
        item["state"] == "no_data"
            && (item["needs"].as_array().unwrap().iter())
                .any(|need| !need["would"].as_array().unwrap().is_empty())
    });
    assert!(
        short.is_some(),
        "no no_data item naming who would serve: {dry}"
    );
    assert_eq!(held(&kernel), was);

    // A watchlist add after it fences the feed: no frame before its own
    // names the Desks or the active one.
    let (code, fenced) = kernel.json(
        "POST",
        &format!("/verb/desk/{fence}/watchlist/add"),
        r#"{"symbol":"equity:FAKE"}"#,
    );
    assert_eq!(code, 200, "{fenced}");
    let seq = fenced["seq"].as_u64().unwrap();
    super::stream::until(&mut feed, "the add's frame", |(h, _)| {
        if h["type"] != "changed" {
            return false;
        }
        for path in h["paths"].as_array().unwrap() {
            assert!(
                path["path"] != "desks" && path["path"] != "ui/active",
                "a dry run framed {h}"
            );
        }
        h["seq"].as_u64().is_some_and(|s| s >= seq)
    });
}

/// A recipe holding a pane of a `<plugin>.<word>` kind no plugin holds
/// builds; the layout read gives that pane `not_built` and its sentence.
#[test]
fn desk_not_built() {
    let kernel = boot();
    let recipe = json!({"layouts": [{"name": "Main", "tree": {"stack": {"panes": [
        {"kind": "chart", "symbol": "equity:FAKE", "timeframe": "D"},
        {"kind": "acme.flow"}]}}}]});
    let (code, built) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "Unheld", "recipe": recipe}).to_string(),
    );
    assert_eq!(code, 200, "{built}");
    let desk = built["desk"].as_str().unwrap();
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let pane = (layout["panes"].as_array().unwrap().iter())
        .find(|pane| pane["kind"] == "acme.flow")
        .unwrap_or_else(|| panic!("{layout}"));
    assert_eq!(
        (&pane["state"], &pane["sentence"]),
        (&json!("not_built"), &json!("Not built: no pane acme.flow")),
        "{pane}"
    );
}

/// Every shipped playbook with a `## Desk`, posted `dry` at its defaults,
/// has no item `not_built`.
#[test]
fn shipped_desks() {
    let kernel = boot();
    let (code, rows) = kernel.json("GET", "/read/catalog?kind=playbook", "");
    assert_eq!(code, 200, "{rows}");
    let desks: Vec<&str> = (rows["rows"].as_array().unwrap().iter())
        .filter(|row| row["desk"] == true)
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert!(desks.contains(&"earnings-season"), "{rows}");
    for id in desks {
        let (code, dry) = kernel.json(
            "POST",
            "/verb/desks/new",
            &json!({"name": id, "playbook": {"id": id}, "dry": true}).to_string(),
        );
        assert_eq!(code, 200, "{id}: {dry}");
        let unbuilt: Vec<&Value> = (dry["items"].as_array().unwrap().iter())
            .filter(|item| item["state"] == "not_built")
            .collect();
        assert!(unbuilt.is_empty(), "{id}: {unbuilt:?}");
    }
}

/// The earnings-season desk built from its playbook at [`earnings_params`]:
/// its table and record compute, and its recipe reads back equal to the
/// answer's.
#[test]
fn earnings_desk() {
    let kernel = boot_at(&last_evening());
    let params = earnings_params();
    let (code, built) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "Earnings", "playbook": {"id": "earnings-season", "params": params}})
            .to_string(),
    );
    assert_eq!(code, 200, "{built}");
    let desk = built["desk"].as_str().unwrap().to_owned();
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let table = computed(
        &kernel,
        &desk,
        &tool(&layout, "taji.table", "/source/table"),
    );
    assert_eq!(
        table["rows"].as_array().unwrap().len(),
        drift::SYMBOLS,
        "{table}"
    );
    let card = ended(
        &kernel,
        &desk,
        &json!({"id": tool(&layout, "taji.card", "/study")}),
    );
    assert!(card["rows"][0].is_object(), "{card}");
    let (code, read) = kernel.json("GET", &format!("/read/desk/{desk}/recipe"), "");
    assert_eq!(code, 200, "{read}");
    assert_eq!(typed(&read["recipe"]), typed(&built["recipe"]), "{read}");
}

/// A playbook saved with `playbooks/write` is a `yours` row of the Desk's
/// catalog, is carried by the Desk's recipe, and builds a second desk
/// holding its `## Desk`.
#[test]
fn playbook_write() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let universe = &symbols()[..2];
    let saved = highest(universe);
    let (code, written) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/write"),
        &saved.to_string(),
    );
    assert_eq!(code, 200, "{written}");

    let (code, rows) = kernel.json(
        "GET",
        &format!("/read/desk/{desk}/catalog?kind=playbook"),
        "",
    );
    assert_eq!(code, 200, "{rows}");
    let row = (rows["rows"].as_array().unwrap().iter()).find(|row| row["id"] == "highest");
    let row = row.unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(
        (&row["origin"], &row["desk"]),
        (&json!("yours"), &json!(true)),
        "{row}"
    );

    let (code, read) = kernel.json("GET", &format!("/read/desk/{desk}/recipe"), "");
    assert_eq!(code, 200, "{read}");
    let carried = (read["recipe"]["playbooks"].as_array().unwrap().iter())
        .find(|p| p["id"] == "highest")
        .unwrap_or_else(|| panic!("{read}"));
    for member in ["question", "steps"] {
        assert_eq!(carried[member], saved[member], "{member}");
    }
    let defaults = &carried["params"]["symbols"]["default"];
    assert_eq!(
        defaults, &saved["params"]["symbols"]["default"],
        "{carried}"
    );

    let (code, built) = kernel.json(
        "POST",
        "/verb/desks/new",
        &json!({"name": "Highest", "playbook": {"id": "highest", "desk": desk}}).to_string(),
    );
    assert_eq!(code, 200, "{built}");
    let second = built["desk"].as_str().unwrap();
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{second}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let table = computed(
        &kernel,
        second,
        &tool(&layout, "taji.table", "/source/table"),
    );
    assert_eq!(table["rows"].as_array().unwrap().len(), 2, "{table}");
}

/// [`recipe`] grown to six panes, posted five times while `is-this-real`
/// replays on every planted symbol: the median from request to answer is at
/// most 500 ms. On a miss it prints the split: check (the same recipe `dry`),
/// write (the custom's source to `DESK.md`, the first file and the last) and
/// build (the rest).
#[test]
#[ignore = "a duration measures the machine: generative_gate.sh m5 runs it"]
fn desk_budget() {
    const BUDGET: Duration = Duration::from_millis(500);
    let kernel = boot();
    let desk = first_desk(&kernel);
    let mut recipe = recipe(&symbols()[..2]);
    let stack = &mut recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
    for kind in ["calendar", "chain", "watchlist"] {
        stack.as_array_mut().unwrap().push(json!({"kind": kind}));
    }
    recipe["customs"][0] = json!({"name": "mine", "source": super::indicators::script("")});
    let running = || {
        let (code, listed) = kernel.json("GET", &format!("/read/desk/{desk}/studies"), "");
        assert_eq!(code, 200, "{listed}");
        (listed.as_array().unwrap().iter())
            .filter(|study| study["state"] == "running")
            .count()
    };
    let median = |mut spent: Vec<Duration>| {
        spent.sort();
        spent[spent.len() / 2]
    };
    let post = |body: Value| {
        let at = Instant::now();
        let (code, said) = kernel.json("POST", "/verb/desks/new", &body.to_string());
        let spent = at.elapsed();
        assert_eq!(code, 200, "{said}");
        (spent, said)
    };

    let (built, wrote, after) = std::thread::scope(|scope| {
        let ran = scope.spawn(|| {
            let (code, ran) = kernel.json(
                "POST",
                &format!("/verb/desk/{desk}/playbooks/is-this-real/run"),
                &json!({"params": rise(&symbols())}).to_string(),
            );
            assert_eq!(code, 200, "{ran}");
        });
        kernel.settled("is-this-real running", || (running() > 0).then_some(()));
        let (mut built, mut wrote) = (Vec::new(), Vec::new());
        for k in 0..5 {
            let (spent, said) = post(json!({"name": format!("Budget {k}"), "recipe": recipe,
                                            "instructions": "Budget."}));
            let path = std::path::PathBuf::from(said["path"].as_str().unwrap());
            let modified = |file: &str| {
                std::fs::metadata(path.join(file))
                    .unwrap()
                    .modified()
                    .unwrap()
            };
            let first = modified("indicators/mine/1.rs");
            wrote.push(modified("DESK.md").duration_since(first).unwrap());
            built.push(spent);
        }
        let after = running();
        ran.join().unwrap();
        (built, wrote, after)
    });
    let total = median(built.clone());
    println!("desk_budget: {built:?}, median {total:?}; {after} studies running after the last");
    if total > BUDGET {
        let checked = median(
            (0..5)
                .map(|_| post(json!({"name": "Dry", "recipe": recipe, "dry": true})).0)
                .collect(),
        );
        let wrote = median(wrote);
        println!(
            "desk_budget split: check {checked:?}, write {wrote:?}, build {:?}",
            total.saturating_sub(checked + wrote)
        );
    }
    assert!(total <= BUDGET, "{total:?} over {BUDGET:?}");
}

const RSI: &str = include_str!("../../../taji-script/examples/rsi.rs");
/// The last bar of `taji_script::fixture()`, the write's check: a custom
/// faulting only past it is stored.
const FIXTURE_END: i64 = 1_707_525_900;

/// [`boot_with`] on `root`, its clock standing after a session's close and
/// its chart on FAKE's 1m bars, so no row is forming.
fn charted(root: tempfile::TempDir) -> Kernel {
    boot_with(root, |command| {
        command
            .env("TAJI_CLOCK", "2026-11-13T22:00:00Z")
            .env("TAJI_SYMBOL", "equity:FAKE")
            .env("TAJI_TIMEFRAME", "1m");
    })
}

/// A custom whose `v` is the bar's close, running `body` first on each bar
/// `when` holds; `kept` is a field `body` may grow.
fn custom(when: &str, body: &str) -> String {
    format!(
        r#"use taji::*;

#[derive(Clone)]
pub struct X {{
    v: Plot,
    kept: Vec<Vec<f64>>,
}}

impl Indicator for X {{
    const NAME: &'static str = "X";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        X {{ v: d.plot("v", Kind::Line), kept: Vec::new() }}
    }}
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {{
        if {when} {{
            {body}
        }}
        out.set(self.v, bar.close);
    }}
}}

taji::export!(X);
"#
    )
}

/// The 1-based line and column of `mark`'s first appearance in `source`.
fn place(source: &str, mark: &str) -> Value {
    let (line, text) = (source.lines().enumerate())
        .find(|(_, text)| text.contains(mark))
        .unwrap();
    json!({"line": line + 1, "column": text.find(mark).unwrap() + 1})
}

/// `body`'s write, refused 422 `compile`: its first error, placed at `mark`.
fn refused_at(kernel: &Kernel, desk: &str, body: &str, mark: &str) -> Value {
    let source = custom("true", body);
    let (code, said) = indicators(
        kernel,
        desk,
        "write",
        json!({ "name": "refused", "source": source }),
    );
    assert_eq!((code, &said["error"]), (422, &json!("compile")), "{said}");
    let found = &said["errors"][0];
    assert_eq!(
        json!({"line": found["line"], "column": found["column"]}),
        place(&source, mark),
        "{mark}: {said}"
    );
    let (code, _) = kernel.json(
        "GET",
        &format!("/read/desk/{desk}/catalog/indicator/refused"),
        "",
    );
    assert_eq!(code, 404, "{mark}: a refused write stored");
    found.clone()
}

/// `binding`'s fault, once it has one.
fn fault(kernel: &Kernel, chart: &str, binding: &str) -> Value {
    let batch = served(kernel, chart, binding, |b| {
        b.schema().metadata().contains_key("fault")
    });
    serde_json::from_str(&batch.schema().metadata()["fault"]).unwrap()
}

/// A binding's `rsi` rows: each row's open in UTC microseconds and its value's bits.
type Rows = (Vec<i64>, Vec<Option<u64>>);

/// `definition` bound beside the built-in `rsi` at their defaults on
/// `chart`: its `rsi` rows equal the built-in's bit for bit.
fn the_builtin_rsi(kernel: &Kernel, chart: &str, definition: &str) {
    let rows = |binding: &str| -> Rows {
        let batch = served(kernel, chart, binding, |b| b.num_rows() > 0);
        let column = |name| batch.column_by_name(name).unwrap().as_any();
        let times = column("start_dt")
            .downcast_ref::<TimestampMicrosecondArray>()
            .unwrap();
        let values = column("rsi").downcast_ref::<Float64Array>().unwrap();
        (
            times.values().to_vec(),
            values
                .iter()
                .map(|v| v.map(f64::to_bits))
                .collect::<Vec<_>>(),
        )
    };
    let builtin = bind(kernel, chart, "rsi", json!({}));
    let written = bind(kernel, chart, definition, json!({}));
    let (want, got) = over_the_same_bars(|| rows(&builtin), || rows(&written));
    assert!(want.1.iter().flatten().count() > 100, "too few RSI values");
    assert_eq!(got, want, "{definition}'s rows");
}

/// `want` and `got` read back to back until both are rows of the same bars:
/// a chart's first paint lands before its reach.
fn over_the_same_bars(
    mut want: impl FnMut() -> Rows,
    mut got: impl FnMut() -> Rows,
) -> (Rows, Rows) {
    let deadline = Instant::now() + kernel::HANG;
    loop {
        let (want, got) = (want(), got());
        if got.0 == want.0 {
            return (want, got);
        }
        assert!(
            Instant::now() < deadline,
            "never over the same bars: {} rows against {}",
            want.0.len(),
            got.0.len()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The built-in read on the chart's first paint and the script on its reach
/// are compared once both are read over the reach.
#[test]
fn compared_over_the_same_bars() {
    let first_paint: Rows = (vec![3, 4], vec![Some(1), Some(2)]);
    let reach: Rows = (vec![1, 2, 3, 4], vec![None, Some(5), Some(6), Some(7)]);
    let mut builtin = [first_paint].into_iter();
    let (want, got) = over_the_same_bars(
        || builtin.next().unwrap_or_else(|| reach.clone()),
        || reach.clone(),
    );
    assert_eq!((want, got), (reach.clone(), reach));
}

/// A Rust RSI answers `<name>@1`; bound to a chart, its rows
/// equal the built-in `rsi`'s bit for bit.
#[test]
fn written() {
    let kernel = charted(tempfile::tempdir().unwrap());
    let desk = first_desk(&kernel);
    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "my_rsi", "source": RSI }),
    );
    assert_eq!(
        (code, &said["definition"]),
        (200, &json!("my_rsi@1")),
        "{said}"
    );
    the_builtin_rsi(&kernel, &format!("desk/{desk}/chart"), "my_rsi");
}

/// A `&str` and an integer division where a plot takes an `f64` are each
/// rustc's 422 `compile` at their line and column; nothing is stored.
#[test]
fn refused() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    for wrong in [r#""x""#, "bar.time / 2"] {
        refused_at(&kernel, &desk, &format!("out.set(self.v, {wrong});"), wrong);
    }
}

/// `extern crate std;` and `unsafe` are rustc's 422 at their line and
/// column, and a compile-time file read is the floor's, before rustc runs.
#[test]
fn escape() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    refused_at(&kernel, &desk, "extern crate std;", "extern crate std");
    refused_at(&kernel, &desk, "let _ = unsafe { 1 };", "unsafe");
    let found = refused_at(
        &kernel,
        &desk,
        r#"let _ = include_str!("/etc/hostname");"#,
        "include_str",
    );
    assert_eq!(
        found["message"],
        "`include_str` can read a file at compile time, so Taji refuses the name anywhere (rename a variable that has it): an indicator reads only what Taji feeds it",
        "{found}"
    );
}

/// What `node`'s versions and the events log say of its second version, which
/// changed the expected answer `told`: the row is titled `title`.
fn answer_told(kernel: &Kernel, node: &str, title: &str, told: &str) {
    let (code, versions) = kernel.json("GET", &format!("/read/{node}/versions"), "");
    assert_eq!(code, 200, "{versions}");
    let changed: Vec<&Value> = (versions["versions"].as_array().unwrap().iter())
        .map(|v| &v["expected_changed"])
        .collect();
    assert_eq!(
        json!(changed),
        json!([[], [told]]),
        "only the version that changed the answer tells it: {versions}"
    );
    let events = kernel.read("/read/events");
    let rows: Vec<&Value> = (events["rows"].as_array().unwrap().iter())
        .filter(|row| !row["words"].is_null())
        .collect();
    assert_eq!(rows.len(), 1, "one row tells it: {events}");
    assert_eq!(
        (&rows[0]["kind"], &rows[0]["title"], &rows[0]["words"]),
        (&json!("acted"), &json!(title), &json!(told)),
        "{events}"
    );
}

/// An indicator's expected answer: the agent's next write, which names none
/// and doubles the mean, is refused with what was expected and what it got,
/// storing nothing; written with the answer changed too, it is stored, and
/// the write, the versions and the events log each tell the change.
#[test]
fn expected_indicator() {
    const MEAN: &str = include_str!("../../../taji-script/examples/ma_src.rs");
    let sma = "self.sma.next(ctx.source(self.src))";
    let doubled = MEAN.replace(sma, &format!("2.0 * {sma}"));
    assert_ne!(doubled, MEAN);
    let case = |second: u32| {
        json!([{
            "name": "two-bar-mean", "params": {"length": 2}, "symbol": "equity:TOY", "timeframe": "15m",
            "bars": [[1_767_623_400, 10, 10, 10, 10, 100], [1_767_624_300, 12, 12, 12, 12, 100]],
            "by": "trader", "said": "11 at 9:45",
            "values": [{"at": 1_767_624_300, "value": second}],
        }])
    };
    let mut kernel = boot();
    kernel.token = kernel.rest_agent_token();
    let desk = first_desk(&kernel);
    let write = |body: Value| indicators(&kernel, &desk, "write", body);

    let (code, one) = write(json!({ "name": "mean", "source": MEAN, "expected": case(11) }));
    assert_eq!((code, &one["definition"]), (200, &json!("mean@1")), "{one}");
    let (code, said) = write(json!({ "name": "mean", "source": doubled }));
    assert_eq!(
        (code, &said["reason"], &said["fix"]),
        (
            422,
            &json!(
                "invariant expected: two-bar-mean: at 2026-01-05T14:45:00Z expected 11, got 22 (the trader said so: 11 at 9:45)"
            ),
            &json!("correct the code; change this answer only on the trader's word")
        ),
        "{said}"
    );
    let node = format!("desk/{desk}/indicators/mean");
    assert_eq!(kernel.read(&format!("/read/{node}/versions"))["head"], 1);

    let told = "two-bar-mean (the trader said so): at 2026-01-05T14:45:00Z was 11, now 22";
    let (code, two) = write(json!({ "name": "mean", "source": doubled, "expected": case(22) }));
    assert_eq!(
        (code, &two["definition"], &two["expected_changed"]),
        (200, &json!("mean@2"), &json!([told])),
        "{two}"
    );
    answer_told(&kernel, &node, "mean write", told);
}

/// `body` on every bar is refused at the write, its report's fault
/// `message`; past [`FIXTURE_END`] it is stored, faults `kind` where bound,
/// and `close_line` bound on the same chart keeps its rows.
fn faults_alone(body: &str, kind: &str, message: &str) {
    let kernel = charted(tempfile::tempdir().unwrap());
    let desk = first_desk(&kernel);
    let chart = format!("desk/{desk}/chart");
    let write = |name: &str, source: String| {
        indicators(
            &kernel,
            &desk,
            "write",
            json!({ "name": name, "source": source }),
        )
    };
    let (code, said) = write("faults", custom("true", body));
    assert_eq!((code, &said["error"]), (422, &json!("check")), "{said}");
    let refused = said["report"]["fault"].as_str().unwrap_or_default();
    assert!(refused.starts_with(message), "{said}");

    let (code, said) = write("close_line", super::indicators::script(""));
    assert_eq!(code, 200, "{said}");
    let sibling = bind(&kernel, &chart, "close_line", json!({}));
    let before = super::indicators::drawn(&kernel, &chart, &sibling);
    let (code, said) = write("faults", custom(&format!("bar.time > {FIXTURE_END}"), body));
    assert_eq!(
        (code, &said["definition"]),
        (200, &json!("faults@1")),
        "{said}"
    );
    let faulted = bind(&kernel, &chart, "faults", json!({}));
    let fault = fault(&kernel, &chart, &faulted);
    assert_eq!(fault["kind"], kind, "{fault}");
    assert!(
        fault["message"].as_str().unwrap().starts_with(message),
        "{fault}"
    );
    assert_eq!(super::indicators::drawn(&kernel, &chart, &sibling), before);
}

/// An endless loop is refused at the write as a budget fault; one that
/// starts past the fixture's last bar is stored, reads `fault.kind = budget`
/// where bound, and a second custom on the same chart keeps its rows.
#[test]
fn runaway() {
    faults_alone(
        "loop {}",
        "budget",
        "ran past its budget (25,000 fuel a bar over",
    );
}

/// The same for an allocation that never stops.
#[test]
fn memory() {
    faults_alone(
        "loop { self.kept.push(vec![0.0; 1000]); }",
        "memory",
        "memory past 4 MiB",
    );
}

/// A desk whose stored version is replaced by an AssemblyScript `1.ts`
/// boots; its binding faults `compile`, saying to rewrite it in Rust.
#[test]
fn assemblyscript_custom() {
    let kernel = charted(tempfile::tempdir().unwrap());
    let desk = first_desk(&kernel);
    let chart = format!("desk/{desk}/chart");
    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "old", "source": super::indicators::script("") }),
    );
    assert_eq!(code, 200, "{said}");
    let binding = bind(&kernel, &chart, "old", json!({}));
    let root = quit(kernel);
    let stored = (std::fs::read_dir(root.path().join("state").join("desks")).unwrap())
        .map(|entry| entry.unwrap().path().join("indicators/old"))
        .find(|dir| dir.join("1.rs").is_file())
        .expect("old@1 on disk");
    std::fs::remove_file(stored.join("1.rs")).unwrap();
    std::fs::write(
        stored.join("1.ts"),
        "import { Bar, Indicator, indicator, plot } from \"taji\";\n\
indicator(\"Old\", \"own\");\n\
const v = plot.line(\"v\");\n\
class Old extends Indicator {\n  next(bar: Bar): void {\n    v.set(bar.close);\n  }\n}\n\
export function setup(): Indicator {\n  return new Old();\n}\n",
    )
    .unwrap();

    let kernel = charted(root);
    assert_eq!(
        fault(&kernel, &chart, &binding),
        json!({
            "kind": "compile",
            "message": "old@1 is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)",
        })
    );
}

/// `hello_rsi` bound to a chart serves the built-in's rows.
#[test]
fn plugin_script() {
    let kernel = charted(tempfile::tempdir().unwrap());
    let desk = first_desk(&kernel);
    the_builtin_rsi(&kernel, &format!("desk/{desk}/chart"), "hello_rsi");
}

/// Where every M7 row's clock stands: after Fri 2026-11-13's close, frozen.
const WRITTEN_AT: &str = "2026-11-13T22:00:00Z";
/// Fri 2026-11-13's 14:30Z open.
const OPEN_UTC: i64 = 1_794_580_200;

/// The backend `backend_write` and `untested_then_tested` write, `scorer`: a
/// Python process declaring `polars` and `pandas`, reading `bars`, whose
/// `scorer.score` is read at `history` and drawn by a layer on Taji's own
/// renderer.
const SCORER: &str = r#"id = "scorer"
name = "Scorer"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]
packages = ["polars", "pandas"]

[grants]
reads = ["bars"]

[[sources]]
id = "scorer"
reads = [{ class = "equity", product = "scorer.score", span = "history" }]

[[products]]
name = "score"
description = "Where each 1m bar of the week before `to` closed in its range: 0 at its low, 1 at its high."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "score", type = "float" },
]

[[ui.layers]]
id = "scorer.places"
label = "Places"
product = "scorer.score"
renderer = "taji.levels"
"#;

/// `scorer`'s script: the bars of `[from, to)`, at most the week before `to`,
/// read off the hub into polars and walked back by `at` (as the check's
/// fixtures answer one batch an ask), each bar scored where it closed in its
/// range, clipped and rounded by pandas. Its `stream` is the check's live.
const SCORER_PY: &str = r#"import base64
import io

import pandas as pd
import polars as pl

import taji

p = taji.plugin()
WEEK = 7 * 86_400


async def bars(item, first=None, to=None):
    """Every 1m bar of `item` the hub answers in `[first, to)`, walked back one answer at a time."""
    frames, floor = [], None
    span = "" if first is None else f"&from={first}"
    until = "" if to is None else f"&to={to}"
    while True:
        answer = await p.get("bars", f"symbols={item}&timeframe=1m{span}{until}")
        frame = pl.read_ipc_stream(io.BytesIO(base64.b64decode(answer["body_b64"])))
        if frame.height == 0:
            return frames
        oldest = min(frame["knowable"].cast(pl.Int64).to_list()) // 1_000_000
        if floor is not None and oldest >= floor:
            return frames
        frames.append(frame)
        floor, until = oldest, f"&to={oldest - 1}&at={oldest - 1}"


def scored(frames, first, to):
    """Each bar of `frames` opening in `[first, to)`, scored where it closed in its range."""
    if not frames:
        return []
    ranged = (
        pl.concat(frames)
        .select(
            ts_utc=pl.col("start_dt").cast(pl.Int64) // 1_000_000,
            close=pl.col("close").cast(pl.Float64),
            high=pl.col("high").cast(pl.Float64),
            low=pl.col("low").cast(pl.Float64),
        )
        .unique(subset="ts_utc", keep="first")
        .filter((pl.col("ts_utc") >= first) & (pl.col("ts_utc") < to))
        .sort("ts_utc")
    )
    place = ranged.select(
        pl.when(pl.col("high") > pl.col("low"))
        .then((pl.col("close") - pl.col("low")) / (pl.col("high") - pl.col("low")))
        .otherwise(0.5)
    ).to_series()
    score = pd.Series(place.to_list(), dtype="float64").clip(0, 1).round(4)
    return [{"ts_utc": t, "score": s} for t, s in zip(ranged["ts_utc"].to_list(), score.tolist())]


@p.read("scorer.score")
async def read(ask):
    first = max(ask["from"] or 0, ask["to"] - WEEK)
    item = f"{ask['class']}:{ask['asked']}"
    return scored(await bars(item, first, ask["to"]), first, ask["to"])


@p.stream
async def stream(sub):
    p.push(sub["sub"], scored(await bars(f"{sub['class']}:{sub['asked']}"), 0, 2**63 - 1))
    p.end(sub["sub"], 503, "the fixtures are played")


p.run()
"#;

/// The backend the other M7 rows write, `minutes`: a Python process
/// declaring no packages, holding the kernel's `bars` as its check's fixture,
/// whose `minutes.score` is read at `history`.
const MINUTES: &str = r#"id = "minutes"
name = "Minutes"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]

[grants]
reads = ["bars"]

[[sources]]
id = "minutes"
reads = [{ class = "equity", product = "minutes.score", span = "history" }]

[[products]]
name = "score"
description = "Each minute scored by its place in the hour."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "score", type = "float" },
]
"#;

/// `minutes`' script: a row for each minute of `[from, to)`, scored
/// `(minute of the hour) / 60`; its read raises for `BOOM`, which no fixture
/// holds. Its `stream`, the check's live, pushes ten minutes of 2023.
const MINUTES_PY: &str = r#"import taji

p = taji.plugin()


def scored(first, to):
    first = -(-first // 60) * 60
    return [{"ts_utc": t, "score": (t // 60 % 60) / 60} for t in range(first, to, 60)]


@p.read("minutes.score")
def read(ask):
    if ask["asked"] == "BOOM":
        raise ValueError("BOOM has no minutes")
    return scored(ask["from"], ask["to"])


@p.stream
async def stream(sub):
    p.push(sub["sub"], scored(1_700_000_000, 1_700_000_600))
    p.end(sub["sub"], 503, "the fixtures are played")


p.run()
"#;

/// `scorer`'s script in TypeScript, as [`SCORER_PY`] scores, each answer's
/// Arrow decoded by `@uwdata/flechette`.
const SCORER_TS: &str = r#"import { now, plugin } from "@taji/process";
import { tableFromIPC } from "@uwdata/flechette";

const p = plugin();
const WEEK = 7 * 86_400;

type Bar = { ts_utc: number; knowable: number; close: number; high: number; low: number };

/** Every 1m bar of `item` the hub answers in `[first, to)`, walked back one answer at a time. */
async function bars(item: string, first?: number, to?: number): Promise<Bar[]> {
  const frames: Bar[] = [];
  const span = first === undefined ? "" : `&from=${first}`;
  let until = to === undefined ? "" : `&to=${to}`;
  let floor: number | undefined;
  for (;;) {
    const answer = await p.get("bars", `symbols=${item}&timeframe=1m${span}${until}`);
    const bytes = Uint8Array.from(atob(answer.body_b64), (c) => c.charCodeAt(0));
    // Timestamps decode as milliseconds.
    const frame: Bar[] = tableFromIPC(bytes)
      .toArray()
      .map((bar) => ({
        ts_utc: Number(bar.start_dt) / 1000,
        knowable: Number(bar.knowable) / 1000,
        close: Number(bar.close),
        high: Number(bar.high),
        low: Number(bar.low),
      }));
    if (frame.length === 0) return frames;
    const oldest = frame.reduce((least, bar) => Math.min(least, bar.knowable), Infinity);
    if (floor !== undefined && oldest >= floor) return frames;
    frames.push(...frame);
    floor = oldest;
    until = `&to=${oldest - 1}&at=${oldest - 1}`;
  }
}

/** Each bar of `frames` opening in `[first, to)`, scored where it closed in its range. */
function scored(frames: Bar[], first: number, to: number): { ts_utc: number; score: number }[] {
  const once = new Map<number, Bar>();
  for (const bar of frames) if (!once.has(bar.ts_utc)) once.set(bar.ts_utc, bar);
  return [...once.values()]
    .filter((bar) => bar.ts_utc >= first && bar.ts_utc < to)
    .sort((a, b) => a.ts_utc - b.ts_utc)
    .map((bar) => {
      const place = bar.high > bar.low ? (bar.close - bar.low) / (bar.high - bar.low) : 0.5;
      return { ts_utc: bar.ts_utc, score: Math.round(Math.min(1, Math.max(0, place)) * 10_000) / 10_000 };
    });
}

p.read("scorer.score", async (ask) => {
  const to = ask.to ?? now();
  const first = Math.max(ask.from ?? 0, to - WEEK);
  return scored(await bars(`${ask.class}:${ask.asked}`, first, to), first, to);
});

p.stream(async (sub) => {
  p.push(sub.sub, scored(await bars(`${sub.class}:${sub.asked}`), 0, Number.MAX_SAFE_INTEGER));
  p.end(sub.sub, 503, "the fixtures are played");
});

p.run();
"#;

/// The `package.json` of `scorer` in TypeScript: one package, at its pin.
const FLECHETTE: &str = r#"{"dependencies": {"@uwdata/flechette": "2.8.1"}}"#;

/// `minutes`' script in TypeScript, as [`MINUTES_PY`] scores. Its version
/// declares `@uwdata/flechette` ([`FLECHETTE`]), which it does not import,
/// so a package that one depends on is in its environment and not declared.
const MINUTES_TS: &str = r#"import { plugin } from "@taji/process";

const p = plugin();

type Scored = { ts_utc: number; score: number };

function scored(first: number, to: number): Scored[] {
  const rows: Scored[] = [];
  for (let t = Math.ceil(first / 60) * 60; t < to; t += 60) {
    rows.push({ ts_utc: t, score: ((t / 60) % 60) / 60 });
  }
  return rows;
}

p.read("minutes.score", (ask) => scored(ask.from ?? 0, ask.to ?? 0));

p.stream(async (sub) => {
  p.push(sub.sub, scored(1_700_000_000, 1_700_000_600));
  p.end(sub.sub, 503, "the fixtures are played");
});

p.run();
"#;

/// A kernel on [`WRITTEN_AT`] with a page bundle, so `ui/open` buys a page token.
fn writing() -> Kernel {
    super::rest::bundled(|command| {
        command.env("TAJI_CLOCK", WRITTEN_AT);
    })
}

/// A version's files as `<N>/files` lists them: `main.py`, then the manifest.
fn plugin_files(manifest: &str, script: &str) -> Value {
    json!([
        { "path": "main.py", "text": script },
        { "path": "taji-plugin.toml", "text": manifest },
    ])
}

/// A TypeScript version's files as `<N>/files` lists them: `main.ts`, then
/// `package` as `package.json` where it declares packages, then the manifest.
fn bun_files(manifest: &str, script: &str, package: Option<&str>) -> Value {
    let mut files = vec![json!({ "path": "main.ts", "text": script })];
    files.extend(package.map(|text| json!({ "path": "package.json", "text": text })));
    files.push(json!({ "path": "taji-plugin.toml", "text": manifest }));
    Value::Array(files)
}

/// A Python plugin's `manifest` run on Bun instead: `main.ts` under `[process.bun]`.
fn on_bun(manifest: &str) -> String {
    let python = "run = [\"main.py\"]\n\n[process.python]\n";
    assert!(manifest.contains(python), "{manifest}");
    manifest.replace(python, "run = [\"main.ts\"]\n\n[process.bun]\n")
}

/// `POST /verb/plugins/<id>/write` of `files` on `base`.
fn write(kernel: &Kernel, id: &str, base: Option<u32>, files: &Value) -> (u16, Value) {
    kernel.json(
        "POST",
        &format!("/verb/plugins/{id}/write"),
        &json!({ "base": base, "files": files, "note": "a note" }).to_string(),
    )
}

/// `files` written as `id`'s version 1, which must pass and be seated.
fn first_version(kernel: &Kernel, id: &str, files: &Value) -> Value {
    let (code, wrote) = write(kernel, id, None, files);
    assert_eq!(code, 200, "{wrote}");
    assert_eq!(
        (&wrote["name"], &wrote["seated"]),
        (&json!(format!("{id}@1")), &json!(1)),
        "{wrote}"
    );
    wrote
}

/// `<step> <state>` of each line of a write's report.
fn steps(said: &Value) -> Vec<String> {
    (said["report"]["lines"].as_array().unwrap().iter())
        .map(|l| {
            format!(
                "{} {}",
                l["step"].as_str().unwrap(),
                l["state"].as_str().unwrap()
            )
        })
        .collect()
}

fn versions(kernel: &Kernel, id: &str) -> Value {
    let (code, versions) = kernel.json("GET", &format!("/read/plugins/{id}/versions"), "");
    assert_eq!(code, 200, "{versions}");
    versions
}

/// The lock `<N>/files` serves beside `id`'s version `n`.
fn lock(kernel: &Kernel, id: &str, n: u32) -> Value {
    let (code, read) = kernel.json("GET", &format!("/read/plugins/{id}/{n}/files"), "");
    assert_eq!(code, 200, "{read}");
    read["lock"].clone()
}

/// The environments laid under the kernel's state for `runtime` (`python` or
/// `bun`), by name.
fn environments(kernel: &Kernel, runtime: &str) -> std::collections::BTreeSet<String> {
    (std::fs::read_dir(kernel.root.path().join(format!("state/{runtime}/envs"))).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// The agent's write of `scorer`, a backend scoring `bars` with the packages
/// it declares, its version of `script` the files `files` gives: it answers
/// `scorer@1`, seated, its check's every step passing; its versions read it
/// seated and following, and its files read back as written beside the lock
/// its write resolved, at `lock_path`, whose text `locked` holds to its
/// packages; `get/scorer.score` serves fake's 1m bars of FAKE scored, each
/// row stamped by the kernel: `knowable_utc` the bar's close (the hub row it
/// consumed), `version` the kernel's number `"1"`, not the manifest's
/// `0.1.0`, and `stated` false. `read/plugins` lists it `written` with its
/// layer, and its catalog rows are `yours`. A second write changing only its
/// source reuses the head's lock and lays no environment under `runtime`'s.
/// It prints both writes' seconds: the first cold, laying the checkers and
/// its packages; the second warm, laying nothing. A duration is printed, never asserted.
fn scorer_written(
    files: impl Fn(&str) -> Value,
    script: &str,
    lock_path: &str,
    locked: impl Fn(&str),
    runtime: &str,
) {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let first = files(script);
    let cold = Instant::now();
    let wrote = first_version(&kernel, "scorer", &first);
    let cold = cold.elapsed();
    assert_eq!(
        steps(&wrote),
        [
            "packages ok",
            "lint ok",
            "types ok",
            "manifest ok",
            "hello ok",
            "rows ok",
            "determinism ok",
            "prefix ok",
            "read ok",
        ],
        "{wrote}"
    );
    assert_eq!(wrote["report"]["lines"][0]["text"], "resolved", "{wrote}");
    assert_eq!(
        (&wrote["version"], &wrote["hosts"], &wrote["added"]),
        (&json!(1), &json!([]), &json!([])),
        "{wrote}"
    );
    let versions = versions(&kernel, "scorer");
    assert_eq!(
        (&versions["head"], &versions["seated"], &versions["follow"]),
        (&json!(1), &json!(1), &json!(true)),
        "{versions}"
    );
    let (code, read) = kernel.json("GET", "/read/plugins/scorer/1/files", "");
    assert_eq!((code, &read["files"]), (200, &first), "{read}");
    assert_eq!(read["lock"]["path"], lock_path, "{read}");
    locked(read["lock"]["text"].as_str().unwrap());

    // P4: a process plugin's `get` of bars reads the store alone, so the wire holds FAKE's bars first.
    super::reference::table(
        &kernel,
        &format!(
            "/get/bars?symbols=equity:FAKE&timeframe=1m&from={OPEN_UTC}&to={}",
            OPEN_UTC + 600
        ),
    );
    let rows = super::reference::table(&kernel, &first_minutes("scorer.score", "FAKE"));
    assert_eq!(rows.len(), 10);
    for i in 0..10 {
        let at = OPEN_UTC + 60 * i64::try_from(i).unwrap();
        assert_eq!(rows.cell("ts_utc", i), at.to_string());
        // Each of fake's bars closes a cent up from its open, five cents either way.
        assert_eq!(
            rows.cell("score", i).parse::<f64>().unwrap(),
            0.6,
            "row {i}"
        );
        assert_eq!(
            rows.cell("knowable_utc", i),
            (at + 60).to_string(),
            "row {i}"
        );
        assert_eq!(rows.cell("version", i), "1", "row {i}");
        assert_eq!(rows.cell("stated", i), "false", "row {i}");
    }

    let row = plugin_row(&kernel, "scorer");
    assert_eq!(
        (&row["source"], &row["written"]),
        (
            &json!("written"),
            &json!({ "head": 1, "seated": 1, "follow": true, "hosts": [], "added": [], "upstream": null })
        ),
        "{row}"
    );
    let layers: Vec<&Value> = (row["layers"].as_array().unwrap().iter())
        .map(|layer| &layer["id"])
        .collect();
    assert_eq!(layers, [&json!("scorer.places")], "{row}");
    let (code, catalog) = kernel.json("GET", "/read/catalog?kind=product,layer,plugin", "");
    assert_eq!(code, 200, "{catalog}");
    let mut parts: Vec<(&str, &str)> = (catalog["rows"].as_array().unwrap().iter())
        .filter(|row| row["plugin"] == "scorer")
        .map(|row| (row["id"].as_str().unwrap(), row["origin"].as_str().unwrap()))
        .collect();
    parts.sort_unstable();
    assert_eq!(
        parts,
        [
            ("scorer", "yours"),
            ("scorer.places", "yours"),
            ("scorer.score", "yours")
        ],
        "{catalog}"
    );

    let laid = environments(&kernel, runtime);
    let source = script.replace("Every 1m bar", "Each 1m bar");
    assert_ne!(source, script);
    let warm = Instant::now();
    let (code, again) = write(&kernel, "scorer", Some(1), &files(&source));
    let warm = warm.elapsed();
    assert_eq!(code, 200, "{again}");
    println!(
        "backend_write {runtime}: cold {:.2} s, warm {:.2} s",
        cold.as_secs_f64(),
        warm.as_secs_f64()
    );
    assert_eq!(
        (&again["name"], &again["report"]["lines"][0]),
        (
            &json!("scorer@2"),
            &json!({ "step": "packages", "state": "ok", "text": "the head's lock, resolved for the same declaration" })
        ),
        "{again}"
    );
    assert_eq!(
        environments(&kernel, runtime),
        laid,
        "a second write laid an environment"
    );
    assert_eq!(lock(&kernel, "scorer", 2), lock(&kernel, "scorer", 1));
}

/// [`scorer_written`] in Python, declaring `polars` and `pandas` in its
/// `requirements.lock`, each hashed.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn backend_write() {
    scorer_written(
        |script| plugin_files(SCORER, script),
        SCORER_PY,
        "requirements.lock",
        |text| {
            for package in ["polars==", "pandas=="] {
                assert!(
                    text.lines().any(|line| line.starts_with(package)),
                    "{package} in {text}"
                );
            }
            assert!(text.contains("--hash=sha256:"), "{text}");
        },
        "python",
    );
}

/// [`scorer_written`] in TypeScript, its `package.json` declaring
/// `@uwdata/flechette` at its pin in its `bun.lock`, with its integrity.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn ts_backend() {
    let manifest = on_bun(&SCORER.replace("packages = [\"polars\", \"pandas\"]\n", ""));
    scorer_written(
        |script| bun_files(&manifest, script, Some(FLECHETTE)),
        SCORER_TS,
        "bun.lock",
        |text| {
            assert!(text.contains("\"@uwdata/flechette@2.8.1\""), "{text}");
            assert!(text.contains("\"sha512-"), "{text}");
        },
        "bun",
    );
}

/// `minutes`' pane: `minutes.score`'s rows for FAKE, each score formatted by
/// `d3-format`; `extra` its line 4.
fn minutes_pane(extra: &str) -> String {
    format!(
        r#"import {{ definePlugin, useRows }} from "@taji/plugin";
import {{ format }} from "d3-format";

{extra}
const percent = format(".0%");

function Board() {{
  const score = useRows("minutes.score", "symbols=equity:FAKE");
  const rows = score.data?.rows ?? [];
  return <ul>{{rows.map((r) => <li key={{String(r.ts_utc)}}>{{percent(Number(r.score))}}</li>)}}</ul>;
}}

export default definePlugin({{ id: "minutes", panes: [{{ kind: "minutes.board", label: "Board", Body: Board }}] }});
"#
    )
}

/// [`MINUTES`] with a pane beside its Python backend, its `script` and its
/// pane's `entry`, the pane's `d3-format` declared in `package.json`.
fn minutes_paned(script: &str, entry: &str) -> Value {
    let manifest =
        format!("{MINUTES}\n[[ui.panes]]\nkind = \"minutes.board\"\nlabel = \"Board\"\n");
    json!([
        { "path": "main.py", "text": script },
        { "path": "package.json", "text": r#"{"dependencies": {"d3-format": "3.1.0", "@types/d3-format": "3.0.4"}}"# },
        { "path": "taji-plugin.toml", "text": manifest },
        { "path": "ui/plugin.tsx", "text": entry },
    ])
}

/// A pane beside a Python backend: [`minutes_paned`] answers `minutes@1`,
/// its check running Python's checkers and fixture steps and the pane's
/// `pane`, `lint` and `types`, its `packages` line saying each environment;
/// its bundle, `d3-format` in it, is kept beside its files and `bun.lock`;
/// `get/minutes.score`, which the pane reads, serves its rows stamped
/// version 1, and `read/plugins` carries its frame. A type error in `main.py`,
/// and one in `ui/plugin.tsx`, is each 422 at its line.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn pane_python() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let wrote = first_version(
        &kernel,
        "minutes",
        &minutes_paned(MINUTES_PY, &minutes_pane("")),
    );
    assert_eq!(
        steps(&wrote),
        [
            "packages ok",
            "pane ok",
            "lint ok",
            "types ok",
            "manifest ok",
            "hello ok",
            "rows ok",
            "determinism ok",
            "prefix ok",
            "read ok",
        ],
        "{wrote}"
    );
    assert_eq!(
        wrote["report"]["lines"][0]["text"],
        "[process.python] `packages`: none declared; `package.json`: resolved",
        "{wrote}"
    );
    let version = kernel.root.path().join("state/plugins/minutes/1");
    let bundle = std::fs::read_to_string(version.join(".pane/plugin.js")).unwrap();
    assert!(bundle.contains("minutes.score"), "{bundle}");
    assert!(bundle.contains("function formatSpecifier("), "{bundle}");
    assert_eq!(lock(&kernel, "minutes", 1)["path"], "bun.lock");
    let row = plugin_row(&kernel, "minutes");
    assert_eq!(row["ui"]["frame"], "/plugin/minutes/frame", "{row}");
    let rows = super::reference::table(&kernel, &first_minutes("minutes.score", "FAKE"));
    assert_eq!(rows.len(), 10);
    assert_eq!(rows.cell("version", 0), "1");

    let typed = MINUTES_PY.replace(
        "\np.run()\n",
        "\ndef one() -> int:\n    return \"one\"\n\np.run()\n",
    );
    let at = |text: &str, line: &str| 1 + text.lines().position(|l| l.contains(line)).unwrap();
    let entry = minutes_pane("export const one: number = \"one\";");
    for (file, files, line) in [
        (
            "main.py",
            minutes_paned(&typed, &minutes_pane("")),
            at(&typed, "return \"one\""),
        ),
        (
            "ui/plugin.tsx",
            minutes_paned(MINUTES_PY, &entry),
            at(&entry, "\"one\""),
        ),
    ] {
        let (code, said) = write(&kernel, "minutes", Some(1), &files);
        assert_eq!((code, &said["error"]), (422, &json!("check")), "{said}");
        assert!(
            (said["report"]["diagnostics"].as_array().unwrap().iter())
                .any(|d| d["file"] == file && d["line"] == line),
            "{file}:{line} in {said}"
        );
    }
}

/// `minutes` as one language writes it, for [`refusals`].
struct Minutes<'a> {
    /// The script's file, `main.py` or `main.ts`.
    main: &'a str,
    manifest: &'a str,
    script: &'a str,
    /// A manifest and a script as a version's files.
    files: &'a dyn Fn(&str, &str) -> Value,
    /// Each script refused at a line: the step refusing it, the script, and
    /// text on that line.
    refused: Vec<(&'a str, String, &'a str)>,
    /// A check of the text of the lock `minutes@1`'s write resolved, where
    /// one of `refused` imports a package that lock holds undeclared.
    locked: Option<&'a dyn Fn(&str)>,
    /// A version declaring a package the registry does not hold.
    absent: Value,
    /// The text in `script` that divides each minute's score by 60, which an
    /// edit and the next versions change.
    divisor: &'a str,
}

/// Each of a write's refusals of `minutes` stores nothing: version 1's lock
/// holds what `locked` checks; each of `refused` is 422 at its file and
/// line; a package the registry does not
/// hold is 422 naming `packages`; a fixture that cannot be halved is 422
/// naming `prefix`; a stale `base` is 409 with the head; an edit with one bad
/// replacement changes nothing; the page's token is refused the four verbs.
fn refusals(minutes: Minutes) {
    let Minutes {
        main,
        manifest,
        script,
        files,
        refused,
        locked,
        absent,
        divisor,
    } = minutes;
    let mut kernel = writing();
    let page = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/open", "{}").1,
    ));
    kernel.token = kernel.rest_agent_token();
    first_version(&kernel, "minutes", &files(manifest, script));
    if let Some(locked) = locked {
        locked(lock(&kernel, "minutes", 1)["text"].as_str().unwrap());
    }
    let head = versions(&kernel, "minutes");
    let unchanged = |kernel: &Kernel, what: &str| {
        assert_eq!(versions(kernel, "minutes"), head, "{what} stored");
    };

    for (step, script, at) in refused {
        let (code, said) = write(&kernel, "minutes", Some(1), &files(manifest, &script));
        assert_eq!(
            (code, &said["error"]),
            (422, &json!("check")),
            "{at}: {said}"
        );
        let line = 1 + script.lines().position(|l| l.contains(at)).unwrap();
        let found = &said["report"]["diagnostics"][0];
        assert_eq!(
            (&found["file"], &found["line"]),
            (&json!(main), &json!(line)),
            "{at}: {said}"
        );
        assert!(
            said["reason"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{step}: {main}:{line}:")),
            "{at}: {said}"
        );
        unchanged(&kernel, at);
    }

    let (code, said) = write(&kernel, "minutes", Some(1), &absent);
    assert_eq!((code, &said["error"]), (422, &json!("check")), "{said}");
    assert!(
        said["reason"].as_str().unwrap().starts_with("packages: "),
        "{said}"
    );
    assert_eq!(steps(&said), ["packages fail"], "{said}");
    unchanged(&kernel, "an absent package");

    let quotes = manifest.replace("\"bars\"", "\"quotes\"");
    let mut halves = files(&quotes, script);
    halves.as_array_mut().unwrap().insert(
        0,
        json!({ "path": "fixtures/quotes.jsonl",
                "text": "{\"item\": \"equity:TOY\"}\n{\"knowable_utc\": 1700000000, \"rows\": []}\n" }),
    );
    let (code, said) = write(&kernel, "minutes", Some(1), &halves);
    assert_eq!((code, &said["error"]), (422, &json!("check")), "{said}");
    assert!(
        said["reason"]
            .as_str()
            .unwrap()
            .starts_with("prefix: nothing compared"),
        "{said}"
    );
    unchanged(&kernel, "one batch");

    let by = |n: &str| divisor.replace("60", n);
    let edits = json!({ "base": 1, "note": "a note", "edits": [
        { "file": main, "old": divisor, "new": by("59") },
        { "file": main, "old": "no such text", "new": "" },
    ]});
    let (code, said) = kernel.json("POST", "/verb/plugins/minutes/edit", &edits.to_string());
    assert_eq!(
        (code, &said["error"], &said["index"], &said["found"]),
        (400, &json!("edit"), &json!(1), &json!(0)),
        "{said}"
    );
    unchanged(&kernel, "a bad edit");

    // Version 2 lands on head 1; a write still on 1, the head read before it, is stale.
    let changed = files(manifest, &script.replace(divisor, &by("59")));
    let (code, said) = write(&kernel, "minutes", Some(1), &changed);
    assert_eq!((code, &said["name"]), (200, &json!("minutes@2")), "{said}");
    let head = versions(&kernel, "minutes");
    let changed = files(manifest, &script.replace(divisor, &by("58")));
    for base in [Some(1), None, Some(3)] {
        let (code, said) = write(&kernel, "minutes", base, &changed);
        assert_eq!(
            (code, &said["error"], &said["head"]),
            (409, &json!("base"), &json!(2)),
            "{base:?}: {said}"
        );
        assert_eq!(versions(&kernel, "minutes"), head, "{base:?} stored");
    }

    kernel.token = page;
    for (verb, body) in [
        (
            "write",
            json!({ "base": 2, "files": changed, "note": "a note" }),
        ),
        ("edit", edits),
        ("check", json!({ "files": changed })),
        ("seat", json!({ "version": 1, "follow": true })),
    ] {
        let (code, said) = kernel.json(
            "POST",
            &format!("/verb/plugins/minutes/{verb}"),
            &body.to_string(),
        );
        // The window's Revert seats by hand alone (M8 Decision 1).
        let refused = if verb == "seat" { "hand" } else { "scope" };
        assert_eq!(
            (code, &said["error"]),
            (403, &json!(refused)),
            "{verb}: {said}"
        );
    }
    assert_eq!(
        versions(&kernel, "minutes"),
        head,
        "the page's verbs stored"
    );
}

/// [`refusals`] in Python: a type error, a lint error and an import of a
/// package `minutes` does not declare.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn backend_refused() {
    // Each inserted before `p.run()`, `at` the line of the text named.
    let before_run =
        |added: &str| MINUTES_PY.replace("\np.run()\n", &format!("\n{added}\n\np.run()\n"));
    let absent = MINUTES.replace(
        "[process.python]\n",
        "[process.python]\npackages = [\"taji-written-check-no-such-package\"]\n",
    );
    refusals(Minutes {
        main: "main.py",
        manifest: MINUTES,
        script: MINUTES_PY,
        files: &plugin_files,
        refused: vec![
            (
                "types",
                before_run("def one() -> int:\n    return \"one\""),
                "return \"one\"",
            ),
            ("lint", format!("import os\n{MINUTES_PY}"), "import os"),
            (
                "types",
                format!("import scipy\n{}", before_run("SCIPY = scipy.__version__")),
                "import scipy",
            ),
        ],
        locked: None,
        absent: plugin_files(&absent, MINUTES_PY),
        divisor: "/ 60}",
    });
}

/// [`refusals`] in TypeScript, `minutes` declaring `@uwdata/flechette`: a
/// type error, a lint error, `import "node:fs"`, a bare import of
/// `@uwdata/wk-geojson`, which `@uwdata/flechette` depends on and the lock
/// holds, and one of `lodash`, which neither depends on.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn ts_refused() {
    let manifest = on_bun(MINUTES);
    let files = |manifest: &str, script: &str| bun_files(manifest, script, Some(FLECHETTE));
    // Each inserted before `p.run();`, `at` the line of the text named.
    let before_run =
        |added: &str| MINUTES_TS.replace("\np.run();\n", &format!("\n{added}\n\np.run();\n"));
    let imported = |import: &str, name: &str| {
        format!("{import}\n{}", before_run(&format!("console.log({name});")))
    };
    let absent = r#"{"dependencies": {"taji-written-check-no-such-package": "^1.0.0"}}"#;
    refusals(Minutes {
        main: "main.ts",
        manifest: &manifest,
        script: MINUTES_TS,
        files: &files,
        refused: vec![
            (
                "types",
                before_run("export const one: number = \"one\";"),
                "\"one\"",
            ),
            (
                "lint",
                before_run("export let same = 1;\nsame = same;"),
                "same = same",
            ),
            (
                "types",
                imported("import fs from \"node:fs\";", "fs"),
                "node:fs",
            ),
            (
                "types",
                imported(
                    "import * as geojson from \"@uwdata/wk-geojson\";",
                    "geojson",
                ),
                "@uwdata/wk-geojson",
            ),
            (
                "types",
                imported("import _ from \"lodash\";", "_"),
                "lodash",
            ),
        ],
        locked: Some(&|text| assert!(text.contains("\"@uwdata/wk-geojson@"), "{text}")),
        absent: bun_files(&manifest, MINUTES_TS, Some(absent)),
        divisor: "/ 60 }",
    });
}

/// A backend whose read raises for `BOOM`, which its check's fixtures do not
/// hold, is written; asked for `BOOM`, its health frames a fault `throw` at
/// the raise's line in `main.py`, of version 1, within the hang guard; the
/// seconds from the ask are printed.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn health_throw() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    first_version(&kernel, "minutes", &plugin_files(MINUTES, MINUTES_PY));
    let mut feed = super::stream::open(&kernel, "/ws/live", json!({}));
    super::stream::until(&mut feed, "hello", |(h, _)| h["type"] == "hello");

    let asked = Instant::now();
    let (code, said) = kernel.json("GET", &first_minutes("minutes.score", "BOOM"), "");
    assert!(code >= 400, "{code} {said}");
    let thrown = |health: &Value| {
        (health["processes"][0]["faults"].as_array().unwrap().iter())
            .find(|fault| fault["kind"] == "throw")
            .cloned()
    };
    let fault = loop {
        super::stream::until(&mut feed, "changed plugins/minutes/health", |(h, _)| {
            h["type"] == "changed"
                && (h["paths"].as_array().unwrap().iter())
                    .any(|p| p["path"] == "plugins/minutes/health")
        });
        if let Some(fault) = thrown(&health(&kernel, "minutes")) {
            break fault;
        }
    };
    println!(
        "health_throw: the fault read {:.3} s after the ask",
        asked.elapsed().as_secs_f64()
    );
    let line = 1 + MINUTES_PY
        .lines()
        .position(|l| l.contains("raise ValueError"))
        .unwrap();
    assert_eq!(
        (&fault["where"], &fault["line"], &fault["version"]),
        (&json!("main.py"), &json!(line), &json!(1)),
        "{fault}"
    );
    assert!(
        fault["message"]
            .as_str()
            .unwrap()
            .contains("BOOM has no minutes"),
        "{fault}"
    );
    assert_eq!(health(&kernel, "minutes")["processes"][0]["name"], "main");
}

/// `scorer.score`'s `score` reads `untested`, on its badge and on a docked
/// table folding it; once a study of its rows above 0.5 on FAKE's Friday
/// session ends, both read that study's verdict.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn untested_then_tested() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    first_version(&kernel, "scorer", &plugin_files(SCORER, SCORER_PY));
    let desk = first_desk(&kernel);
    let badge = || {
        let (code, badge) = kernel.json(
            "GET",
            &format!("/read/desk/{desk}/badge?product=scorer.score&column=score"),
            "",
        );
        assert_eq!(code, 200, "{badge}");
        badge
    };
    let untested = json!({"tested": false, "text": "untested", "study": null, "at_utc": null});
    assert_eq!(badge(), untested);

    let to = OPEN_UTC + 27_000;
    // P4: a process plugin's `get` of bars reads the store alone, so the wire holds FAKE's bars first.
    super::reference::table(
        &kernel,
        &format!(
            "/get/bars?symbols=equity:FAKE&timeframe=1m&from={}&to={to}",
            to - 7 * 86_400
        ),
    );
    let recipe = json!({"steps": [{"table": {"universe": {"list": ["equity:FAKE"]},
        "columns": [{"fold": "last", "product": "scorer.score", "column": "score", "last": 1, "as": "score"}]}}]});
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({ "recipe": recipe }).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    assert!(!ran["view"]["pane"].is_null(), "docked in a pane: {ran}");
    let id = ran["table"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{ran}"));
    let worn = || {
        let table = table(&kernel, &desk, id);
        assert_eq!(table["rows"][0]["cells"][0]["value"], 0.6, "{table}");
        table["columns"][0]["origin"].clone()
    };
    let origin = worn();
    assert_eq!(
        (&origin["name"], &origin["badge"]),
        (&json!("scorer@1"), &untested),
        "{origin}"
    );

    let spec = json!({
        "events": {"product": "scorer.score", "where": {"score": {"above": 0.5}},
                   "symbols": ["equity:FAKE"], "timeframe": "1m"},
        "horizons": [5],
        "from_utc": OPEN_UTC,
        "to_utc": OPEN_UTC + 390 * 60,
    });
    let (code, done) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/studies/run"),
        &spec.to_string(),
    );
    assert_eq!(code, 200, "{done}");
    let card = ended(&kernel, &desk, &done);
    let row = &card["rows"][0];
    let tested = badge();
    assert_eq!(
        (&tested["tested"], &tested["study"]),
        (&json!(true), &done["id"]),
        "{tested}"
    );
    let found = format!(
        ": {}: {}",
        row["lead"].as_str().unwrap(),
        row["verdict"].as_str().unwrap()
    );
    assert!(
        tested["text"].as_str().unwrap().ends_with(&found),
        "{tested} ends {found}"
    );
    assert_eq!(worn()["badge"], tested);
}

/// The agent's read of `minutes.score`, then its order on the sim row: the
/// approval lists `minutes@1`, reaching no host, with no badge; a second
/// order with no read between lists nothing. Its `POST /fetch` lists it alike.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn origin_on_order() {
    let mut kernel = writing();
    approvals_on(&kernel);
    let agent = kernel.rest_agent_token();
    kernel.token = agent.clone();
    first_version(&kernel, "minutes", &plugin_files(MINUTES, MINUTES_PY));

    let rows = super::reference::table(&kernel, &first_minutes("minutes.score", "FAKE"));
    assert_eq!(rows.len(), 10);
    let read_first = place_and_decline(&mut kernel, &agent);
    assert_eq!(
        read_first["origin"],
        json!([{
            "origin": "yours",
            "name": "minutes@1",
            "badge": null,
            "lead": "Read minutes@1, written on this machine: ",
            "said": "Read minutes@1, written on this machine",
            "reach": null,
        }]),
        "{read_first}"
    );
    let next = place_and_decline(&mut kernel, &agent);
    assert_eq!(next["origin"], json!([]), "{next}");

    let fetch = json!({
        "desk_id": first_desk(&kernel), "product": "minutes.score", "symbols": "equity:FAKE",
        "class": "equity", "from": OPEN_UTC, "to": OPEN_UTC + 600,
    });
    let (code, fetched) = kernel.json("POST", "/fetch", &fetch.to_string());
    assert_eq!(code, 200, "{fetched}");
    let fetched_first = place_and_decline(&mut kernel, &agent);
    assert_eq!(
        fetched_first["origin"], read_first["origin"],
        "{fetched_first}"
    );
}

/// `minutes`' read raising for `BOOM`, as version 3 adds it.
const BOOM: &str =
    "    if ask[\"asked\"] == \"BOOM\":\n        raise ValueError(\"BOOM has no minutes\")\n";

/// `POST /verb/plugins/<id>/edit` of one replacement on `base`.
fn edit(kernel: &Kernel, id: &str, base: u32, old: &str, new: &str) -> Value {
    let edits = json!({ "base": base, "note": format!("version {}", base + 1),
        "edits": [{ "file": "main.py", "old": old, "new": new }] });
    let (code, said) = kernel.json(
        "POST",
        &format!("/verb/plugins/{id}/edit"),
        &edits.to_string(),
    );
    assert_eq!(code, 200, "{said}");
    said
}

/// The `taji.table` pane of `desk`'s layout: its `state` and `sentence`.
fn table_pane(kernel: &Kernel, desk: &str) -> (Value, Value) {
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    let pane = (layout["panes"].as_array().unwrap().iter())
        .find(|pane| pane["kind"] == "taji.table")
        .unwrap_or_else(|| panic!("{layout}"));
    (pane["state"].clone(), pane["sentence"].clone())
}

/// `minutes.score`'s first ten minutes of FAKE: each row's time, score and version.
fn scores(kernel: &Kernel) -> Vec<[String; 3]> {
    let rows = super::reference::table(kernel, &first_minutes("minutes.score", "FAKE"));
    assert_eq!(rows.len(), 10);
    (0..10)
        .map(|i| ["ts_utc", "score", "version"].map(|c| rows.cell(c, i)))
        .collect()
}

/// Every file under `dir`, by path, with its bytes, but the hub's pull log
/// (`pulls.db`): a record of each fetch, which each process start adds to.
fn tree(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(at) = open.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            let logged = (path.file_name().and_then(|n| n.to_str()))
                .is_some_and(|n| n.starts_with("pulls.db"));
            if path.is_dir() {
                open.push(path);
            } else if !logged {
                let bytes = std::fs::read(&path).unwrap();
                files.insert(path, bytes);
            }
        }
    }
    files
}

/// M8 Done 1: the agent writes `minutes@1` and docks a table over
/// `minutes.score` of `BOOM`, which reads `live`; it edits to `@2`, then to
/// `@3`, whose read throws for `BOOM`; the pane reads `fault` with the throw's
/// sentence while health stays `live` (a throw is its read's: a pane over
/// `FAKE` stays `live`, `taji`'s `written::health` tests). `seat {version: 2}` puts it back to `live`,
/// with no stored row or version changed and `@2`'s rows read again equal.
/// The plain page token is refused `seat` 403 `hand` (the by-hand one is
/// admitted in `taji`'s `wire::tests::heavy_the_by_hand_page_token_seats`: no
/// headless kernel hands out the window key). `write {from: "minutes@3"}`
/// makes `copied@1`, its version reading `from: "minutes@3"`.
#[test]
#[ignore = "runs Python: generative_gate.sh m8"]
fn repair() {
    let mut kernel = writing();
    let page = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/open", "{}").1,
    ));
    kernel.token = kernel.rest_agent_token();
    let desk = first_desk(&kernel);
    let script = MINUTES_PY.replace(BOOM, "");
    assert_ne!(script, MINUTES_PY);
    first_version(&kernel, "minutes", &plugin_files(MINUTES, &script));
    let table = json!({ "kind": "taji.table", "props": { "source":
        { "product": "minutes.score", "words": { "symbols": "equity:BOOM" } } } });
    let (code, docked) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/layout/add_pane"),
        &table.to_string(),
    );
    assert_eq!(code, 200, "{docked}");
    assert_eq!(table_pane(&kernel, &desk), (json!("live"), Value::Null));

    let two = edit(
        &kernel,
        "minutes",
        1,
        "p = taji.plugin()\n",
        "p = taji.plugin()  # by the hour\n",
    );
    assert_eq!(
        (&two["name"], &two["seated"]),
        (&json!("minutes@2"), &json!(2)),
        "{two}"
    );
    let before = scores(&kernel);
    assert!(before.iter().all(|row| row[2] == "2"), "{before:?}");
    let read = "def read(ask):\n";
    let three = edit(&kernel, "minutes", 2, read, &format!("{read}{BOOM}"));
    assert_eq!(
        (&three["name"], &three["seated"]),
        (&json!("minutes@3"), &json!(3)),
        "{three}"
    );
    assert_eq!(table_pane(&kernel, &desk), (json!("live"), Value::Null));

    let mut feed = super::stream::open(&kernel, "/ws/live", json!({}));
    super::stream::until(&mut feed, "hello", |(h, _)| h["type"] == "hello");
    let (code, said) = kernel.json("GET", &first_minutes("minutes.score", "BOOM"), "");
    assert!(code >= 400, "{code} {said}");
    let fault = loop {
        super::stream::until(&mut feed, "changed plugins/minutes/health", |(h, _)| {
            h["type"] == "changed"
                && (h["paths"].as_array().unwrap().iter())
                    .any(|p| p["path"] == "plugins/minutes/health")
        });
        let health = health(&kernel, "minutes");
        let thrown = (health["processes"][0]["faults"].as_array().unwrap().iter())
            .find(|fault| fault["kind"] == "throw" && fault["version"] == 3)
            .cloned();
        if let Some(fault) = thrown {
            assert_eq!(health["state"], "live", "a throw is a row: {health}");
            break fault;
        }
    };
    let thrown = MINUTES_PY
        .replace(BOOM, "")
        .replace(read, &format!("{read}{BOOM}"));
    let line = 1 + thrown
        .lines()
        .position(|l| l.contains("raise ValueError"))
        .unwrap();
    assert_eq!(
        (&fault["where"], &fault["line"]),
        (&json!("main.py"), &json!(line)),
        "{fault}"
    );
    let sentence = format!(
        "minutes@3 threw at main.py:{line}: {}",
        fault["message"].as_str().unwrap()
    );
    assert!(sentence.contains("BOOM has no minutes"), "{sentence}");
    assert_eq!(
        table_pane(&kernel, &desk),
        (json!("fault"), json!(sentence))
    );

    let stored = versions(&kernel, "minutes");
    let store = tree(&kernel.root.path().join("store"));
    let (code, seated) = kernel.json("POST", "/verb/plugins/minutes/seat", r#"{"version": 2}"#);
    assert_eq!(
        (code, &seated["written"]["seated"]),
        (200, &json!(2)),
        "{seated}"
    );
    assert_eq!(table_pane(&kernel, &desk), (json!("live"), Value::Null));
    let after = tree(&kernel.root.path().join("store"));
    let changed: Vec<&std::path::PathBuf> = (store.keys().chain(after.keys()))
        .filter(|path| store.get(*path) != after.get(*path))
        .collect();
    assert!(changed.is_empty(), "the seat wrote {changed:?}");
    let now = versions(&kernel, "minutes");
    assert_eq!(
        (&now["head"], &now["seated"]),
        (&json!(3), &json!(2)),
        "{now}"
    );
    assert_eq!(
        now["versions"], stored["versions"],
        "the seat changed a version"
    );
    assert_eq!(scores(&kernel), before);

    let agent = std::mem::replace(&mut kernel.token, page);
    let (code, said) = kernel.json(
        "POST",
        "/verb/plugins/minutes/seat",
        r#"{"version": 3, "follow": true}"#,
    );
    assert_eq!((code, &said["error"]), (403, &json!("hand")), "{said}");
    assert_eq!(versions(&kernel, "minutes")["seated"], 2);
    kernel.token = agent;

    let copied = |text: &str| text.replace("minutes.score", "copied.score");
    let files = plugin_files(
        &copied(&MINUTES.replace("\"minutes\"", "\"copied\"")),
        &copied(&thrown),
    );
    let fork = json!({ "base": null, "from": "minutes@3", "files": files, "note": "a fork" });
    let (code, forked) = kernel.json("POST", "/verb/plugins/copied/write", &fork.to_string());
    assert_eq!(
        (code, &forked["name"]),
        (200, &json!("copied@1")),
        "{forked}"
    );
    let lineage = versions(&kernel, "copied");
    assert_eq!(lineage["versions"][0]["from"], "minutes@3", "{lineage}");
}

/// `levels`' manifest: a Python source of `levels.level`, read at `history`
/// and streamed `live`, its rows stored, reaching `hosts` through its proxy.
fn levels(hosts: &[&str]) -> String {
    let hosts: Vec<String> = hosts.iter().map(|h| format!("\"{h}\"")).collect();
    format!(
        r#"id = "levels"
name = "Levels"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]

[grants.net]
hosts = [{}]

[[sources]]
id = "levels"
reads = [
  {{ class = "equity", product = "levels.level", span = "history" }},
  {{ class = "equity", product = "levels.level", span = "live", delay_s = 0 }},
]

[[products]]
name = "level"
description = "The level the stand-in vendor states at each instant."
shape = "values"
store = true
columns = [
  {{ name = "ts_utc", type = "int" }},
  {{ name = "level", type = "float" }},
]
"#,
        hosts.join(", ")
    )
}

/// `levels`' script: its `history` the rows of `[from, to)` the vendor at
/// `VENDOR_AT` answers `/levels`, fetched through its proxy; asked for
/// `ASTRAY` it first fetches `ASTRAY_AT` and answers that refusal. Its
/// `stream` pushes what the vendor answers `/live`.
const LEVELS_PY: &str = r#"import json

import taji
from taji import net

p = taji.plugin()
VENDOR = "VENDOR_AT"
ASTRAY = "ASTRAY_AT"


async def fetch(at, path):
    """The JSON the vendor at `at` answers `GET path`, through the plugin's proxy."""
    host, port = at.rsplit(":", 1)
    reader, writer = await net.open_connection(host, int(port))
    writer.write(f"GET {path} HTTP/1.0\r\nHost: {at}\r\n\r\n".encode())
    await writer.drain()
    answer = await reader.read()
    writer.close()
    return json.loads(answer.partition(b"\r\n\r\n")[2])


@p.read("levels.level")
async def read(ask):
    if ask["asked"] == "ASTRAY":
        try:
            await fetch(ASTRAY, "/levels")
        except PermissionError as e:
            raise taji.Refused(403, "astray", str(e))
    rows = await fetch(VENDOR, f"/levels?symbol={ask['asked']}")
    return [row for row in rows if ask["from"] <= row["ts_utc"] < ask["to"]]


@p.stream
async def stream(sub):
    p.push(sub["sub"], await fetch(VENDOR, f"/live?symbol={sub['asked']}"))


p.run()
"#;

/// `script`'s files beside `manifest`, as `files` lays them, its vendor
/// `vendor` and the host it strays to `astray`.
fn source_files(
    manifest: &str,
    script: &str,
    vendor: &Vendor,
    astray: &Vendor,
    files: fn(&str, &str) -> Value,
) -> Value {
    files(
        manifest,
        &(script.replace("VENDOR_AT", &vendor.at)).replace("ASTRAY_AT", &astray.at),
    )
}

/// [`bun_files`] declaring no packages.
fn on_bun_files(manifest: &str, script: &str) -> Value {
    bun_files(manifest, script, None)
}

/// A `level` of 1 at each of `at`, as the stand-in states them.
fn stated_rows(at: &[i64]) -> Value {
    (at.iter())
        .map(|&t| json!({ "ts_utc": t, "level": 1.0 }))
        .collect()
}

/// Three minutes of FAKE's Friday from its open.
const MINUTES_FROM_OPEN: [i64; 3] = [OPEN_UTC, OPEN_UTC + 60, OPEN_UTC + 120];

/// A read of `product` over `symbol`'s first ten minutes of FAKE's Friday
/// session.
fn first_minutes(product: &str, symbol: &str) -> String {
    format!(
        "/get/{product}?symbols=equity:{symbol}&from={OPEN_UTC}&to={}",
        OPEN_UTC + 600
    )
}

/// `id`'s row of `GET /read/plugins`.
fn plugin_row(kernel: &Kernel, id: &str) -> Value {
    let (code, plugins) = kernel.json("GET", "/read/plugins", "");
    assert_eq!(code, 200, "{plugins}");
    (plugins.as_array().unwrap().iter())
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no {id} in {plugins}"))
}

/// `id`'s health.
fn health(kernel: &Kernel, id: &str) -> Value {
    let (code, health) = kernel.json("GET", &format!("/read/plugins/{id}/health"), "");
    assert_eq!(code, 200, "{health}");
    health
}

/// A source's expected answer, off the vendor's body kept beside it: the check
/// hands the handler `bodies` and no network, a live read still asks the
/// vendor; a version that doubles the level is refused with what was expected
/// and what it got, storing nothing; written with the answer changed too, it
/// is seated, and the write, the versions and the events log each tell it.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn expected_source() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let vendor = Vendor::start();
    vendor.serve("/levels", stated_rows(&MINUTES_FROM_OPEN));
    let fetched = "await fetch(VENDOR, f\"/levels?symbol={ask['asked']}\")";
    let read = LEVELS_PY.replace(
        fetched,
        &format!(
            "json.loads(ask[\"bodies\"][\"levels.json\"]) if \"bodies\" in ask else {fetched}"
        ),
    );
    assert_ne!(read, LEVELS_PY);
    let doubled = read.replace(
        "return [row for row",
        "return [{**row, \"level\": 2 * row[\"level\"]} for row",
    );
    assert_ne!(doubled, read);
    let at = OPEN_UTC + 60;
    let body = json!([{ "ts_utc": OPEN_UTC, "level": 1200 }, { "ts_utc": at, "level": 1500 }]);
    let files = |script: &str, level: u32| {
        let answer = json!({
            "product": "level", "symbol": "equity:TOY", "words": {}, "from": OPEN_UTC, "to": OPEN_UTC + 600,
            "by": "trader", "said": "1,500 a minute after the open",
            "rows": [{ "ts_utc": at, "level": level }],
        });
        let mut files = source_files(
            &levels(&[&vendor.at]),
            script,
            &vendor,
            &vendor,
            plugin_files,
        );
        files.as_array_mut().unwrap().extend([
            json!({ "path": "expected/two-levels/answer.json", "text": answer.to_string() }),
            json!({ "path": "expected/two-levels/bodies/levels.json", "text": body.to_string() }),
        ]);
        files
    };

    let one = first_version(&kernel, "levels", &files(&read, 1500));
    assert!(steps(&one).contains(&"expected ok".to_string()), "{one}");
    let live = super::reference::table(&kernel, &first_minutes("levels.level", "FAKE"));
    assert_eq!(live.len(), 3, "a live read asks the vendor");

    let (code, said) = write(&kernel, "levels", Some(1), &files(&doubled, 1500));
    assert_eq!(
        (code, &said["reason"], &said["fix"]),
        (
            422,
            &json!(
                "expected: two-levels: `level` at 2026-11-13T14:31:00Z expected 1500, got 3000 (the trader said so: 1,500 a minute after the open)"
            ),
            &json!("correct the code; change this answer only on the trader's word")
        ),
        "{said}"
    );
    assert_eq!(versions(&kernel, "levels")["head"], 1);

    let told =
        "two-levels (the trader said so): `level` at 2026-11-13T14:31:00Z was 1500, now 3000";
    let (code, two) = write(&kernel, "levels", Some(1), &files(&doubled, 3000));
    assert_eq!(
        (code, &two["seated"], &two["expected_changed"]),
        (200, &json!(2), &json!([told])),
        "{two}"
    );
    answer_told(&kernel, "plugins/levels", "levels write", told);
}

/// P6, A3: the written source `levels`, reaching one stand-in vendor, is
/// seated by the agent's write alone; `read/plugins` names its host, and the
/// agent's next order after reading it lists `levels@1` reaching it. A second
/// version adding a host answers it in `added`, and the next order's `reach`
/// says it is new in `levels@2`. The agent's `plugins/disable` is 403; the
/// `local` token's stops it, and the agent's next write is stored and seats
/// nothing.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn source_seated() {
    let mut kernel = writing();
    approvals_on(&kernel);
    let local = kernel.token.clone();
    let agent = kernel.rest_agent_token();
    kernel.token = agent.clone();
    let (vendor, added) = (Vendor::start(), Vendor::start());
    vendor.serve("/levels", stated_rows(&MINUTES_FROM_OPEN));

    let one = source_files(
        &levels(&[&vendor.at]),
        LEVELS_PY,
        &vendor,
        &added,
        plugin_files,
    );
    let wrote = first_version(&kernel, "levels", &one);
    assert_eq!(
        (&wrote["hosts"], &wrote["added"]),
        (&json!([vendor.at]), &json!([])),
        "{wrote}"
    );
    assert_eq!(
        steps(&wrote),
        [
            "packages ok",
            "lint ok",
            "types ok",
            "manifest ok",
            "hello ok"
        ],
        "a source runs hello alone: {wrote}"
    );
    let row = plugin_row(&kernel, "levels");
    assert_eq!(
        (&row["source"], &row["written"]),
        (
            &json!("written"),
            &json!({ "head": 1, "seated": 1, "follow": true, "hosts": [vendor.at], "added": [], "upstream": null })
        ),
        "{row}"
    );
    let reached = |kernel: &mut Kernel| {
        let rows = super::reference::table(kernel, &first_minutes("levels.level", "FAKE"));
        assert_eq!(rows.len(), 3);
        let placed = place_and_decline(kernel, &agent);
        let origin = placed["origin"].as_array().unwrap();
        assert_eq!(origin.len(), 1, "{placed}");
        origin[0].clone()
    };
    let origin = reached(&mut kernel);
    assert_eq!(
        (&origin["name"], &origin["reach"]),
        (
            &json!("levels@1"),
            &json!(format!("Reaches {}.", vendor.at))
        ),
        "{origin}"
    );

    let two = source_files(
        &levels(&[&vendor.at, &added.at]),
        LEVELS_PY,
        &vendor,
        &added,
        plugin_files,
    );
    let (code, wrote) = write(&kernel, "levels", Some(1), &two);
    assert_eq!(code, 200, "{wrote}");
    assert_eq!(
        (&wrote["name"], &wrote["seated"], &wrote["added"]),
        (&json!("levels@2"), &json!(2), &json!([added.at])),
        "{wrote}"
    );
    let mut hosts = [vendor.at.clone(), added.at.clone()];
    hosts.sort();
    let origin = reached(&mut kernel);
    assert_eq!(
        (&origin["name"], &origin["reach"]),
        (
            &json!("levels@2"),
            &json!(format!(
                "Reaches {}. New in levels@2: {}.",
                hosts.join(", "),
                added.at
            ))
        ),
        "{origin}"
    );

    let off = json!({ "id": "levels" }).to_string();
    let (code, said) = kernel.json("POST", "/verb/plugins/disable", &off);
    assert_eq!((code, &said["error"]), (403, &json!("scope")), "{said}");
    assert_eq!(health(&kernel, "levels")["state"], "live");
    let (code, row) = kernel.rest_holding(&local, |kernel| {
        kernel.json("POST", "/verb/plugins/disable", &off)
    });
    assert_eq!((code, &row["enabled"]), (200, &json!(false)), "{row}");
    assert_eq!(health(&kernel, "levels")["state"], "off");
    let (code, said) = kernel.json("GET", &first_minutes("levels.level", "FAKE"), "");
    assert_ne!(code, 200, "a stopped source served: {said}");

    let three = source_files(
        &levels(&[&vendor.at, &added.at]),
        &LEVELS_PY.replace("through the plugin's proxy", "through its proxy"),
        &vendor,
        &added,
        plugin_files,
    );
    let (code, wrote) = write(&kernel, "levels", Some(2), &three);
    assert_eq!(code, 200, "{wrote}");
    assert_eq!(
        (&wrote["name"], &wrote["seated"], &wrote["added"]),
        (&json!("levels@3"), &Value::Null, &json!([])),
        "{wrote}"
    );
}

/// P3: the written source `levels`, `files` its version reaching `vendor`
/// and straying to `astray`: its `history` fetches the stand-in through its
/// proxy and serves its rows, each knowable at the instant the vendor states
/// and `stated`; asked for `ASTRAY`, its fetch of a second loopback port it
/// did not declare is refused by its proxy, and that stand-in records
/// nothing. The proxy's sentence is in the 502's reason where
/// `reason_says_why`, and in the process's log.
fn proxied(
    kernel: &Kernel,
    files: &Value,
    vendor: &Vendor,
    astray: &Vendor,
    reason_says_why: bool,
) {
    vendor.serve("/levels", stated_rows(&MINUTES_FROM_OPEN));
    first_version(kernel, "levels", files);

    let rows = super::reference::table(kernel, &first_minutes("levels.level", "FAKE"));
    assert_eq!(rows.len(), 3);
    for (i, at) in MINUTES_FROM_OPEN.iter().enumerate() {
        assert_eq!(rows.cell("ts_utc", i), at.to_string(), "row {i}");
        assert_eq!(rows.cell("level", i), "1.0", "row {i}");
        assert_eq!(rows.cell("knowable_utc", i), at.to_string(), "row {i}");
        assert_eq!(rows.cell("stated", i), "true", "row {i}");
        assert_eq!(rows.cell("version", i), "1", "row {i}");
    }
    let heard: Vec<(String, String)> = (vendor.heard().iter())
        .map(|r| (r.method().to_string(), r.path().to_string()))
        .collect();
    assert_eq!(
        heard,
        [("GET".to_string(), "/levels?symbol=FAKE".to_string())]
    );

    let (code, said) = kernel.json("GET", &first_minutes("levels.level", "ASTRAY"), "");
    let undeclared = format!("add \"{}\" to net.hosts under [grants]", astray.at);
    assert_eq!(code, 502, "{said}");
    if reason_says_why {
        assert!(
            said["reason"].as_str().unwrap().contains(&undeclared),
            "the proxy's refusal: {said}"
        );
    }
    logged(kernel, "levels", &undeclared);
    assert!(astray.heard().is_empty(), "{:?}", astray.heard());
}

/// [`proxied`] in Python, its fetch a request through a `CONNECT`.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn source_proxy() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    let files = source_files(
        &levels(&[&vendor.at]),
        LEVELS_PY,
        &vendor,
        &astray,
        plugin_files,
    );
    proxied(&kernel, &files, &vendor, &astray, true);
}

/// Until `id`'s log tail holds a line holding `text`, within the hang guard.
fn logged(kernel: &Kernel, id: &str, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let health = health(kernel, id);
        let tail = health["processes"][0]["log_tail"].as_array().unwrap();
        if (tail.iter().filter_map(Value::as_str)).any(|line| line.contains(text)) {
            return;
        }
        assert!(Instant::now() < deadline, "no {text} in {health}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The key the trader types for `keylevels`: synthetic, and never to reach
/// a process.
const KEY: &str = "made-up-key-7c1a2e";

/// `keylevels`' manifest: a Python source of `keylevels.level` at
/// `history` whose key, typed in its form, reaches `vendor` alone.
fn keylevels(vendor: &str) -> String {
    format!(
        r#"id = "keylevels"
name = "Key levels"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]

[[sources]]
id = "keylevels"
reads = [{{ class = "equity", product = "keylevels.level", span = "history" }}]

[[products]]
name = "level"
description = "The level the stand-in vendor states at each instant, for its key."
shape = "values"
columns = [
  {{ name = "ts_utc", type = "int" }},
  {{ name = "level", type = "float" }},
]

[sign_in]
kind = "key"
hosts = ["{vendor}"]

[[link]]
form = "keylevels"
kind = "fields"
group = "Data"
title = "Key levels"
lede = "Paste the stand-in vendor's key."
next = "Paste the key"
risk = "No money moves."
act = "Link"
brief = {{ why = "It reads levels.", reads = "Levels.", never = "Orders.", need = "A key." }}
fields = [{{ name = "key", label = "API key", kind = "secret" }}]
"#
    )
}

/// `keylevels`' script: each call logs the login its hello carried; its
/// `check` and `history` send the key's marker to the vendor at `VENDOR_AT`
/// through the relay on a `GET`; asked for `ASTRAY` it sends it toward
/// `ASTRAY_AT`, for `POSTED` on a `POST`, for `SOCKET` on a websocket
/// upgrade, and answers the relay's refusal.
const KEYLEVELS_PY: &str = r#"import http.client
import json
import urllib.parse

import taji
from taji import net

p = taji.plugin()
VENDOR = "VENDOR_AT"
ASTRAY = "ASTRAY_AT"
UPGRADE = {
    "Upgrade": "websocket",
    "Connection": "Upgrade",
    "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ==",
    "Sec-WebSocket-Version": "13",
}


def relayed(method, url, headers):
    """`method url` through the relay, the key's marker in `x-api-key`: the answer's status and text."""
    print("login", json.dumps(p.login))
    secrets = (p.login or {}).get("secrets") or {}
    u = urllib.parse.urlsplit(url)
    target = u.path + (f"?{u.query}" if u.query else "")
    conn = http.client.HTTPConnection(u.netloc, timeout=30)
    conn.request(method, target, headers={"x-api-key": secrets.get("key", ""), **headers})
    answer = conn.getresponse()
    return answer.status, answer.read().decode()


@p.check
def check():
    status, said = relayed("GET", net.relay_http(VENDOR) + "/check", {})
    if status != 200:
        raise taji.Refused(401, "unauthorized", said)


@p.read("keylevels.level")
def read(ask):
    asked = ask["asked"]
    if asked == "ASTRAY":
        status, said = relayed("GET", net.relay_http(ASTRAY) + "/levels", {})
    elif asked == "POSTED":
        status, said = relayed("POST", net.relay_http(VENDOR) + "/levels", {})
    elif asked == "SOCKET":
        status, said = relayed("GET", net.relay_ws(VENDOR, "/stream"), UPGRADE)
    else:
        status, said = relayed("GET", net.relay_http(VENDOR) + f"/levels?symbol={asked}", {})
    if status != 200:
        raise taji.Refused(status, "relay", said)
    return [row for row in json.loads(said) if ask["from"] <= row["ts_utc"] < ask["to"]]


p.run()
"#;

/// `keylevels`' Python version, reaching `vendor` and straying to `astray`.
fn keyed_files(vendor: &Vendor, astray: &Vendor) -> Value {
    source_files(
        &keylevels(&vendor.at),
        KEYLEVELS_PY,
        vendor,
        astray,
        plugin_files,
    )
}

/// `id`'s key, [`KEY`], typed through the sheet by the `local` token `kernel`
/// holds; the agent's token is 403 `secret`.
fn type_key(kernel: &mut Kernel, agent: &str, id: &str) {
    let (code, minted) = kernel.json(
        "POST",
        "/verb/link/vault/mint",
        r#"{"password":"a throwaway"}"#,
    );
    assert_eq!(code, 200, "{minted}");
    let link = json!({ "provider": id, "key": KEY }).to_string();
    let (code, said) = kernel.rest_holding(agent, |kernel| {
        kernel.json("POST", "/verb/link/data/link", &link)
    });
    assert_eq!((code, &said["error"]), (403, &json!("secret")), "{said}");
    let sheet = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/sheet", "").1,
    ));
    let (code, said) = kernel.rest_holding(&sheet, |kernel| {
        kernel.json("POST", "/verb/link/data/link", &link)
    });
    assert_eq!(code, 200, "{said}");
}

/// K3, K4: `keylevels`, `files` its version reaching `vendor` and straying
/// to `astray`, is written by the agent's token and seated. Its key is typed
/// through the sheet's `link/data/link`, which the agent's token is refused
/// (403 `secret`): the source's `check` and `history` then carry its marker,
/// which the hello greeted it with, and the stand-in receives the key on
/// those `GET`s. A marker sent toward a host its `[sign_in] hosts` does not
/// name, on a `POST`, or on a websocket upgrade is refused by the relay, and
/// neither stand-in records a request for them; the relay's sentence is in
/// the 502's reason for each of `in_reason`, and in the process's log for the
/// rest. None the stand-in records but those `GET`s holds the key, nor does
/// the process's log. The stand-in records an upgrade sent straight to it, so
/// its silence is the relay's. `kernel`'s token is its own again after.
fn keyed(kernel: &mut Kernel, files: &Value, vendor: &Vendor, astray: &Vendor, in_reason: &[&str]) {
    let local = kernel.token.clone();
    let agent = kernel.rest_agent_token();
    vendor.serve("/levels", stated_rows(&MINUTES_FROM_OPEN));
    vendor.serve("/check", json!({ "ok": true }));
    kernel.token = agent.clone();
    first_version(kernel, "keylevels", files);
    assert!(vendor.heard().is_empty(), "{:?}", vendor.heard());

    kernel.token = local.clone();
    type_key(kernel, &agent, "keylevels");

    kernel.token = agent;
    let rows = super::reference::table(kernel, &first_minutes("keylevels.level", "FAKE"));
    assert_eq!(rows.len(), 3);
    let keyed = vendor.heard();
    let paths: Vec<(&str, &str)> = (keyed.iter()).map(|r| (r.method(), r.path())).collect();
    assert_eq!(
        paths,
        [("GET", "/check"), ("GET", "/levels?symbol=FAKE")],
        "{keyed:?}"
    );
    assert!(keyed.iter().all(|r| r.holds(KEY)), "{keyed:?}");

    let undeclared = format!("add \"{}\" to hosts under [sign_in]", astray.at);
    for (refused, sentence) in [
        ("ASTRAY", undeclared.as_str()),
        ("POSTED", "a secret in a POST to"),
        ("SOCKET", "relay opens no websocket holding a secret"),
    ] {
        let (code, said) = kernel.json("GET", &first_minutes("keylevels.level", refused), "");
        assert_eq!(code, 502, "{refused}: {said}");
        if in_reason.contains(&refused) {
            assert!(
                said["reason"].as_str().unwrap().contains(sentence),
                "{refused}, the relay's refusal: {said}"
            );
        } else {
            logged(kernel, "keylevels", sentence);
        }
        assert_eq!(
            vendor.heard().len(),
            keyed.len(),
            "{refused} reached the vendor: {:?}",
            vendor.heard()
        );
        assert!(astray.heard().is_empty(), "{refused}: {:?}", astray.heard());
    }

    let told = health(kernel, "keylevels");
    let tail = told["processes"][0]["log_tail"].as_array().unwrap();
    let logins: Vec<&str> = (tail.iter().filter_map(Value::as_str))
        .filter(|line| line.starts_with("login "))
        .collect();
    assert!(!logins.is_empty(), "{told}");
    for line in &logins {
        assert!(line.contains("taji-ref-"), "the hello's marker: {line}");
    }
    assert!(!told.to_string().contains(KEY), "{told}");

    let ask = format!("ws://{}/stream", vendor.at)
        .into_client_request()
        .unwrap();
    let (mut socket, _) =
        tungstenite::client(ask, std::net::TcpStream::connect(&vendor.at).unwrap()).unwrap();
    socket.send(Message::text("echo")).unwrap();
    assert_eq!(socket.read().unwrap(), Message::text("echo"));
    let heard = vendor.heard();
    assert_eq!(heard.len(), keyed.len() + 1, "{heard:?}");
    assert!(heard.last().unwrap().upgrade(), "{heard:?}");
    kernel.token = local;
}

/// [`keyed`] in Python, its marker in a header of each request.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn source_keyed() {
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    let files = keyed_files(&vendor, &astray);
    keyed(
        &mut writing(),
        &files,
        &vendor,
        &astray,
        &["ASTRAY", "POSTED", "SOCKET"],
    );
}

/// `read/link/forms` carries the keyed source's form with the one host its
/// key is sent to.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn sheet_hosts() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    first_version(&kernel, "keylevels", &keyed_files(&vendor, &astray));
    let (code, forms) = kernel.json("GET", "/read/link/forms", "");
    assert_eq!(code, 200, "{forms}");
    let form = (forms["forms"].as_array().unwrap().iter())
        .find(|f| f["plugin"] == "keylevels")
        .unwrap_or_else(|| panic!("{forms}"));
    assert_eq!(form["hosts"], json!([vendor.at]), "{form}");
}

/// `levels`' script in TypeScript: its `history` the rows of `[from, to)`
/// the vendor at `VENDOR_AT` sends first on a websocket to `/levels`,
/// through its proxy by `socket()` (Bun's `fetch` sends a plain `http` url to
/// a proxy as a request the proxy refuses, not through a `CONNECT`); asked
/// for `ASTRAY` it first opens one to `ASTRAY_AT` and answers its refusal.
/// Its `stream` pushes what the vendor sends on `/live`.
const LEVELS_TS: &str = r#"import { Refused, plugin, socket } from "@taji/process";

const p = plugin();
const VENDOR = "VENDOR_AT";
const ASTRAY = "ASTRAY_AT";

type Level = { ts_utc: number; level: number };

/** The rows the vendor at `at` sends first on a websocket to `path`, through the plugin's proxy. */
function fetched(at: string, path: string): Promise<Level[]> {
  return new Promise((sent, failed) => {
    const ws = socket(`ws://${at}${path}`);
    ws.onmessage = (m) => {
      sent(JSON.parse(String(m.data)));
      ws.close();
    };
    ws.onerror = () => failed(new Refused(403, "astray", `no websocket to ${at}: its proxy refused it`));
  });
}

p.read("levels.level", async (ask) => {
  if (ask.asked === "ASTRAY") await fetched(ASTRAY, "/levels");
  const rows = await fetched(VENDOR, `/levels?symbol=${ask.asked}`);
  return rows.filter((row) => (ask.from ?? -Infinity) <= row.ts_utc && row.ts_utc < (ask.to ?? Infinity));
});

p.stream(async (sub) => {
  p.push(sub.sub, await fetched(VENDOR, `/live?symbol=${sub.asked}`));
});

p.run();
"#;

/// `keylevels`' script in TypeScript: each call logs the login its hello
/// carried; its `check` and `history` send the key's marker to the vendor at
/// `VENDOR_AT` through the relay on a `GET` by `fetch`; asked for `ASTRAY` it
/// sends it toward `ASTRAY_AT`, for `POSTED` on a `POST`, and for `SOCKET`
/// in the query of a websocket through `socket()`, and answers the relay's
/// refusal: its status and text, or a websocket's error, which carries none.
const KEYLEVELS_TS: &str = r#"import { Refused, plugin, relayHttp, relayWs, socket } from "@taji/process";

const p = plugin();
const VENDOR = "VENDOR_AT";
const ASTRAY = "ASTRAY_AT";

type Level = { ts_utc: number; level: number };

/** The key's marker, as the hello carried it, logging the login. */
function marker(): string {
  console.log("login", JSON.stringify(p.login));
  return p.login?.secrets.key ?? "";
}

/** `method url` through the relay, the key's marker in `x-api-key`: the answer's status and text. */
async function relayed(method: string, url: string): Promise<[number, string]> {
  const answer = await fetch(url, { method, headers: { "x-api-key": marker() } });
  return [answer.status, await answer.text()];
}

/** A websocket to the vendor through the relay, the key's marker in its query: 200 and no rows if it opens. */
function upgraded(): Promise<[number, string]> {
  return new Promise((answered) => {
    const ws = socket(relayWs(VENDOR, `/stream?key=${marker()}`));
    ws.onopen = () => {
      ws.close();
      answered([200, "[]"]);
    };
    ws.onerror = () => answered([403, "the relay refused the websocket"]);
  });
}

p.check(async () => {
  const [status, said] = await relayed("GET", `${relayHttp(VENDOR)}/check`);
  if (status !== 200) throw new Refused(401, "unauthorized", said);
});

p.read("keylevels.level", async (ask) => {
  const [status, said] =
    ask.asked === "ASTRAY"
      ? await relayed("GET", `${relayHttp(ASTRAY)}/levels`)
      : ask.asked === "POSTED"
        ? await relayed("POST", `${relayHttp(VENDOR)}/levels`)
        : ask.asked === "SOCKET"
          ? await upgraded()
          : await relayed("GET", `${relayHttp(VENDOR)}/levels?symbol=${ask.asked}`);
  if (status !== 200) throw new Refused(status, "relay", said);
  const rows: Level[] = JSON.parse(said);
  return rows.filter((row) => (ask.from ?? -Infinity) <= row.ts_utc && row.ts_utc < (ask.to ?? Infinity));
});

p.run();
"#;

/// [`keyed`] and [`proxied`] in TypeScript on one kernel, `keylevels` and
/// `levels` each reaching a stand-in of its own: the relay's sentence for a
/// websocket, which carries none to the script, is read in the process's
/// log, as is the proxy's for `ASTRAY`.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn ts_source() {
    let mut kernel = writing();
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    let files = source_files(
        &on_bun(&keylevels(&vendor.at)),
        KEYLEVELS_TS,
        &vendor,
        &astray,
        on_bun_files,
    );
    keyed(&mut kernel, &files, &vendor, &astray, &["ASTRAY", "POSTED"]);

    kernel.token = kernel.rest_agent_token();
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    let files = source_files(
        &on_bun(&levels(&[&vendor.at])),
        LEVELS_TS,
        &vendor,
        &astray,
        on_bun_files,
    );
    proxied(&kernel, &files, &vendor, &astray, false);
}

/// Lines of [`chunked_vendor`]'s answer before it waits to end it.
const CHUNKED_LINES: i64 = 3;

/// A stand-in vendor on `127.0.0.1` answering one request chunked, a JSON
/// `level` row a line: its address, the request's head, and the gate that
/// ends the answer once sent to or dropped, so rows read before then arrived
/// before its end.
fn chunked_vendor() -> (String, mpsc::Receiver<String>, mpsc::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let (heard, head) = mpsc::channel();
    let (end, ending) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") && reader.read_line(&mut head).unwrap() > 0 {}
        heard.send(head).unwrap();
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
            )
            .unwrap();
        for i in 0..CHUNKED_LINES {
            let line = format!("{}\n", json!({ "ts_utc": OPEN_UTC + 60 * i, "level": 1.0 }));
            // A failed write is the test over, its kernel gone.
            if write!(stream, "{:x}\r\n{line}\r\n", line.len()).is_err() {
                return;
            }
        }
        let _ = ending.recv();
        let _ = stream.write_all(b"0\r\n\r\n");
    });
    (at, head, end)
}

/// A TypeScript source whose sub reads `VENDOR_AT`'s keyed `GET /stream`
/// through the relay, pushing each line as it arrives.
const STREAMLEVELS_TS: &str = r#"import { plugin, relayHttp } from "@taji/process";

const p = plugin();

p.check(() => {});
p.read("keylevels.level", () => []);

p.stream(async (sub) => {
  console.log("login", JSON.stringify(p.login));
  const answer = await fetch(`${relayHttp("VENDOR_AT")}/stream`, {
    headers: { "x-api-key": p.login?.secrets.key ?? "" },
    signal: sub.signal,
  });
  const text = new TextDecoder();
  let held = "";
  const reader = answer.body!.getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    const lines = (held + text.decode(value, { stream: true })).split("\n");
    held = lines.pop() ?? "";
    for (const line of lines) p.push(sub.sub, [JSON.parse(line)]);
  }
  p.end(sub.sub, 503, "the vendor's answer ended");
});

p.run();
"#;

/// K4: a written source's sub reads a keyed vendor's chunked `GET` through the
/// relay: its rows arrive before the answer ends, the vendor is sent the key
/// and the plugin holds its marker alone.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn a_written_source_streams_a_keyed_http_answer() {
    let mut kernel = writing();
    let (vendor, head, end) = chunked_vendor();
    let manifest =
        on_bun(&keylevels(&vendor)).replace("span = \"history\"", "span = \"live\", delay_s = 0");
    let files = on_bun_files(&manifest, &STREAMLEVELS_TS.replace("VENDOR_AT", &vendor));
    let local = kernel.token.clone();
    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&agent, |kernel| first_version(kernel, "keylevels", &files));
    type_key(&mut kernel, &agent, "keylevels");
    assert_eq!(kernel.token, local);

    let mut market = super::stream::open(&kernel, "/ws/market", json!({}));
    super::stream::send(
        &mut market,
        json!({"type": "stream", "id": "levels", "product": "keylevels.level", "symbols": ["equity:FAKE"]}),
    );
    let mut at = BTreeSet::new();
    // The vendor's answer has not ended: rows that arrive arrived before its end.
    while at.len() < CHUNKED_LINES as usize {
        let (_, batch) = super::stream::until(&mut market, "a pushed row", |(header, batch)| {
            header["type"] == "rows" && batch.as_ref().is_some_and(|b| b.num_rows() > 0)
        });
        let batch = batch.unwrap();
        let ts = batch.column_by_name("ts_utc").unwrap();
        at.extend(ts.as_primitive::<Int64Type>().values().iter().copied());
    }
    drop(end);

    let head = head.recv_timeout(Duration::ZERO).unwrap();
    assert!(head.contains(&format!("x-api-key: {KEY}\r\n")), "{head}");
    let told = health(&kernel, "keylevels").to_string();
    assert!(told.contains("taji-ref-"), "the plugin's login: {told}");
    assert!(!told.contains(KEY), "{told}");
}

/// K4, P1, P3, A2: each manifest written code may not have is `409 manifest`
/// with the sentence naming what to change, and nothing is stored: `[sign_in]
/// posts`, `bars` in `[[sources]]`, `[[kernel.verbs]]`, a wildcard host, an
/// address that is not loopback, a first-party id, a `lock`, a `packages`
/// entry naming a URL, a `package.json` holding `scripts` or a `file:`
/// dependency, a `.npmrc` and a `tsconfig.json`.
#[test]
fn manifest_refused() {
    let mut kernel = writing();
    kernel.token = kernel.rest_agent_token();
    let source = levels(&["api.example.com"]);
    let python = |manifest: &str| plugin_files(manifest, LEVELS_PY);
    let bun = |extra: Value| {
        let mut files = vec![
            json!({ "path": "main.ts", "text": "export {};\n" }),
            json!({ "path": "taji-plugin.toml", "text": on_bun(&source) }),
        ];
        files.push(extra);
        Value::Array(files)
    };
    let refused = [
        (
            "levels",
            python(&format!(
                "{source}\n[sign_in]\nkind = \"key\"\nhosts = [\"api.example.com\"]\nposts = [\"https://api.example.com/orders\"]\n"
            )),
            "[sign_in] `posts`",
        ),
        (
            "levels",
            python(&source.replace(
                "product = \"levels.level\", span = \"history\"",
                "product = \"bars\", span = \"history\"",
            )),
            "reads `bars`, a core hub product",
        ),
        (
            "levels",
            python(&format!(
                "{source}\n[[kernel.verbs]]\nroute = \"levels/refresh\"\ndescription = \"Refetch.\"\nschema = {{ type = \"object\" }}\n"
            )),
            "[[kernel.verbs]] `levels/refresh`",
        ),
        (
            "levels",
            python(&levels(&["*.example.com"])),
            "`*.example.com`, a wildcard",
        ),
        (
            "levels",
            python(&levels(&["192.0.2.7:443"])),
            "\"192.0.2.7:443\" is an address",
        ),
        (
            "yahoo",
            python(&source.replace("\"levels", "\"yahoo")),
            "a first-party provider's or venue's",
        ),
        (
            "levels",
            python(&source.replace(
                "[process.python]\n",
                "[process.python]\nlock = \"requirements.txt\"\n",
            )),
            "[process.python] `lock`",
        ),
        (
            "levels",
            python(&source.replace(
                "[process.python]\n",
                "[process.python]\npackages = [\"x @ https://example.com/x-1.0.whl\"]\n",
            )),
            "a URL",
        ),
        (
            "levels",
            bun(
                json!({ "path": "package.json", "text": r#"{"scripts": {"postinstall": "true"}}"# }),
            ),
            "`package.json` holds `scripts`",
        ),
        (
            "levels",
            bun(
                json!({ "path": "package.json", "text": r#"{"dependencies": {"left-pad": "file:../left-pad"}}"# }),
            ),
            "no registry semver range",
        ),
        (
            "levels",
            bun(json!({ "path": ".npmrc", "text": "registry=https://registry.example.com/\n" })),
            "`.npmrc` is a tool's own file",
        ),
        (
            "levels",
            bun(json!({ "path": "tsconfig.json", "text": "{}\n" })),
            "`tsconfig.json` is a tool's own file",
        ),
    ];
    for (id, files, sentence) in refused {
        let (code, said) = write(&kernel, id, None, &files);
        assert_eq!(
            (code, &said["error"]),
            (409, &json!("manifest")),
            "{sentence}: {said}"
        );
        assert!(
            said["reason"].as_str().unwrap().contains(sentence),
            "{sentence}: {said}"
        );
    }
    for id in ["levels", "yahoo"] {
        let (code, said) = kernel.json("GET", &format!("/read/plugins/{id}/versions"), "");
        assert_eq!((code, &said["error"]), (404, &json!("not_found")), "{said}");
        assert!(
            !kernel.root.path().join("state/plugins").join(id).exists(),
            "{id} stored"
        );
    }
}

/// C4: a networked source's rows on its own times and on Taji's. On a clock
/// standing at 15:00:30 of FAKE's Friday session, so a row it pushes enters
/// at 15:01, after the Keep at 15:00:30, the source backfills two
/// rows, stated at 14:40 and 14:50: a study of them leads with the stated
/// label and its badge reads "tested on the source's times:". Its card is
/// kept; then the source pushes a row dated 14:55:30, which no read as of
/// 14:56 serves, but one as of its receipt does, unstated. Relaunched
/// after the close, the vendor now stating two more rows at 15:30 and
/// 16:30, the kept study runs again, and its count since Keep is the pushed
/// row's period alone.
#[test]
#[ignore = "runs Python: generative_gate.sh m7"]
fn stated_times() {
    let started = OPEN_UTC + 30 * 60 + 30;
    let mut kernel = boot_with(tempfile::tempdir().unwrap(), |command| {
        let at = jiff::Timestamp::from_second(started).unwrap();
        command.env("TAJI_CLOCK", at.to_string());
    });
    let agent = kernel.rest_agent_token();
    let (vendor, astray) = (Vendor::start(), Vendor::start());
    let backfilled = [OPEN_UTC + 10 * 60, OPEN_UTC + 20 * 60];
    // Far enough back that a read as of just after it is not a read at now (`NOW_SLACK`, a minute).
    let pushed = started - 300;
    let later = [OPEN_UTC + 60 * 60, OPEN_UTC + 120 * 60];
    vendor.serve("/levels", stated_rows(&backfilled));
    vendor.serve("/live", stated_rows(&[pushed]));
    let files = source_files(
        &levels(&[&vendor.at]),
        LEVELS_PY,
        &vendor,
        &astray,
        plugin_files,
    );
    kernel.rest_holding(&agent, |kernel| first_version(kernel, "levels", &files));

    let desk = first_desk(&kernel);
    let spec = json!({
        "events": {"product": "levels.level", "where": {"level": {"above": 0}},
                   "symbols": ["equity:FAKE"], "timeframe": "1m"},
        "horizons": [5],
    });
    let (code, ran) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({ "recipe": { "steps": [{ "study": spec }] } }).to_string(),
    );
    assert_eq!(code, 200, "{ran}");
    let study = study_of(&ran);
    let card = ended(&kernel, &desk, &ran);
    let label = "On the source's own times, which Taji cannot check.";
    assert_eq!(card["stated"], label, "{card}");
    let (code, badge) = kernel.json(
        "GET",
        &format!("/read/desk/{desk}/badge?product=levels.level&column=level"),
        "",
    );
    assert_eq!(code, 200, "{badge}");
    assert_eq!(badge["study"], json!(study), "{badge}");
    assert!(
        badge["text"]
            .as_str()
            .unwrap()
            .starts_with("tested on the source's times: "),
        "{badge}"
    );
    let (code, kept) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/layout/keep"),
        &json!({ "pane": ran["view"]["pane"] }).to_string(),
    );
    assert_eq!(code, 200, "{kept}");
    let read = |kernel: &Kernel| {
        let (code, run) = kernel.json("GET", &format!("/read/desk/{desk}/studies/{study}"), "");
        assert_eq!(code, 200, "{run}");
        run
    };
    let kept_utc = read(&kernel)["kept_utc"].as_i64().unwrap();

    let mut market = super::stream::open(&kernel, "/ws/market", json!({}));
    super::stream::send(
        &mut market,
        json!({"type": "stream", "id": "levels", "product": "levels.level", "symbols": ["equity:FAKE"]}),
    );
    super::stream::until(&mut market, "the pushed row", |(header, batch)| {
        header["type"] == "rows"
            && batch.as_ref().is_some_and(|b| {
                (b.column_by_name("ts_utc")
                    .unwrap()
                    .as_primitive::<Int64Type>())
                .values()
                .contains(&pushed)
            })
    });
    // As of `at`, a read reaches no later than `at`.
    let until = |at: i64| {
        format!(
            "/get/levels.level?symbols=equity:FAKE&from={}&to={at}&at={at}",
            pushed - 60
        )
    };
    let early = super::reference::table(&kernel, &until(pushed + 30));
    assert_eq!(early.len(), 0, "served before its receipt");
    let served = super::reference::table(
        &kernel,
        &format!(
            "/get/levels.level?symbols=equity:FAKE&from={}&to={}",
            pushed - 60,
            pushed + 60
        ),
    );
    assert_eq!(served.len(), 1);
    assert_eq!(served.cell("ts_utc", 0), pushed.to_string());
    assert_eq!(served.cell("stated", 0), "false");
    let receipt: i64 = served.cell("knowable_utc", 0).parse().unwrap();
    assert!(
        receipt >= kept_utc,
        "{receipt} received before Keep at {kept_utc}"
    );
    let at_receipt = super::reference::table(&kernel, &until(receipt));
    assert_eq!(at_receipt.len(), 1);
    assert_eq!(at_receipt.cell("ts_utc", 0), pushed.to_string());
    drop(market);

    vendor.serve("/levels", stated_rows(&[backfilled, later].concat()));
    let root = quit(kernel);
    let kernel = boot_with(root, |command| {
        command.env("TAJI_CLOCK", WRITTEN_AT);
    });
    let card = kernel.settled("run again", || {
        let run = read(&kernel);
        (run["state"] == "done" && !run["card"]["since_kept"].is_null())
            .then(|| run["card"].clone())
    });
    assert_eq!(card["stated"], label, "{card}");
    assert_eq!(card["rows"][0]["events"], 5, "{card}");
    assert_eq!(card["since_kept"]["n"], 1, "{card}");
}

/// `gatepane`'s manifest: one pane, no `[process]`.
const GATEPANE: &str = r#"id = "gatepane"
name = "Gate pane"
version = "0.1.0"
taji = ">=0.4, <0.5"

[[ui.panes]]
kind = "gatepane.board"
label = "Board"
"#;

/// `gatepane`'s own file beside its entry.
const GATEPANE_TABLE: &str = r#"export function Table(p: { place: string }) {
  return <table><tbody><tr><td>{p.place}</td></tr></tbody></table>;
}
"#;

/// `gatepane`'s version files: its entry, `import` on line 2, drawing its
/// `./table`.
fn gatepane(import: &str) -> Value {
    let entry = format!(
        "import {{ definePlugin, type PaneProps }} from \"@taji/plugin\";\n{import}\nimport {{ Table }} from \"./table\";\n\nfunction Board(p: PaneProps) {{\n  return <Table place={{p.place}} />;\n}}\n\nexport default definePlugin({{ id: \"gatepane\", panes: [{{ kind: \"gatepane.board\", label: \"Board\", Body: Board }}] }});\n"
    );
    json!([
        { "path": "taji-plugin.toml", "text": GATEPANE },
        { "path": "ui/plugin.tsx", "text": entry },
        { "path": "ui/table.tsx", "text": GATEPANE_TABLE },
    ])
}

/// [`windowed`] with the agent's token.
fn paned() -> Kernel {
    let mut kernel = windowed();
    kernel.token = kernel.rest_agent_token();
    kernel
}

/// A kernel serving the built page (`pnpm --filter @taji/ui build`), whose
/// bundle holds the frame runtime, with the `local` token.
fn windowed() -> Kernel {
    let ui = Path::new(env!("TAJI_CHECKOUT")).join("ui/dist");
    assert!(
        ui.join("frame/runtime/0/boot.js").is_file(),
        "build the page first: pnpm --filter @taji/ui build"
    );
    boot_with(tempfile::tempdir().unwrap(), |command| {
        command.env("TAJI_UI_DIR", &ui);
    })
}

/// `layout/add_pane` of `kind` on the first desk: its status and answer.
fn add_pane(kernel: &Kernel, kind: &str) -> (u16, Value) {
    let desk = first_desk(kernel);
    kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/layout/add_pane"),
        &json!({ "kind": kind }).to_string(),
    )
}

/// M9: a pane-only write answers `gatepane@1`, its check's `pane` step
/// passing; its `read/plugins` row carries `ui`; `layout/add_pane` refuses
/// its kind before the write and admits it after.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_write() {
    let kernel = paned();
    let (code, refused) = add_pane(&kernel, "gatepane.board");
    assert_eq!(
        (code, &refused["error"]),
        (409, &json!("declined")),
        "{refused}"
    );
    let wrote = first_version(&kernel, "gatepane", &gatepane(""));
    assert!(steps(&wrote).contains(&"pane ok".to_string()), "{wrote}");
    let row = plugin_row(&kernel, "gatepane");
    assert_eq!(
        (&row["source"], &row["ui"]["frame"]),
        (&json!("written"), &json!("/plugin/gatepane/frame")),
        "{row}"
    );
    let (code, added) = add_pane(&kernel, "gatepane.board");
    assert_eq!(code, 200, "{added}");
    let desk = first_desk(&kernel);
    let (code, layout) = kernel.json("GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(code, 200, "{layout}");
    assert!(
        (layout["panes"].as_array().unwrap().iter())
            .any(|p| p["paneId"] == added["pane_ids"][0] && p["kind"] == "gatepane.board"),
        "{layout}"
    );
}

/// M9: a pane importing `lodash` is 422 naming `ui/plugin.tsx` at its line
/// and column, and stores nothing: no version, no row.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_refused() {
    let kernel = paned();
    let (code, said) = write(
        &kernel,
        "gatepane",
        None,
        &gatepane("import _ from \"lodash\";"),
    );
    assert_eq!((code, &said["error"]), (422, &json!("check")), "{said}");
    let found = (said["report"]["diagnostics"].as_array().unwrap().iter())
        .find(|d| d["rule"] == "lint/style/noRestrictedImports")
        .unwrap_or_else(|| panic!("{said}"));
    assert_eq!(
        (&found["file"], &found["line"]),
        (&json!("ui/plugin.tsx"), &json!(2)),
        "{said}"
    );
    assert!(found["column"].as_u64().is_some_and(|c| c > 0), "{said}");
    let (code, versions) = kernel.json("GET", "/read/plugins/gatepane/versions", "");
    assert_eq!(code, 404, "{versions}");
    let (_, plugins) = kernel.json("GET", "/read/plugins", "");
    assert!(
        !(plugins.as_array().unwrap().iter()).any(|row| row["id"] == "gatepane"),
        "{plugins}"
    );
}

/// M9: a pane-only plugin written once cold, then 20 times warm, each a
/// changed source; prints p50, p95 and the slowest warm answer, which is at
/// most 200 ms (§11 names no statistic, so every warm write binds).
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_write_budget() {
    let kernel = paned();
    let cold = Instant::now();
    first_version(&kernel, "gatepane", &gatepane("// edit 0"));
    let cold = cold.elapsed();
    let mut warm = Vec::new();
    for edit in 1..=20u32 {
        let files = gatepane(&format!("// edit {edit}"));
        let at = Instant::now();
        let (code, wrote) = write(&kernel, "gatepane", Some(edit), &files);
        warm.push(at.elapsed());
        assert_eq!(code, 200, "{wrote}");
        assert_eq!(
            wrote["name"],
            json!(format!("gatepane@{}", edit + 1)),
            "{wrote}"
        );
    }
    warm.sort();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    let slowest = warm[warm.len() - 1];
    println!(
        "pane_write_budget: cold {:.0} ms, warm p50 {:.0} ms, p95 {:.0} ms, slowest {:.0} ms",
        ms(&cold),
        ms(&warm[warm.len() / 2]),
        ms(&warm[(warm.len() * 95).div_ceil(100) - 1]),
        ms(&slowest)
    );
    assert!(
        slowest <= Duration::from_millis(200),
        "the slowest warm write took {:.0} ms: {warm:?}",
        ms(&slowest)
    );
}

/// The quoted values in `html` after each `attribute="`.
fn quoted<'a>(html: &'a str, attribute: &str) -> Vec<&'a str> {
    let open = format!("{attribute}=\"");
    (html.match_indices(&open))
        .filter_map(|(at, _)| html[at + open.len()..].split('"').next())
        .collect()
}

/// Each module specifier `code` names: a string after `from`, after
/// `import`, or after `import(`.
fn specifiers(code: &str) -> Vec<&str> {
    ["from", "import"]
        .iter()
        .flat_map(|word| code.match_indices(word).map(move |(at, _)| at + word.len()))
        .filter_map(|at| {
            let rest = code[at..].trim_start();
            let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split(quote).next()
        })
        .collect()
}

/// M9: `gatepane`'s frame document maps exactly `taji_host::pane::RUNTIME_IMPORTS`;
/// every URL it names, its sheets, its map's
/// targets, its boot and the pane's entry, is 200; the entry, one bundle
/// with its `./table` inlined, imports nothing the map does not name.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_serves() {
    let kernel = paned();
    first_version(&kernel, "gatepane", &gatepane(""));
    let get = |path: &str| {
        let (code, body) = kernel.ask("GET", path, "").expect("the kernel answers");
        (code, String::from_utf8_lossy(&body).into_owned())
    };
    let (code, document) = get("/plugin/gatepane/frame");
    assert_eq!(code, 200, "{document}");
    let map = (document.split("<script type=\"importmap\">").nth(1))
        .and_then(|rest| rest.split("</script>").next())
        .unwrap_or_else(|| panic!("no import map: {document}"));
    let map: Value = serde_json::from_str(map).unwrap();
    let imports = map["imports"].as_object().unwrap();
    let keys: std::collections::BTreeSet<&str> = imports.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "react",
            "react/jsx-runtime",
            "react-dom",
            "@taji/plugin",
            "@taji/plugin/chart",
            "@taji/plugin/kit"
        ]
        .into(),
        "{document}"
    );

    let entry = quoted(&document, "data-module");
    assert_eq!(entry.len(), 1, "{document}");
    let urls: Vec<&str> = (quoted(&document, "href").into_iter())
        .chain(quoted(&document, "src"))
        .chain(entry.iter().copied())
        .chain(imports.values().map(|url| url.as_str().unwrap()))
        .collect();
    assert_eq!(urls.len(), 20, "{document}");
    for url in &urls {
        let (code, body) = get(url);
        assert_eq!(code, 200, "{url}: {body}");
    }

    let (_, code) = get(entry[0]);
    let named = specifiers(&code);
    for own in ["@taji/plugin", "react/jsx-runtime"] {
        assert!(
            named.contains(&own),
            "{own} not found among {named:?}: {code}"
        );
    }
    let unmapped: Vec<&&str> = (named.iter()).filter(|s| !keys.contains(**s)).collect();
    assert!(unmapped.is_empty(), "{unmapped:?}: {code}");
}

/// `gatepane`'s entry: a kit `Table` of `d3-scale`'s ticks in a kit `Dialog`.
const GATEPANE_PACKAGED: &str = r#"import { useState } from "react";
import { definePlugin } from "@taji/plugin";
import { Dialog, Table, type Columns } from "@taji/plugin/kit";
import { scaleLinear } from "d3-scale";

type Tick = { at: number };
const columns: Columns<Tick> = [{ id: "at", header: "At", cell: (c) => String(c.row.original.at) }];

function Board() {
  const [open, setOpen] = useState(true);
  const rows = scaleLinear().domain([0, 1]).ticks(4).map((at) => ({ at }));
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Popup>
          <Dialog.Title>Ticks</Dialog.Title>
          <Table columns={columns} rows={rows} rowKey={(r) => String(r.at)} empty="None" />
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export default definePlugin({ id: "gatepane", panes: [{ kind: "gatepane.board", label: "Board", Body: Board }] });
"#;

/// D4: a pane declaring `d3-scale` and importing `Table` and `Dialog` from
/// `@taji/plugin/kit` is written, seated, added to a desk and served, its
/// entry one bundle holding d3's code and importing only what the frame's
/// map names; the same pane declaring `react` is 409 `manifest`.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_package() {
    let kernel = paned();
    let package = |dependencies: Value| json!({ "path": "package.json", "text": json!({ "dependencies": dependencies }).to_string() });
    let mut files = gatepane("");
    files[1]["text"] = json!(GATEPANE_PACKAGED);
    let mut reacting = files.clone();
    (reacting.as_array_mut().unwrap()).push(package(json!({ "react": "^19.0.0" })));
    let (code, refused) = write(&kernel, "gatepane", None, &reacting);
    assert_eq!(
        (code, &refused["error"], &refused["reason"]),
        (
            409,
            &json!("manifest"),
            &json!("Taji serves react to every pane: remove it from package.json")
        ),
        "{refused}"
    );
    let declared = json!({ "d3-scale": "4.0.2", "@types/d3-scale": "^4.0.8" });
    files.as_array_mut().unwrap().push(package(declared));
    let wrote = first_version(&kernel, "gatepane", &files);
    assert_eq!(steps(&wrote)[..2], ["packages ok", "pane ok"], "{wrote}");
    let (code, added) = add_pane(&kernel, "gatepane.board");
    assert_eq!(code, 200, "{added}");
    let get = |path: &str| {
        let (code, body) = kernel.ask("GET", path, "").expect("the kernel answers");
        assert_eq!(code, 200, "{path}");
        String::from_utf8_lossy(&body).into_owned()
    };
    let document = get("/plugin/gatepane/frame");
    let entry = quoted(&document, "data-module");
    let code = get(entry[0]);
    assert!(
        code.contains("function linearish("),
        "d3-scale is bundled: {code}"
    );
    let named = specifiers(&code);
    for runtime in ["react", "@taji/plugin", "@taji/plugin/kit"] {
        assert!(named.contains(&runtime), "{runtime} not among {named:?}");
    }
    let mapped = [
        "react",
        "react/jsx-runtime",
        "react-dom",
        "@taji/plugin",
        "@taji/plugin/chart",
        "@taji/plugin/kit",
    ];
    let unmapped: Vec<&&str> = (named.iter()).filter(|s| !mapped.contains(s)).collect();
    assert!(unmapped.is_empty(), "{unmapped:?}");
}

/// `gatepane`'s `./table`, throwing at its line 3 for an empty place: column
/// 15, `Error`, once the bundle's syntax minifying drops `new`.
const GATEPANE_THROWS: &str = "export function Table(p: { place: string }) {\n  if (p.place === \"\") {\n    throw new Error(\"no place\");\n  }\n  return <table><tbody><tr><td>{p.place}</td></tr></tbody></table>;\n}\n";

/// M9: a fault posted on the page's token as the window posts one, its stack
/// naming the throw in `gatepane`'s served bundle, reads back in its
/// health's `window` row as a `throw` at `ui/table.tsx` line 3, column 15,
/// within 2 s; the seconds are printed.
#[test]
#[ignore = "lays from a registry: needs the network"]
fn pane_fault() {
    let mut kernel = windowed();
    let page = kernel.rest_buy(&super::rest::nonce(
        &kernel.json("POST", "/verb/ui/open", "{}").1,
    ));
    kernel.token = kernel.rest_agent_token();
    let mut files = gatepane("");
    files[2]["text"] = json!(GATEPANE_THROWS);
    first_version(&kernel, "gatepane", &files);
    let get = |path: &str| {
        let (code, body) = kernel.ask("GET", path, "").expect("the kernel answers");
        assert_eq!(code, 200, "{path}");
        String::from_utf8_lossy(&body).into_owned()
    };
    let document = get("/plugin/gatepane/frame");
    let entry = quoted(&document, "data-module");
    let (dir, _) = entry[0].rsplit_once('/').unwrap();
    let bundle = get(entry[0]);
    let (line, column) = (bundle.lines().enumerate())
        .find_map(|(i, text)| Some((i + 1, text.find("Error(\"no place\")")? + 1)))
        .unwrap_or_else(|| panic!("no throw in {bundle}"));
    let origin = format!("http://127.0.0.1:{}", kernel.port);
    let stack = format!(
        "Error: no place\n    at Table ({origin}{dir}/plugin.js:{line}:{column})\n    at renderWithHooks ({origin}/app/frame/runtime/0/react.js:1:5021)"
    );
    let body = json!({ "plugin": "gatepane", "message": "no place", "stack": stack });

    kernel.token = page;
    let posted = Instant::now();
    let (code, said) =
        (kernel.ask("POST", "/verb/ui/pane_fault", &body.to_string())).expect("the kernel answers");
    assert_eq!(code, 204, "{}", String::from_utf8_lossy(&said));
    let fault = kernel.settled("the window's fault", || {
        let read = health(&kernel, "gatepane");
        (read["processes"].as_array().unwrap().iter())
            .find(|row| row["name"] == "window")
            .and_then(|row| row["faults"].as_array().unwrap().first().cloned())
    });
    let took = posted.elapsed();
    println!(
        "pane_fault: read in health {:.3} s after the post",
        took.as_secs_f64()
    );
    assert!(took <= Duration::from_secs(2), "{took:?}");
    assert_eq!(
        (
            &fault["kind"],
            &fault["where"],
            &fault["line"],
            &fault["column"],
            &fault["version"],
            &fault["message"]
        ),
        (
            &json!("throw"),
            &json!("ui/table.tsx"),
            &json!(3),
            &json!(15),
            &json!(1),
            &json!("no place")
        ),
        "{fault} from {stack}"
    );
}
