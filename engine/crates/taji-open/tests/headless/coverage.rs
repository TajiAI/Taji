//! The completeness gate: every route the wire serves is claimed by a flow
//! module's `COVERS` or named in `EXCLUDED` with the reason it is not driven
//! here.

use std::collections::{BTreeMap, BTreeSet};

use taji::wire::routes::CORE;

use crate::{FLOWS, header::header_gets};

pub enum Why {
    /// A route only the Agent panel drives.
    Agent,
    /// Needs a vendor key: the cell that holds it.
    Keyed(&'static str),
    /// Driven by this test or gate.
    Elsewhere(&'static str),
}

pub const EXCLUDED: &[(&str, Why)] = &[
    ("agent/start", Why::Agent),
    ("agent/prompt", Why::Agent),
    ("agent/unqueue", Why::Agent),
    ("agent/cancel", Why::Agent),
    ("agent/stop", Why::Agent),
    ("agent/edit", Why::Agent),
    ("agent/config", Why::Agent),
    ("agent/answer", Why::Agent),
    ("agent/rename", Why::Agent),
    ("agent/delete", Why::Agent),
    ("agent/pin", Why::Agent),
    ("agent/move", Why::Agent),
    ("agent/sign_in", Why::Agent),
    // A request is a turn of the user's agent.
    (
        "/read/agent/requests",
        Why::Elsewhere("taji --lib request_undo"),
    ),
    ("agent/undo", Why::Elsewhere("taji --lib request_undo")),
    (
        "/read/agent/wakes",
        Why::Elsewhere("taji --lib wire::wakes"),
    ),
    ("agent/wakes/read", Why::Elsewhere("taji --lib wire::wakes")),
    (
        "/read/trading/taji_sim/awaiting",
        Why::Elsewhere("taji --lib wire::tests::a_parked_place_reads_its_stakes_and_awaits"),
    ),
    // By hand alone, and no headless kernel holds the window key.
    (
        "trading/resume",
        Why::Elsewhere("taji --lib wire::tests::a_person_resumes_halted_trading_by_hand"),
    ),
    ("/ws/agent", Why::Agent),
    (
        "/ws/voice",
        Why::Elsewhere("taji --lib wire::voice and voice_walk.py"),
    ),
    ("link/venue/link", Why::Keyed("vendor_live")),
    ("link/venue/oauth", Why::Keyed("vendor_live")),
    ("link/venue/unlink", Why::Keyed("vendor_live")),
    ("link/venue/redirect", Why::Keyed("vendor_live")),
    ("link/venue/redetect", Why::Keyed("vendor_live")),
    // Its arm signs in to the user's own Tailscale account and serves the internet.
    ("remote/link", Why::Keyed("tailscale_account")),
    ("remote/unlink", Why::Keyed("tailscale_account")),
    (
        "/read/recorder",
        Why::Elsewhere("taji-open --test heavy_recorder"),
    ),
    (
        "link/data/link",
        Why::Elsewhere("taji-open --test heavy_signs_in"),
    ),
    (
        "link/data/unlink",
        Why::Elsewhere("taji-open --test heavy_signs_in"),
    ),
    // No source this kernel reads is down, so none reopens.
    (
        "link/data/reopen",
        Why::Elsewhere(
            "taji --lib kernel::lazy_root_tests::reopen_reopens_the_named_providers_source",
        ),
    ),
    // No source this kernel reads keeps a sign-in.
    (
        "link/data/sign_out",
        Why::Elsewhere(
            "taji --lib kernel::lazy_root_tests::sign_out_turns_the_option_off_then_signs_out",
        ),
    ),
    (
        "link/plugin/oauth",
        Why::Elsewhere("taji-open --test heavy_signs_in"),
    ),
    (
        "ui/window",
        Why::Elsewhere("taji --lib ui_window_spawns_the_window_keyed_on_stdin_with_its_own_env"),
    ),
    ("/get/index_daily", Why::Elsewhere("cboe-daily --test hub")),
    ("/get/constituents", Why::Elsewhere("ssga --test hub")),
    // Robinhood's agentic venue alone reads it, behind a sign-in; its mapping is `taji-robinhood`'s test.
    (
        "/get/political_trades",
        Why::Elsewhere("taji --lib wire::tests::each_products_columns_are_its_answers_schema"),
    ),
    // FMP alone reads these, behind a key; their mapping is `taji-fmp`'s test.
    (
        "/get/estimates",
        Why::Elsewhere("taji --lib wire::tests::each_products_columns_are_its_answers_schema"),
    ),
    (
        "/get/ratings",
        Why::Elsewhere("taji --lib wire::tests::each_products_columns_are_its_answers_schema"),
    ),
    (
        "/get/transcripts",
        Why::Elsewhere("taji --lib wire::tests::each_products_columns_are_its_answers_schema"),
    ),
    (
        "/get/option_flow",
        Why::Elsewhere("taji-trading hub::tests option_flow"),
    ),
    (
        "desk/{desk}/studies/{study}/cancel",
        Why::Elsewhere("taji-open --test heavy_studies"),
    ),
    (
        "desk/{desk}/playbooks/run",
        Why::Elsewhere("taji-open --test heavy_playbooks"),
    ),
    (
        "/read/desk/{desk}/tables",
        Why::Elsewhere("taji-open --test heavy_playbooks"),
    ),
    (
        "desk/{desk}/layout/keep",
        Why::Elsewhere("taji-open --test heavy_answers"),
    ),
    (
        "desk/{desk}/layout/set_props",
        Why::Elsewhere("taji-open --test heavy_answers"),
    ),
    ("plugins/install", Why::Elsewhere("plugin_install_gate.sh")),
    ("plugins/enable", Why::Elsewhere("plugin_install_gate.sh")),
    (
        "plugins/budget",
        Why::Elsewhere("taji --lib wire::tests::a_plain_sheet_token_cannot_set_it"),
    ),
    ("plugins/disable", Why::Elsewhere("plugin_install_gate.sh")),
    (
        "plugins/uninstall",
        Why::Elsewhere("plugin_install_gate.sh"),
    ),
    (
        "plugins/{id}/write",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_written_plugins_routes_answer_as_their_types",
        ),
    ),
    (
        "plugins/{id}/edit",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_written_plugins_routes_answer_as_their_types",
        ),
    ),
    (
        "plugins/{id}/check",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_written_plugins_routes_answer_as_their_types",
        ),
    ),
    (
        "plugins/{id}/provisional",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_drafts_answer_opens_closes_and_keeps_through_the_connection",
        ),
    ),
    (
        "plugins/{id}/dismiss",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_drafts_answer_opens_closes_and_keeps_through_the_connection",
        ),
    ),
    (
        "plugins/{id}/seat",
        Why::Elsewhere(
            "taji --lib wire::tests::heavy_a_written_plugins_routes_answer_as_their_types",
        ),
    ),
];

/// The products a `/ws/market` `stream` frame takes beside a plugin's own
/// (`<id>.<name>`), which the header lists by hand.
const STREAMS: &[&str] = &[
    "bars",
    "quotes",
    "depth",
    "trades",
    "status",
    "imbalance",
    "statistics",
    "positions",
    "indicators",
];

/// Core verbs as `CORE` spells them (no leading slash), then the header's
/// `GET`s filled as `header_gets` fills them (a Desk is `{desk}`), then the
/// sockets: `/ws/live`, `/ws/agent`, `/ws/voice` and `/ws/market/<product>`.
fn universe() -> BTreeSet<String> {
    let mut all: BTreeSet<String> = CORE.iter().map(|row| row.route.to_string()).collect();
    all.extend(header_gets("{desk}"));
    all.extend(["/ws/live", "/ws/agent", "/ws/voice"].map(String::from));
    all.extend(STREAMS.iter().map(|p| format!("/ws/market/{p}")));
    all
}

#[test]
fn completeness() {
    let universe = universe();
    let mut problems = Vec::new();

    let mut claims: BTreeMap<&str, usize> = BTreeMap::new();
    for (key, _) in FLOWS.iter().flat_map(|flow| flow.iter()) {
        *claims.entry(key).or_default() += 1;
    }
    for (key, why) in EXCLUDED {
        *claims.entry(key).or_default() += 1;
        println!(
            "excluded {key}: {}",
            match why {
                Why::Agent => "agent".to_string(),
                Why::Keyed(cell) => format!("keyed ({cell})"),
                Why::Elsewhere(test) => format!("elsewhere ({test})"),
            }
        );
    }
    for (key, n) in &claims {
        if *n > 1 {
            problems.push(format!("claimed {n} times: {key}"));
        }
        if !universe.contains(*key) {
            problems.push(format!("not a route: {key}"));
        }
    }

    let uncovered: Vec<&String> = universe
        .iter()
        .filter(|route| !claims.contains_key(route.as_str()))
        .collect();
    let mut families: BTreeMap<String, usize> = BTreeMap::new();
    for route in &uncovered {
        let mut parts = route.trim_start_matches('/').split('/');
        let family = [parts.next(), parts.next()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("/");
        *families.entry(family).or_default() += 1;
    }
    println!("universe {}, uncovered {}", universe.len(), uncovered.len());
    for (family, n) in &families {
        println!("  {family}: {n}");
    }
    for route in &uncovered {
        problems.push(format!("uncovered: {route}"));
    }
    for problem in &problems {
        println!("{problem}");
    }
    assert!(
        problems.is_empty(),
        "{} problems (listed above)",
        problems.len()
    );
}
