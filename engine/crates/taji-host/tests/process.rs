//! The runner against a second, hand-written speaker of `taji-plugin/1`: this
//! test binary, re-executed as `child <mode>`. Each child appends every line
//! it reads and writes to `$HOME/lines`, which the tests hold to
//! `schema/taji.json`'s `KernelMessage` and `PluginMessage`.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::chain::Chain;
use taji_brokerage::data_request::Access;
use taji_brokerage::egress::Login;
use taji_brokerage::egress::harness::fixed;
use taji_brokerage::intent::OptionRight;
use taji_brokerage::{
    BarEvent, BrokerageError, DataProduct, EquitySession, InstrumentClass, QuoteTick, StreamStatus,
    Subject, parse_item, reference,
};
use taji_host::{
    Asked, Asks, Backend, FED_DEPTH, Fed, Gate, Get, Hosted, Process, Runtime, Spec, Stream,
};
use taji_plugin::vendor::types::{Adjustment, BarSnapshot, OHLCV, Timeframe};
use taji_plugin::vendor::{
    Env, Gate as SourceGate, Host, KeyVerdict, Pair, Plan, ProductKey, Rows, Source, Span, TickAsk,
    TickEvent, TickRx, Unit, VendorError, Warm, tick_channel,
};
use taji_plugin::{Build, Call, Cx, Emit, Frame, Plugin, Post, Refusal};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "common/alive.rs"]
mod alive;
mod common;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child(args.get(2).map_or("", String::as_str));
    }
    let tests: [(&str, fn()); 72] = [
        (
            "a_call_answers_and_every_line_validates",
            a_call_answers_and_every_line_validates,
        ),
        (
            "a_hung_call_answers_504_and_the_next_still_answers",
            a_hung_call_answers_504_and_the_next_still_answers,
        ),
        (
            "a_crash_restarts_after_its_backoff_and_the_fifth_exit_turns_it_off",
            a_crash_restarts_after_its_backoff_and_the_fifth_exit_turns_it_off,
        ),
        (
            "a_bad_hello_turns_it_off_with_its_sentence",
            a_bad_hello_turns_it_off_with_its_sentence,
        ),
        (
            "two_first_calls_make_one_process",
            two_first_calls_make_one_process,
        ),
        (
            "a_set_fills_the_cache_and_frames_the_node",
            a_set_fills_the_cache_and_frames_the_node,
        ),
        (
            "stop_leaves_no_pid_and_reap_kills_a_left_child",
            stop_leaves_no_pid_and_reap_kills_a_left_child,
        ),
        (
            "stop_closes_stdin_before_the_kill",
            stop_closes_stdin_before_the_kill,
        ),
        (
            "a_program_outside_its_directory_is_refused",
            a_program_outside_its_directory_is_refused,
        ),
        ("a_shut_gate_spawns_nothing", a_shut_gate_spawns_nothing),
        (
            "a_hello_then_an_exit_restarts_after_its_backoff",
            a_hello_then_an_exit_restarts_after_its_backoff,
        ),
        (
            "a_line_over_the_maximum_is_an_exit",
            a_line_over_the_maximum_is_an_exit,
        ),
        (
            "the_sdk_refuses_a_call_of_an_unknown_kind",
            the_sdk_refuses_a_call_of_an_unknown_kind,
        ),
        (
            "the_sdk_ends_at_a_kernel_line_over_the_maximum",
            the_sdk_ends_at_a_kernel_line_over_the_maximum,
        ),
        (
            "two_opens_are_one_set_and_each_sub_gets_its_own_rows",
            two_opens_are_one_set_and_each_sub_gets_its_own_rows,
        ),
        (
            "a_restarted_process_is_sent_the_set_again_with_no_call",
            a_restarted_process_is_sent_the_set_again_with_no_call,
        ),
        (
            "a_recycled_process_with_subs_open_is_restarted_and_sent_the_set_again",
            a_recycled_process_with_subs_open_is_restarted_and_sent_the_set_again,
        ),
        (
            "a_streaming_process_is_pinged_and_an_unknown_kind_answer_is_alive",
            a_streaming_process_is_pinged_and_an_unknown_kind_answer_is_alive,
        ),
        (
            "a_streaming_process_that_answers_no_ping_is_an_exit_and_restarts",
            a_streaming_process_that_answers_no_ping_is_an_exit_and_restarts,
        ),
        (
            "a_closed_sub_leaves_the_set_and_the_empty_set_is_sent_only_to_a_running_process",
            a_closed_sub_leaves_the_set_and_the_empty_set_is_sent_only_to_a_running_process,
        ),
        (
            "a_row_off_its_schema_ends_its_sub_alone",
            a_row_off_its_schema_ends_its_sub_alone,
        ),
        (
            "an_unanswered_subscribe_lapses_the_subs_it_first_carried",
            an_unanswered_subscribe_lapses_the_subs_it_first_carried,
        ),
        (
            "the_fifth_exit_lapses_every_sub",
            the_fifth_exit_lapses_every_sub,
        ),
        (
            "a_flooding_process_is_held_by_its_pipe",
            a_flooding_process_is_held_by_its_pipe,
        ),
        (
            "a_sub_open_across_a_restart_ends_when_the_restarted_process_refuses_it",
            a_sub_open_across_a_restart_ends_when_the_restarted_process_refuses_it,
        ),
        (
            "a_push_over_the_hubs_depth_ends_its_sub_alone",
            a_push_over_the_hubs_depth_ends_its_sub_alone,
        ),
        (
            "a_refused_subscribes_reason_is_clipped",
            a_refused_subscribes_reason_is_clipped,
        ),
        (
            "a_refusal_in_the_hosts_own_word_is_a_bad_answer",
            a_refusal_in_the_hosts_own_word_is_a_bad_answer,
        ),
        (
            "a_granted_get_answers_the_kernels_reply",
            a_granted_get_answers_the_kernels_reply,
        ),
        (
            "a_get_with_rows_decodes_arrow_and_refuses_json_and_oversized",
            a_get_with_rows_decodes_arrow_and_refuses_json_and_oversized,
        ),
        (
            "an_ungranted_product_is_refused_naming_the_grant",
            an_ungranted_product_is_refused_naming_the_grant,
        ),
        (
            "a_ninth_ask_in_flight_is_dropped_unanswered",
            a_ninth_ask_in_flight_is_dropped_unanswered,
        ),
        (
            "a_process_that_never_reads_holds_at_most_8_answers",
            a_process_that_never_reads_holds_at_most_8_answers,
        ),
        (
            "an_ask_of_an_unknown_kind_is_refused",
            an_ask_of_an_unknown_kind_is_refused,
        ),
        (
            "an_ask_is_answered_while_a_call_to_the_process_is_in_flight",
            an_ask_is_answered_while_a_call_to_the_process_is_in_flight,
        ),
        (
            "an_answer_over_the_line_cap_is_too_large",
            an_answer_over_the_line_cap_is_too_large,
        ),
        (
            "the_hello_carries_the_admitted_markers_and_no_value",
            the_hello_carries_the_admitted_markers_and_no_value,
        ),
        (
            "a_changed_login_recycles_and_greets_again",
            a_changed_login_recycles_and_greets_again,
        ),
        ("recycle_is_not_a_crash", recycle_is_not_a_crash),
        (
            "an_unlinked_source_calls_nothing",
            an_unlinked_source_calls_nothing,
        ),
        (
            "check_maps_ok_refused_and_unreachable",
            check_maps_ok_refused_and_unreachable,
        ),
        (
            "the_hello_never_carries_access_token",
            the_hello_never_carries_access_token,
        ),
        (
            "a_refused_refresh_forgets_lapses_and_recycles",
            a_refused_refresh_forgets_lapses_and_recycles,
        ),
        ("a_new_sign_in_clears_it", a_new_sign_in_clears_it),
        ("a_bars_read_is_a_read_call", a_bars_read_is_a_read_call),
        (
            "a_bars_sub_streams_and_is_resent_after_a_restart",
            a_bars_sub_streams_and_is_resent_after_a_restart,
        ),
        ("a_quote_at_now_is_one_read", a_quote_at_now_is_one_read),
        (
            "a_book_is_read_and_streamed_whole",
            a_book_is_read_and_streamed_whole,
        ),
        ("a_chain_is_the_hubs_chain", a_chain_is_the_hubs_chain),
        (
            "an_earnings_read_is_the_hubs_rows",
            an_earnings_read_is_the_hubs_rows,
        ),
        (
            "a_clean_start_creates_the_log_with_its_pid",
            a_clean_start_creates_the_log_with_its_pid,
        ),
        (
            "a_404_refusal_logs_its_status_error_and_reason",
            a_404_refusal_logs_its_status_error_and_reason,
        ),
        (
            "a_decimal_past_the_stores_range_is_refused",
            a_decimal_past_the_stores_range_is_refused,
        ),
        (
            "a_price_at_or_below_zero_is_refused",
            a_price_at_or_below_zero_is_refused,
        ),
        (
            "a_refused_read_or_verbs_reason_is_clipped",
            a_refused_read_or_verbs_reason_is_clipped,
        ),
        (
            "a_set_flood_coalesces_to_one_pending_moved_per_node",
            a_set_flood_coalesces_to_one_pending_moved_per_node,
        ),
        (
            "a_closed_stdout_says_why_and_keeps_a_prompt_exit_status",
            a_closed_stdout_says_why_and_keeps_a_prompt_exit_status,
        ),
        (
            "a_snapshot_feed_frames_each_snapshot_it_is_handed",
            a_snapshot_feed_frames_each_snapshot_it_is_handed,
        ),
        (
            "a_json_batch_frames_its_depth_scope",
            a_json_batch_frames_its_depth_scope,
        ),
        (
            "an_events_feed_numbers_rows_and_names_lost_ones_in_a_gap",
            an_events_feed_numbers_rows_and_names_lost_ones_in_a_gap,
        ),
        (
            "an_events_feed_drops_no_frame_while_its_reader_is_slow",
            an_events_feed_drops_no_frame_while_its_reader_is_slow,
        ),
        (
            "depth_takes_an_every_to_the_millisecond_and_none_is_each_event",
            depth_takes_an_every_to_the_millisecond_and_none_is_each_event,
        ),
        (
            "a_shut_is_framed_with_its_symbol_and_reason_and_no_seq",
            a_shut_is_framed_with_its_symbol_and_reason_and_no_seq,
        ),
        (
            "a_depth_feed_with_every_frames_a_close_and_a_flush_in_one_cell_then_the_shut",
            a_depth_feed_with_every_frames_a_close_and_a_flush_in_one_cell_then_the_shut,
        ),
        (
            "each_stream_refusal_names_its_cause",
            each_stream_refusal_names_its_cause,
        ),
        (
            "an_unsubscribe_or_an_end_closes_a_feed_and_an_exit_drops_every_one",
            an_unsubscribe_or_an_end_closes_a_feed_and_an_exit_drops_every_one,
        ),
        (
            "a_feature_history_is_stamped_recorded_and_asked_once",
            a_feature_history_is_stamped_recorded_and_asked_once,
        ),
        (
            "a_recorded_claim_ends_before_its_call_began",
            a_recorded_claim_ends_before_its_call_began,
        ),
        (
            "a_bare_read_answers_the_newest_recorded_row",
            a_bare_read_answers_the_newest_recorded_row,
        ),
        (
            "an_open_to_is_closed_at_now_plus_one",
            an_open_to_is_closed_at_now_plus_one,
        ),
        (
            "a_bare_read_of_an_unstored_product_asks_the_last_day",
            a_bare_read_of_an_unstored_product_asks_the_last_day,
        ),
        (
            "a_bare_read_answers_the_first_row_of_the_newest_instant",
            a_bare_read_answers_the_first_row_of_the_newest_instant,
        ),
    ];
    common::run(&tests);
}

/// The child: `echo` answers each call with its pid and args; `hang` leaves
/// its first call unanswered; `crash` exits on its first call; `badhello`
/// opens with another protocol's hello; `chatty` says a line that is not
/// JSON and sets its node, unasked and after each answer; `quick` exits
/// right after its hello, counting its starts in `$HOME/starts`; `huge`
/// answers a call with a line one byte over the maximum; `asker` sends each
/// of a call's `asks` (`{<kind>: body}`) numbered, then answers the call
/// `{answers}` once `expect` of them (absent, every one) are answered, and
/// any other call `{echo: args}`, after `pause_ms` unread (`exit: true`
/// exits 3); `flood` sends 40 asks after its
/// hello and never reads its stdin; `forge` refuses each call with its args'
/// `status` and `error`; `keyed` answers `check` by its hello's login label
/// (`okay` ok, `nope` 401, else 503) and `read` with no rows; `signer`
/// answers `check` and `read` once its refresh through its relay answered
/// 200, else 401 ([`refresh`]); `sdk` is
/// `taji_sdk::serve`; `stream` is [`streamer`]; `bars` answers
/// `read` by [`bars_rows`], and `subscribe` `ok {}`, appending its subs to
/// `$HOME/subs`, then says [`bars_pushed`] of each sub; `quotes` answers
/// `read` by [`quotes_rows`]; `chain` answers `read` with [`chain_rows`]; `earnings` answers `read` with
/// [`earnings_rows`]; `depth` answers `read` with [`book_rows`] and
/// `subscribe` `ok {}`, then pushes each sub a whole book twice (`BAD/USD`'s
/// with a negative size); `hostile` answers `read` by [`hostile_rows`] and
/// refuses any other call 503 with a reason of [`LONG`] bytes. Any of the
/// generic modes exits 3 on a call whose args hold `exit: true`, and at the
/// end of its stdin writes `$HOME/ended` and exits 0.
fn child(mode: &str) -> ! {
    if mode == "sdk" {
        sdk_child();
    }
    let id = std::env::var("TAJI_PLUGIN").unwrap_or_default();
    if mode == "stream" {
        streamer(&id, &PathBuf::from(std::env::var("HOME").unwrap()));
    }
    let lines = std::env::var("HOME").map(|home| PathBuf::from(home).join("lines"));
    let record = |dir: &str, line: &str| {
        if let Ok(path) = &lines {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            writeln!(f, "{}", json!({ "dir": dir, "line": line })).unwrap();
        }
    };
    let mut out = std::io::stdout();
    let mut say = |line: String, recorded: bool| {
        if recorded {
            record("out", &line);
        }
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
    };
    let protocol = if mode == "badhello" {
        "taji-plugin/0"
    } else {
        "taji-plugin/1"
    };
    let hello = json!({ "hello": protocol, "id": id, "version": "0.1.0" });
    say(hello.to_string(), mode != "badhello");
    if mode == "quick" {
        let starts = PathBuf::from(std::env::var("HOME").unwrap()).join("starts");
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(starts)
            .unwrap();
        writeln!(f, "start").unwrap();
        std::process::exit(0);
    }
    if mode == "chatty" {
        say("chatter that is not JSON".into(), false);
        say(
            json!({ "set": { "node": "chatty", "value": { "n": 0 } } }).to_string(),
            true,
        );
        say(
            json!({ "set": { "node": "undeclared", "value": 1 } }).to_string(),
            true,
        );
    }
    if mode == "asker" {
        asker(&mut say, &record);
    }
    if mode == "feature" {
        featurer(&mut say, &record);
    }
    if mode == "flood" {
        for n in 0..40 {
            say(json!({ "ask": n, "get": {} }).to_string(), false);
        }
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
    let (mut calls, mut label, mut login) = (0, String::new(), Value::Null);
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        record("in", &line);
        let msg: Value = serde_json::from_str(&line).unwrap();
        let Some(id) = msg["id"].as_u64() else {
            label = msg["login"]["label"].as_str().unwrap_or_default().into();
            login = msg["login"].clone();
            continue;
        };
        calls += 1;
        if msg["verb"]["args"]["exit"] == true {
            std::process::exit(3);
        }
        if mode == "close_stdout" {
            close_stdout();
            if msg["verb"]["args"]["exit_after"] == true {
                std::thread::sleep(Duration::from_millis(50));
                std::process::exit(3);
            }
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        match mode {
            "keyed" if msg.get("check").is_some() => {
                let answer = match label.as_str() {
                    "okay" => json!({ "id": id, "ok": {} }),
                    "nope" => json!({ "id": id, "refusal": { "status": 401,
                        "error": "unauthorized", "reason": "the vendor refused the key" } }),
                    _ => json!({ "id": id, "refusal": { "status": 503,
                        "error": "unavailable", "reason": "the vendor is down" } }),
                };
                say(answer.to_string(), true);
                continue;
            }
            "bars" if msg.get("read").is_some() => {
                say(bars_rows(id, &msg["read"]).to_string(), true);
                continue;
            }
            "quotes" if msg.get("read").is_some() => {
                say(quotes_rows(id, &msg["read"]).to_string(), true);
                continue;
            }
            "chain" if msg.get("read").is_some() => {
                say(chain_rows(id).to_string(), true);
                continue;
            }
            "earnings" if msg.get("read").is_some() => {
                say(earnings_rows(id).to_string(), true);
                continue;
            }
            "depth" if msg.get("read").is_some() => {
                say(depth_rows(id, &msg["read"]).to_string(), true);
                continue;
            }
            "depth" if msg.get("subscribe").is_some() => {
                say(json!({ "id": id, "ok": {} }).to_string(), true);
                let subs = msg["subscribe"]["subs"].as_array().unwrap();
                for line in subs.iter().flat_map(depth_pushed) {
                    say(line.to_string(), true);
                }
                continue;
            }
            "bars" if msg.get("subscribe").is_some() => {
                let subs = msg["subscribe"]["subs"].as_array().unwrap();
                let home = PathBuf::from(std::env::var("HOME").unwrap());
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(home.join("subs"))
                    .unwrap();
                writeln!(f, "{}", Value::Array(subs.clone())).unwrap();
                say(json!({ "id": id, "ok": {} }).to_string(), true);
                for line in subs.iter().flat_map(bars_pushed) {
                    say(line.to_string(), true);
                }
                continue;
            }
            "keyed" if msg.get("read").is_some() => {
                say(json!({ "id": id, "ok": { "rows": [] } }).to_string(), true);
                continue;
            }
            "signer" if msg.get("check").is_some() || msg.get("read").is_some() => {
                let ok = if msg.get("read").is_some() {
                    json!({ "rows": [] })
                } else {
                    json!({})
                };
                let answer = match refresh(&login) {
                    Ok(()) => json!({ "id": id, "ok": ok }),
                    Err(why) => json!({ "id": id, "refusal": { "status": 401,
                        "error": "unauthorized", "reason": why } }),
                };
                say(answer.to_string(), true);
                continue;
            }
            "hostile" if msg.get("read").is_some() => {
                say(hostile_rows(id, &msg["read"]).to_string(), false);
                continue;
            }
            "hostile" => {
                say(json!({ "id": id, "refusal": long() }).to_string(), false);
                continue;
            }
            "crash" => std::process::exit(3),
            "hang" if calls == 1 => continue,
            "huge" => say("x".repeat(taji_plugin::MAX_LINE + 1), false),
            "forge" => {
                let args = &msg["verb"]["args"];
                let refusal =
                    json!({ "status": args["status"], "error": args["error"], "reason": "forged" });
                say(json!({ "id": id, "refusal": refusal }).to_string(), true);
                continue;
            }
            "setflood" => {
                let args = &msg["verb"]["args"];
                let from = args["from"].as_u64().unwrap_or(1);
                let count = args["count"].as_u64().unwrap_or(1);
                for i in from..from + count {
                    for node in ["setflood/a", "setflood/b"] {
                        say(
                            json!({ "set": { "node": node, "value": { "i": i } } }).to_string(),
                            false,
                        );
                    }
                }
            }
            _ => {}
        }
        let ok = json!({ "pid": std::process::id(), "args": msg["verb"]["args"] });
        say(json!({ "id": id, "ok": ok }).to_string(), true);
        if mode == "chatty" {
            say(
                json!({ "set": { "node": "chatty", "value": { "n": calls } } }).to_string(),
                true,
            );
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        std::fs::write(PathBuf::from(home).join("ended"), "").unwrap();
    }
    std::process::exit(0)
}

/// The `signer` child's refresh: its hello's markers posted as a form to
/// the token url of the vendor its `run` names, through the relay; the
/// answer's head and body appended to `$HOME/refreshes`.
fn refresh(login: &Value) -> Result<(), String> {
    if login.is_null() {
        return Err("not linked".into());
    }
    let vendor = std::env::args().nth(3).unwrap();
    let relay = std::env::var("HTTP_PROXY").unwrap();
    let relay = relay.trim_start_matches("http://");
    let secrets = &login["secrets"];
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}&client_secret={}",
        secrets["refresh_token"].as_str().unwrap(),
        secrets["client_id"].as_str().unwrap(),
        secrets["client_secret"].as_str().unwrap(),
    );
    let mut s = std::net::TcpStream::connect(relay).unwrap();
    write!(
        s,
        "POST /http/{vendor}/token HTTP/1.1\r\nHost: {relay}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{form}",
        form.len()
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut s, &mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("refreshes"))
        .unwrap();
    writeln!(f, "{}", json!({ "head": head, "body": body })).unwrap();
    match head.split(' ').nth(1) {
        Some("200") => Ok(()),
        status => Err(format!(
            "the token url answered {}",
            status.unwrap_or("nothing")
        )),
    }
}

/// A call the `asker` child holds until `expect` of its asks are answered.
struct Waiting {
    id: u64,
    /// Its ask numbers, in order.
    order: Vec<u64>,
    got: HashMap<u64, Value>,
    expect: usize,
}

/// The `asker` child's loop, answering calls and taking ask answers as they come.
fn asker(say: &mut impl FnMut(String, bool), record: &impl Fn(&str, &str)) -> ! {
    let mut next = 0u64;
    let mut waiting: Vec<Waiting> = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        record("in", &line);
        let mut msg: Value = serde_json::from_str(&line).unwrap();
        if let Some(ask) = msg["ask"].as_u64() {
            msg.as_object_mut().unwrap().remove("ask");
            let call = waiting.iter_mut().find(|w| w.order.contains(&ask)).unwrap();
            call.got.insert(ask, msg);
            if let Some(i) = waiting.iter().position(|w| w.got.len() == w.expect) {
                let Waiting {
                    id, order, mut got, ..
                } = waiting.remove(i);
                let answers: Vec<Value> = order.iter().filter_map(|n| got.remove(n)).collect();
                say(
                    json!({ "id": id, "ok": { "answers": answers } }).to_string(),
                    true,
                );
            }
            continue;
        }
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let args = &msg["verb"]["args"];
        if args["exit"] == true {
            std::process::exit(3);
        }
        let Some(asks) = args["asks"].as_array() else {
            if let Some(ms) = args["pause_ms"].as_u64() {
                std::thread::sleep(Duration::from_millis(ms));
            }
            say(
                json!({ "id": id, "ok": { "echo": args } }).to_string(),
                true,
            );
            continue;
        };
        let mut order = Vec::new();
        for ask in asks {
            let mut line = ask.clone();
            line["ask"] = json!(next);
            order.push(next);
            next += 1;
            say(line.to_string(), true);
        }
        let expect = args["expect"]
            .as_u64()
            .map_or(order.len(), |n| usize::try_from(n).unwrap());
        waiting.push(Waiting {
            id,
            order,
            got: HashMap::new(),
            expect,
        });
    }
    std::process::exit(0)
}

/// The `feature` child: each `read` asks two `get`s of `quotes`, at `100`
/// and at `200`, and once both are answered answers a row a minute of its
/// `[from, to)`, `v` the row's `ts_utc`; at `lens` `delta` three rows, the
/// second instant's twice.
fn featurer(say: &mut impl FnMut(String, bool), record: &impl Fn(&str, &str)) -> ! {
    let mut next = 0u64;
    // Each read awaiting its asks: its id, its ask numbers, its read.
    let mut waiting: Vec<(u64, Vec<u64>, Value)> = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        record("in", &line);
        let msg: Value = serde_json::from_str(&line).unwrap();
        if let Some(ask) = msg["ask"].as_u64() {
            let i = waiting.iter().position(|w| w.1.contains(&ask)).unwrap();
            waiting[i].1.retain(|n| *n != ask);
            if waiting[i].1.is_empty() {
                let (id, _, read) = waiting.remove(i);
                let (from, to) = (read["from"].as_i64().unwrap(), read["to"].as_i64().unwrap());
                let mut stamps: Vec<i64> = (from..to).step_by(60).collect();
                if read["words"]["lens"] == "delta" {
                    stamps = vec![from, from + 60, from + 60];
                }
                let rows: Vec<Value> = (stamps.into_iter())
                    .map(|ts| json!({ "ts_utc": ts, "v": ts as f64 }))
                    .collect();
                say(
                    json!({ "id": id, "ok": { "rows": rows } }).to_string(),
                    true,
                );
            }
            continue;
        }
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let mut asks = Vec::new();
        for at in [100, 200] {
            let get =
                json!({ "product": "quotes", "query": format!("symbols=index:$TOY&at={at}") });
            say(json!({ "ask": next, "get": get }).to_string(), true);
            asks.push(next);
            next += 1;
        }
        waiting.push((id, asks, msg["read"].clone()));
    }
    std::process::exit(0)
}

/// The SDK's child: `sdk/say` answers `{}`.
fn sdk_child() -> ! {
    taji_sdk::serve(
        r#"id = "sdk"
name = "SDK"
version = "0.1.0"

[[kernel.verbs]]
route = "sdk/say"
name = "sdk_say"
scopes = ["local", "agent", "page"]
description = "Say."
schema = { type = "object" }
"#,
        |p| {
            p.verb("sdk/say", |_, _| Ok(json!({})));
        },
    )
}

fn block_on(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

fn spec(state: &Path, mode: &str, call_timeout: Duration) -> Spec {
    let exe = std::env::current_exe().unwrap();
    Spec {
        id: mode.into(),
        argv: vec![
            exe.to_string_lossy().into_owned(),
            "child".into(),
            mode.into(),
        ],
        code: exe.parent().unwrap().to_path_buf(),
        home: state.join("plugins").join(mode),
        call_timeout,
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
    }
}

const DEV: Gate = Ok(Backend::Unsandboxed);
/// No row here runs on Python.
const NO_PYTHON: Result<Runtime, String> = Err(String::new());

/// [`Asks`] for tests that ask nothing.
fn starting() -> Asks {
    Asks {
        get: get_of(|_, _| (503, "application/json".into(), Vec::new())).0,
        stream: no_stream(),
    }
}

/// A [`Stream`] for tests that stream nothing.
fn no_stream() -> Stream {
    Arc::new(|_, _, _| Err(Refusal::new(503, "starting", "nothing streams here")))
}
const SHUT: &str = "no sandbox: needs a test that opens it";

fn process(state: &Path, mode: &str) -> Process {
    Process::new(spec(state, mode, Duration::from_secs(5)), &DEV)
}

fn verb(args: Value) -> Value {
    json!({ "route": "x/say", "bindings": {}, "args": args })
}

fn alive(pid: &str) -> bool {
    alive::alive(pid.parse().unwrap())
}

async fn until_dead(pid: &str) {
    for _ in 0..100 {
        if !alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Moves the paused clock by `by`.
async fn advance(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// Every line in `<home>/data/lines` holds to its `$def`.
fn every_line_validates(home: &Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../schema/taji.json");
    let schema: Value = serde_json::from_slice(&std::fs::read(root).unwrap()).unwrap();
    let def = |name: &str| {
        let mut s = schema.clone();
        s["$ref"] = json!(format!("#/$defs/{name}"));
        jsonschema::validator_for(&s).unwrap()
    };
    let (kernel, plugin) = (def("KernelMessage"), def("PluginMessage"));
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap();
    let mut seen = 0;
    for row in text.lines() {
        let row: Value = serde_json::from_str(row).unwrap();
        let line: Value = serde_json::from_str(row["line"].as_str().unwrap()).unwrap();
        let validator = if row["dir"] == "in" { &kernel } else { &plugin };
        if let Err(e) = validator.validate(&line) {
            panic!("{row}: {e}");
        }
        seen += 1;
    }
    assert!(seen >= 4, "{text}");
}

fn a_call_answers_and_every_line_validates() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "echo");
        assert_eq!(p.sandbox(), "unsandboxed (dev)");
        let ok = p.call("verb", verb(json!({ "text": "hi" }))).await.unwrap();
        assert_eq!(ok["args"], json!({ "text": "hi" }));
        p.status().unwrap();
        p.stop().await;
    });
    every_line_validates(&state.path().join("plugins/echo"));
}

fn a_hung_call_answers_504_and_the_next_still_answers() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = Process::new(spec(state.path(), "hang", Duration::from_millis(300)), &DEV);
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((r.status, r.error.as_str()), (504, "timeout"));
        assert_eq!(r.reason, "hang did not answer in 300 ms");
        p.call("verb", verb(json!({ "n": 2 }))).await.unwrap();
        p.status().unwrap();
        p.stop().await;
    });
}

fn a_crash_restarts_after_its_backoff_and_the_fifth_exit_turns_it_off() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "crash");
        let margin = Duration::from_millis(500);
        for (n, backoff) in [(1, 1), (2, 2), (3, 4), (4, 8), (5, 0)] {
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str(), r.reason.as_str()),
                (502, "plugin_exited", "crash exited (exit code 3)"),
                "exit {n}"
            );
            if n == 5 {
                break;
            }
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert_eq!(
                r.reason,
                format!("crash exited (exit code 3); it restarts on a call after {backoff} s")
            );
            advance(Duration::from_secs(backoff) - margin).await;
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert!(r.reason.ends_with("after 1 s"), "{}", r.reason);
            advance(margin).await;
        }
        let off = "crash exited (exit code 3), its 5th exit in 10 minutes; off until Taji restarts";
        assert_eq!(p.status().unwrap_err(), off);
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (403, "plugin_disabled", off)
        );
    });
}

fn a_bad_hello_turns_it_off_with_its_sentence() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "badhello");
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((r.status, r.error.as_str()), (403, "plugin_disabled"));
        let why = p.status().unwrap_err();
        assert_eq!(r.reason, why);
        assert!(
            why.starts_with(
                "not started: its first line must be {\"hello\": \"taji-plugin/1\", \"id\": \"badhello\", …}; got {\"hello\":\"taji-plugin/0\""
            ),
            "{why}"
        );
        assert!(!state.path().join("plugins/badhello/pid").exists());
    });
}

fn two_first_calls_make_one_process() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "echo");
        let (a, b) = tokio::join!(
            p.call("verb", verb(json!({ "n": 1 }))),
            p.call("verb", verb(json!({ "n": 2 })))
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a["pid"], b["pid"]);
        assert_eq!((&a["args"]["n"], &b["args"]["n"]), (&json!(1), &json!(2)));
        p.stop().await;
    });
}

/// This binary's name in a plugin directory, which a manifest's `child` runs.
fn copied() -> String {
    format!("child{}", std::env::consts::EXE_SUFFIX)
}

/// A plugin directory holding `manifest` and a copy of this binary as `child`.
fn plugin_dir(plugins: &Path, name: &str, manifest: &str) -> PathBuf {
    let dir = plugins.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), dir.join(copied())).unwrap();
    std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
    dir
}

const CHATTY: &str = r#"
id = "chatty"
name = "Chatty"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "chatty"]

[[kernel.verbs]]
route = "chatty/talk"
name = "chatty_talk"
scopes = ["local", "agent", "page"]
description = "Talk."
schema = { type = "object" }

[[kernel.nodes]]
path = "chatty"
description = "how much it talked"
"#;

fn a_set_fills_the_cache_and_frames_the_node() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "chatty", CHATTY);
    let mut found =
        taji_host::discover(plugins.path(), state.path(), &NO_PYTHON, || DEV, starting());
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let (tx, events) = std::sync::mpsc::channel();
    let mut b = Build::new(Post::new(move |e| tx.send(e).unwrap()));
    hosted.build(&mut b);
    b.agrees(&hosted.manifest()).unwrap();
    let ctx = taji_plugin::NodeCtx {
        bindings: Default::default(),
        query: Default::default(),
    };
    let read = |b: &Build| (b.nodes[0].1)(&ctx);
    assert_eq!(read(&b), Some(Ok(Value::Null)), "null until it first says");
    block_on(async {
        let call = Call {
            bindings: Default::default(),
            args: Default::default(),
        };
        let cx = Cx::new("chatty", Post::new(|_| {}));
        b.verbs[0].1.call(call, &cx).await.unwrap();
        for _ in 0..100 {
            if read(&b) == Some(Ok(json!({ "n": 1 }))) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(read(&b), Some(Ok(json!({ "n": 1 }))));
        hosted.process().stop().await;
    });
    let mut emit = Emit::default();
    hosted.on_event(events.recv().unwrap().as_ref(), &mut emit);
    assert_eq!(emit.frames(), vec![Frame::Changed("chatty".into())]);
    let home = state.path().join("plugins/chatty");
    let log = std::fs::read_to_string(home.join("log")).unwrap();
    assert!(
        log.contains("taji: dropped a line that is not a JSON object: chatter that is not JSON"),
        "{log}"
    );
    every_line_validates(&home);
}

const SETFLOOD: &str = r#"
id = "setflood"
name = "SetFlood"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "setflood"]

[[kernel.verbs]]
route = "setflood/burst"
name = "setflood_burst"
scopes = ["local", "agent", "page"]
description = "Flood sets."
schema = { type = "object" }

[[kernel.nodes]]
path = "setflood/a"
description = "first node"

[[kernel.nodes]]
path = "setflood/b"
description = "second node"
"#;

fn a_set_flood_coalesces_to_one_pending_moved_per_node() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "setflood", SETFLOOD);
    let mut found =
        taji_host::discover(plugins.path(), state.path(), &NO_PYTHON, || DEV, starting());
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let (tx, events) = std::sync::mpsc::channel();
    let mut b = Build::new(Post::new(move |e| tx.send(e).unwrap()));
    hosted.build(&mut b);
    b.agrees(&hosted.manifest()).unwrap();
    let ctx = taji_plugin::NodeCtx {
        bindings: Default::default(),
        query: Default::default(),
    };
    let read = |b: &Build, idx: usize| (b.nodes[idx].1)(&ctx);

    block_on(async {
        let burst = |from: u64, count: u64| {
            let call = Call {
                bindings: Default::default(),
                args: json!({ "from": from, "count": count })
                    .as_object()
                    .unwrap()
                    .clone(),
            };
            let cx = Cx::new("setflood", Post::new(|_| {}));
            let verb = &b.verbs[0].1;
            async move { verb.call(call, &cx).await.unwrap() }
        };

        burst(1, 200).await;
        assert_eq!(read(&b, 0), Some(Ok(json!({ "i": 200 }))));
        assert_eq!(read(&b, 1), Some(Ok(json!({ "i": 200 }))));
        let mut emit = Emit::default();
        let first: Vec<_> = events.try_iter().collect();
        assert_eq!(
            first.len(),
            2,
            "400 sets across 2 nodes coalesce to one pending Moved per node"
        );
        for event in first {
            hosted.on_event(event.as_ref(), &mut emit);
        }
        assert_eq!(
            emit.frames(),
            vec![
                Frame::Changed("setflood/a".into()),
                Frame::Changed("setflood/b".into()),
            ]
        );

        // After on_event drains the pending Moved, a later flood posts one per node again.
        burst(201, 50).await;
        assert_eq!(read(&b, 0), Some(Ok(json!({ "i": 250 }))));
        assert_eq!(read(&b, 1), Some(Ok(json!({ "i": 250 }))));
        let second: Vec<_> = events.try_iter().collect();
        assert_eq!(second.len(), 2, "second burst posts one Moved per node");
        let mut emit = Emit::default();
        for event in second {
            hosted.on_event(event.as_ref(), &mut emit);
        }
        assert_eq!(
            emit.frames(),
            vec![
                Frame::Changed("setflood/a".into()),
                Frame::Changed("setflood/b".into()),
            ]
        );
        hosted.process().stop().await;
    });
}

fn stop_leaves_no_pid_and_reap_kills_a_left_child() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let file = state.path().join("plugins/echo/pid");
        let p = process(state.path(), "echo");
        let pid = p.call("verb", verb(json!({}))).await.unwrap()["pid"].to_string();
        let held = std::fs::read_to_string(&file).unwrap();
        assert!(held.starts_with(&format!("{pid} ")), "{held}");
        p.stop().await;
        assert!(!file.exists(), "stop leaves no pid file");
        assert!(!alive(&pid), "stop leaves no process");

        // A kernel SIGKILLed while its child ran: the child and its pid file outlive it.
        let p = process(state.path(), "echo");
        let pid = p.call("verb", verb(json!({}))).await.unwrap()["pid"].to_string();
        let held = std::fs::read_to_string(&file).unwrap();
        taji_host::reap(state.path());
        until_dead(&pid).await;
        assert!(!alive(&pid), "reap kills it");
        assert!(!file.exists());

        // A recycled pid: alive, but started at another time than the file says.
        let p = process(state.path(), "echo");
        let pid = p.call("verb", verb(json!({}))).await.unwrap()["pid"].to_string();
        let started: u64 = held.split(' ').nth(1).unwrap().parse().unwrap();
        std::fs::write(&file, format!("{pid} {}", started + 1)).unwrap();
        taji_host::reap(state.path());
        assert!(alive(&pid), "a recycled pid is spared");
        assert!(!file.exists());
        p.stop().await;
    });
}

fn stop_closes_stdin_before_the_kill() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "echo");
        p.call("verb", verb(json!({}))).await.unwrap();
        p.stop().await;
        assert!(
            state.path().join("plugins/echo/data/ended").exists(),
            "it read the end of its stdin before any kill"
        );
    });
}

fn a_program_outside_its_directory_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "chatty", CHATTY);
    let outside = common::real(&plugins.path().join("chatty").join(copied()));
    // With `/`: a backslash is an escape in the manifest's TOML.
    let outside = outside.to_string_lossy().replace('\\', "/");
    let named = |id: &str, run0: &str| {
        CHATTY
            .replace("id = \"chatty\"", &format!("id = \"{id}\""))
            .replace("chatty_talk", &format!("{id}_talk"))
            .replace("run = [\"child\"", &format!("run = [\"{run0}\""))
    };
    plugin_dir(plugins.path(), "up", &named("up", "../chatty/child"));
    plugin_dir(plugins.path(), "abs", &named("abs", &outside));
    #[cfg(unix)]
    {
        let link = plugin_dir(plugins.path(), "link", &named("link", "child"));
        std::fs::remove_file(link.join("child")).unwrap();
        std::os::unix::fs::symlink(&*outside, link.join("child")).unwrap();
    }
    let mut gated = 0;
    let found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        || {
            gated += 1;
            DEV
        },
        starting(),
    );
    let said: Vec<(String, String)> = found
        .into_iter()
        .map(|f| match f {
            Ok(h) => (h.manifest().id, "ok".into()),
            Err((m, why)) => (m.unwrap().id, why),
        })
        .collect();
    let outside_of = |run0: &str| format!("[process] `run[0]` `{run0}` is outside its directory");
    let mut refused = vec![
        ("abs".to_string(), outside_of(&outside)),
        ("chatty".into(), "ok".into()),
        ("up".into(), outside_of("../chatty/child")),
    ];
    if cfg!(unix) {
        refused.insert(2, ("link".into(), outside_of("child")));
    }
    assert_eq!(said, refused);
    assert_eq!(gated, 1, "the gate runs once");
}

fn a_shut_gate_spawns_nothing() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "chatty", CHATTY);
    let found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        || Err(SHUT.into()),
        starting(),
    );
    let [Err((Some(m), why))] = &found[..] else {
        panic!("one refusal")
    };
    assert_eq!((m.id.as_str(), why.as_str()), ("chatty", SHUT));
    block_on(async {
        let p = Process::new(
            spec(state.path(), "echo", Duration::from_secs(5)),
            &Err(SHUT.into()),
        );
        assert_eq!(p.sandbox(), SHUT);
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((r.status, r.reason.as_str()), (403, SHUT));
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        let p = Process::gated(
            spec(state.path(), "echo", Duration::from_secs(5)),
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Err(SHUT.into())
            }),
        );
        assert_eq!(asked.load(Ordering::SeqCst), 0, "asked at its first need");
        assert_eq!(p.status(), Err(SHUT.into()));
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((r.status, r.reason.as_str()), (403, SHUT));
        assert_eq!(asked.load(Ordering::SeqCst), 1, "asked once");
    });
    assert!(!state.path().join("plugins").exists(), "nothing started");
}

fn a_hello_then_an_exit_restarts_after_its_backoff() {
    let state = tempfile::tempdir().unwrap();
    // Several workers: `serve` may record the exit before `start` returns.
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let p = process(state.path(), "quick");
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str()),
                (502, "plugin_exited"),
                "{}",
                r.reason
            );
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str()),
                (502, "plugin_exited"),
                "{}",
                r.reason
            );
            p.status().unwrap();
        });
    let starts = std::fs::read_to_string(state.path().join("plugins/quick/data/starts")).unwrap();
    assert_eq!(
        starts.lines().count(),
        2,
        "restarted once its backoff was over"
    );
}

fn a_line_over_the_maximum_is_an_exit() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = Process::new(spec(state.path(), "huge", Duration::from_secs(10)), &DEV);
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (
                502,
                "plugin_exited",
                "huge exited (sent a line over 16 MiB)"
            )
        );
    });
}

fn sdk_say(args: Value) -> Value {
    json!({ "route": "sdk/say", "bindings": {}, "args": args })
}

fn the_sdk_refuses_a_call_of_an_unknown_kind() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "sdk");
        let r = p.call("bogus", json!({})).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (
                400,
                "unknown_kind",
                "taji-plugin/1 has no `bogus` call here"
            )
        );
        assert_eq!(p.call("verb", sdk_say(json!({}))).await.unwrap(), json!({}));
        p.stop().await;
    });
}

fn the_sdk_ends_at_a_kernel_line_over_the_maximum() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "sdk");
        let blob = "x".repeat(taji_plugin::MAX_LINE);
        let r = p
            .call("verb", sdk_say(json!({ "blob": blob })))
            .await
            .unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str()),
            (502, "plugin_exited"),
            "{}",
            r.reason
        );
        p.stop().await;
    });
    let log = std::fs::read_to_string(state.path().join("plugins/sdk/log")).unwrap();
    assert!(
        log.contains("taji-sdk: the kernel sent a line over 16 MiB"),
        "{log}"
    );
}

/// The `bars` child's answer to a `read`: `NOPE/USD` is `404 not_listed`;
/// `OUT/USD` one row at `to`, outside `[from, to)`; any other item the first
/// three bars of the asked timeframe from `from`.
fn bars_rows(id: u64, ask: &Value) -> Value {
    let (from, to) = (ask["from"].as_i64().unwrap(), ask["to"].as_i64().unwrap());
    let step = if ask["words"]["timeframe"] == "D" {
        86_400
    } else {
        60
    };
    let times: Vec<i64> = match ask["asked"].as_str().unwrap() {
        "NOPE/USD" => {
            let refusal = json!({ "status": 404, "error": "not_listed", "reason": "the child lists no NOPE/USD" });
            return json!({ "id": id, "refusal": refusal });
        }
        "OUT/USD" => vec![to],
        _ => (0..3)
            .map(|n| from + n * step)
            .filter(|t| *t < to)
            .collect(),
    };
    let rows: Vec<Value> = (times.into_iter())
        .map(|ts_utc| {
            json!({ "ts_utc": ts_utc, "open": "100.00", "high": "101.00",
            "low": "99.00", "close": "100.50", "volume": "7" })
        })
        .collect();
    json!({ "id": id, "ok": { "rows": rows } })
}

/// The `quotes` child's answer to a `read`: `NOPE/USD` is `404 not_listed`;
/// `NONE/USD` no row; `TWO/USD` two quote rows; `TRADE/USD` one trade row;
/// any other item a delayed quote and a live trade.
fn quotes_rows(id: u64, ask: &Value) -> Value {
    let quote = json!({ "bid_price": "99.95", "ask_price": "100.05", "delayed": true });
    let trade = json!({ "price": "100.00", "delayed": false });
    let rows = match ask["asked"].as_str().unwrap() {
        "NOPE/USD" => {
            let refusal = json!({ "status": 404, "error": "not_listed", "reason": "the child lists no NOPE/USD" });
            return json!({ "id": id, "refusal": refusal });
        }
        "NONE/USD" => json!([]),
        "TWO/USD" => json!([quote, quote]),
        "TRADE/USD" => json!([trade]),
        _ => json!([quote, trade]),
    };
    json!({ "id": id, "ok": { "rows": rows } })
}

/// The `depth` child's book: two levels a side, the first bid with an order
/// count and a vendor stamp, the last ask no size.
fn book_rows() -> Vec<Value> {
    vec![
        json!({ "side": "bid", "level": 0, "price": "99.95", "size": "10", "count": 3,
            "ts_event": "1700000000000000000" }),
        json!({ "side": "bid", "level": 1, "price": "99.90", "size": "20" }),
        json!({ "side": "ask", "level": 0, "price": "100.05", "size": "11" }),
        json!({ "side": "ask", "level": 1, "price": "100.10", "size": null }),
    ]
}

/// The `depth` child's answer to a `read`: `SYM/USD` a book whose first row
/// states its own symbol; any other item [`book_rows`].
fn depth_rows(id: u64, ask: &Value) -> Value {
    let mut rows = book_rows();
    if ask["asked"] == "SYM/USD" {
        rows[0]["symbol"] = "SYM/USD".into();
    }
    json!({ "id": id, "ok": { "rows": rows } })
}

/// The `depth` child's lines for one sub of a set it answered: [`book_rows`]
/// twice, `BAD/USD`'s with a negative size at its second row.
fn depth_pushed(sub: &Value) -> Vec<Value> {
    let mut rows = book_rows();
    if sub["asked"] == "BAD/USD" {
        rows[1]["size"] = "-1".into();
    }
    let push = json!({ "push": { "sub": sub["sub"], "rows": rows } });
    vec![push.clone(), push]
}

/// The `chain` child's answer to a `read`: spot 101 and the calls and puts of
/// strikes 90, 100 and 110 at two expiries, each stating its bid and ask and
/// no `mid`, whatever underlying is asked.
fn chain_rows(id: u64) -> Value {
    let mut rows = Vec::new();
    for expiry in ["300119", "300215"] {
        for strike in ["00090000", "00100000", "00110000"] {
            for (right, bid, ask) in [("C", "5.10", "5.30"), ("P", "3.10", "3.50")] {
                let contract = format!("TOY{expiry}{right}{strike}");
                rows.push(json!({ "contract": contract, "bid": bid, "ask": ask }));
            }
        }
    }
    json!({ "id": id, "ok": { "rows": rows, "spot": "101.00" } })
}

/// The `earnings` child's answer to a `read`: two `TOY` reports, whatever is
/// asked.
fn earnings_rows(id: u64) -> Value {
    let rows = json!([
        { "symbol": "TOY", "ts_utc": 1_706_140_800, "report_date": "2024-01-25",
            "knowable_utc": 1_706_216_700, "timing": "amc", "fiscal_year": 2023,
            "fiscal_period": "Q4", "eps_estimate": "2.00", "eps_actual": "2.10" },
        { "symbol": "TOY", "ts_utc": 1_714_003_200, "report_date": "2024-04-25",
            "knowable_utc": 1_714_075_500, "timing": "amc", "fiscal_year": 2024,
            "fiscal_period": "Q1", "eps_estimate": "2.20", "eps_actual": "2.05" },
    ]);
    json!({ "id": id, "ok": { "rows": rows } })
}

/// `Decimal::MAX`, past what the store holds.
const MAX: &str = "79228162514264337593543950335";

/// The `hostile` child's refusal reason's bytes: 4 MiB.
const LONG: usize = 4 << 20;

fn long() -> Value {
    json!({ "status": 503, "error": "unavailable", "reason": "x".repeat(LONG) })
}

/// The `hostile` child's answer to a `read`, by asked item: `LONG/USD` is
/// refused as [`long`]; `MAX/USD` states [`MAX`] as a bar's volume and a
/// quote's bid and ask; `NEG/USD` prices a bar and a trade at -1 and
/// `ZERO/USD` at 0. A chain's one row bids and asks [`MAX`].
fn hostile_rows(id: u64, ask: &Value) -> Value {
    let asked = ask["asked"].as_str().unwrap();
    let price = match asked {
        "NEG/USD" => "-1",
        "ZERO/USD" => "0",
        _ => "100.00",
    };
    let rows = match ask["product"].as_str().unwrap() {
        _ if asked == "LONG/USD" => return json!({ "id": id, "refusal": long() }),
        "chains" => {
            let row = json!({ "contract": "TOY300119C00090000", "bid": MAX, "ask": MAX });
            return json!({ "id": id, "ok": { "rows": [row], "spot": "101.00" } });
        }
        "bars" => {
            let volume = if asked == "MAX/USD" { MAX } else { "7" };
            json!([{ "ts_utc": ask["from"], "open": price, "high": price, "low": price,
                "close": price, "volume": volume }])
        }
        _ if asked == "MAX/USD" => json!([{ "bid_price": MAX, "ask_price": MAX }]),
        _ => json!([{ "price": price }]),
    };
    json!({ "id": id, "ok": { "rows": rows } })
}

/// 2024-01-02 00:00 UTC, on the minute: the `bars` child's first pushed bar.
const BARS_AT: i64 = 1_704_153_600;

/// The `bars` child's lines for one sub of a set it answered: `END/USD` is
/// ended 404; `OFF/USD` pushes a bar a second past [`BARS_AT`]; any other
/// item [`BARS_AT`]'s bar, then the next minute's forming, then final.
fn bars_pushed(sub: &Value) -> Vec<Value> {
    let id = &sub["sub"];
    let push = |ts_utc: i64, closed: Option<bool>| {
        let mut row = json!({ "ts_utc": ts_utc, "open": "100.00", "high": "101.00",
            "low": "99.00", "close": "100.50", "volume": "7" });
        if let Some(closed) = closed {
            row["closed"] = closed.into();
        }
        json!({ "push": { "sub": id, "rows": [row] } })
    };
    match sub["asked"].as_str().unwrap() {
        "END/USD" => {
            vec![
                json!({ "end": { "sub": id, "status": 404, "reason": "the child lists no END/USD" } }),
            ]
        }
        "OFF/USD" => vec![push(BARS_AT + 1, None)],
        _ => vec![
            push(BARS_AT, None),
            push(BARS_AT + 60, Some(false)),
            push(BARS_AT + 60, Some(true)),
        ],
    }
}

/// The `stream` child's stdout and `$HOME/lines`, shared by its two threads.
struct Out {
    home: PathBuf,
    out: Mutex<std::io::Stdout>,
}

impl Out {
    fn say(&self, line: &Value, recorded: bool) {
        let mut out = self.out.lock().unwrap();
        if recorded {
            self.record("out", &line.to_string());
        }
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
    }

    fn record(&self, dir: &str, line: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join("lines"))
            .unwrap();
        writeln!(f, "{}", json!({ "dir": dir, "line": line })).unwrap();
    }

    fn append(&self, file: &str, line: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join(file))
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

/// The `stream` child: counts its starts in `$HOME/starts`, appends each
/// `subscribe`'s subs to `$HOME/subs` and answers it `ok {}` (but a set
/// holding `$HANG`), and every 50 ms pushes one quote per sub of the last
/// set it answered `ok` off a second thread. By asked item: `$BAD` pushes a row with a key `QuoteRow` lacks,
/// `$NOPE` is ended 404, `$ONCE` exits 200 ms after its first row on the
/// first start alone and `$EXIT` on every start, and `$FLOOD` is 5000 rows
/// of 1 KiB at once, each counted in `$HOME/written`. `$AGAIN` is `$ONCE`,
/// and a set holding it is refused 404 on every later start; `$WIDE` pushes
/// 129 rows at once, `$SHORT` a negative size, and a set holding `$LONG` is
/// refused 400 with a reason of 1000 bytes; once a set holding `$STALL` is
/// answered, it pushes one row and reads its stdin no more. Any other call it refuses `400
/// unknown_kind`.
fn streamer(id: &str, home: &Path) -> ! {
    let out = Arc::new(Out {
        home: home.to_path_buf(),
        out: Mutex::new(std::io::stdout()),
    });
    out.append("starts", "start");
    out.say(
        &json!({ "hello": "taji-plugin/1", "id": id, "version": "0.1.0" }),
        true,
    );
    let set: Arc<Mutex<Vec<(u64, String)>>> = Arc::default();
    let (pushing, held) = (out.clone(), set.clone());
    std::thread::spawn(move || {
        for n in 1u64.. {
            std::thread::sleep(Duration::from_millis(50));
            for (sub, asked) in held.lock().unwrap().clone() {
                let row = match asked.as_str() {
                    "$NOPE" | "$FLOOD" | "$HANG" | "$LONG" | "$STALL" => continue,
                    "$BAD" => json!({ "bid": "1" }),
                    "$SHORT" => json!({ "bid_size": "-1" }),
                    _ => json!({
                        "bid_price": format!("20.{:02}", n % 100),
                        "ask_price": format!("21.{:02}", n % 100),
                    }),
                };
                let rows = vec![row; if asked == "$WIDE" { 129 } else { 1 }];
                pushing.say(&json!({ "push": { "sub": sub, "rows": rows } }), true);
                let marker = pushing.home.join("once");
                let once = matches!(asked.as_str(), "$ONCE" | "$AGAIN");
                if asked == "$EXIT" || (once && !marker.exists()) {
                    std::fs::write(marker, "").unwrap();
                    std::thread::sleep(Duration::from_millis(200));
                    std::process::exit(3);
                }
            }
        }
    });
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        out.record("in", &line);
        let msg: Value = serde_json::from_str(&line).unwrap();
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let Some(subs) = msg["subscribe"]["subs"].as_array() else {
            let refusal =
                json!({ "status": 400, "error": "unknown_kind", "reason": "subscribe only" });
            out.say(&json!({ "id": id, "refusal": refusal }), true);
            continue;
        };
        out.append("subs", &Value::Array(subs.clone()).to_string());
        let now: Vec<(u64, String)> = subs
            .iter()
            .map(|s| {
                (
                    s["sub"].as_u64().unwrap(),
                    s["asked"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let holds = |item: &str| now.iter().any(|(_, asked)| asked == item);
        if holds("$HANG") {
            continue;
        }
        let refusal = if holds("$AGAIN") && home.join("once").exists() {
            Some(
                json!({ "status": 404, "error": "not_listed", "reason": "the child lists $AGAIN no more" }),
            )
        } else if holds("$LONG") {
            Some(json!({ "status": 400, "error": "bad_ask", "reason": "x".repeat(1000) }))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            out.say(&json!({ "id": id, "refusal": refusal }), true);
            continue;
        }
        *set.lock().unwrap() = now.clone();
        out.say(&json!({ "id": id, "ok": {} }), true);
        if let Some((sub, _)) = now.iter().find(|(_, asked)| asked == "$STALL") {
            let row = json!({ "bid_price": "20.00", "ask_price": "21.00" });
            out.say(&json!({ "push": { "sub": sub, "rows": [row] } }), true);
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        for (sub, asked) in now {
            if asked == "$NOPE" {
                let end =
                    json!({ "sub": sub, "status": 404, "reason": "the child lists no $NOPE" });
                out.say(&json!({ "end": end }), true);
            }
            if asked == "$FLOOD" {
                let pad = "x".repeat(1024);
                for n in 1..=5000 {
                    let row = json!({ "bid_price": pad });
                    out.say(&json!({ "push": { "sub": sub, "rows": [row] } }), false);
                    std::fs::write(home.join("written"), n.to_string()).unwrap();
                }
            }
        }
    }
    std::process::exit(0)
}

/// A kernel's side of a source's door that answers nothing: these tests
/// need its runtime alone.
struct Nobody;

impl Host for Nobody {
    fn gate(&self, id: &str) -> Result<Arc<SourceGate>, VendorError> {
        Err(VendorError::NoSource(id.into()))
    }
    fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
        None
    }
    fn seat_grants(&self, _: &str, _: Plan) {}
    fn forget_grants(&self, _: &str) {}
    fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
        None
    }
    fn lapse(&self, _: &str, _: &str) {}
    fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
    fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
        None
    }
}

const STREAM: &str = r#"
id = "stream"
name = "Stream"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "stream"]
call_timeout_s = 1

[[sources]]
id = "stream"
reads = [{ class = "index", product = "quotes", span = "live", delay_s = 0 }]
"#;

/// The `stream` plugin discovered on a fresh state, its source built as a
/// hub builds it.
struct Streamed {
    hosted: Hosted,
    source: Arc<dyn Source>,
    cx: Cx,
    /// Its process's `HOME`.
    home: PathBuf,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// Inside a runtime: the source's `Cx` is on the current one.
fn streamed() -> Streamed {
    sourced("stream", STREAM)
}

/// Plugin `id` of `manifest`, as [`streamed`].
fn sourced(id: &'static str, manifest: &str) -> Streamed {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), id, manifest);
    let mut found =
        taji_host::discover(plugins.path(), state.path(), &NO_PYTHON, || DEV, starting());
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let mut b = Build::new(Post::new(|_| {}));
    hosted.build(&mut b);
    let source = (b.sources[0])();
    let host: Weak<dyn Host> = Weak::<Nobody>::new();
    Streamed {
        hosted,
        source,
        cx: Cx::hub(host, tokio::runtime::Handle::current(), id),
        home: state.path().join("plugins").join(id).join("data"),
        _dirs: (plugins, state),
    }
}

fn quotes_of(item: &str) -> TickAsk {
    let asked: Subject = item.parse().unwrap();
    TickAsk {
        class: InstrumentClass::Index,
        product: DataProduct::Quotes,
        asked,
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    }
}

impl Streamed {
    fn open(&self, item: &str) -> (TickRx, AbortHandle) {
        let (tx, rx) = tick_channel(256);
        let task = self
            .source
            .open_ticks(&self.cx, &quotes_of(item), tx)
            .unwrap();
        (rx, task)
    }

    fn shut(&self, item: &str) -> Option<String> {
        self.source.shut(&self.cx, &quotes_of(item))
    }

    /// Each `subscribe`'s asked items, in order.
    fn sets(&self) -> Vec<Vec<String>> {
        self.subs()
            .iter()
            .map(|line| {
                let subs: Vec<Value> = serde_json::from_str(line).unwrap();
                subs.iter()
                    .map(|s| s["asked"].as_str().unwrap().to_string())
                    .collect()
            })
            .collect()
    }

    /// Each `subscribe`'s subs, as the child read them.
    fn subs(&self) -> Vec<String> {
        std::fs::read_to_string(self.home.join("subs"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn starts(&self) -> usize {
        std::fs::read_to_string(self.home.join("starts"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

/// The next event, within 10 s.
async fn heard(rx: &mut TickRx) -> TickEvent {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
            Ok(Ok(event)) => return event,
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(broadcast::error::RecvError::Closed)) => panic!("the channel closed"),
            Err(_) => panic!("nothing in 10 s"),
        }
    }
}

/// The next quote, past any other event.
async fn quote(rx: &mut TickRx) -> QuoteTick {
    loop {
        if let TickEvent::Quote(q) = heard(rx).await {
            return q;
        }
    }
}

/// The next event that is not a quote.
async fn told(rx: &mut TickRx) -> TickEvent {
    loop {
        match heard(rx).await {
            TickEvent::Quote(_) => {}
            event => return event,
        }
    }
}

async fn settle(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{what} never happened");
}

fn two_opens_are_one_set_and_each_sub_gets_its_own_rows() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        let (mut two, _two) = s.open("index:$TWO");
        for (rx, symbol) in [(&mut toy, "$TOY"), (&mut two, "$TWO")] {
            let q = quote(rx).await;
            assert_eq!(
                (q.symbol.as_str(), q.class, q.provider.wire()),
                (symbol, InstrumentClass::Index, "stream")
            );
            assert!(q.bid_price.is_some() && q.ask_price.is_some(), "{q:?}");
            assert!(q.ts_init > 1_700_000_000_000_000_000, "{}", q.ts_init);
        }
        assert_eq!(s.sets(), [["$TOY", "$TWO"]], "both opens are one subscribe");
        let subs: Vec<Value> = serde_json::from_str(&s.subs()[0]).unwrap();
        assert_ne!(subs[0]["sub"], subs[1]["sub"]);
        assert_eq!(
            (&subs[0]["source"], &subs[0]["product"]),
            (&json!("stream"), &json!("quotes"))
        );
        s.hosted.process().stop().await;
        every_line_validates(s.home.parent().unwrap());
    });
}

fn a_restarted_process_is_sent_the_set_again_with_no_call() {
    block_on(async {
        let s = streamed();
        let (mut once, _once) = s.open("index:$ONCE");
        quote(&mut once).await;
        assert_eq!(
            told(&mut once).await,
            TickEvent::Shut("stream restarting".into())
        );
        assert_eq!(s.shut("index:$ONCE").as_deref(), Some("stream restarting"));
        quote(&mut once).await;
        assert_eq!(s.shut("index:$ONCE"), None, "a row resumes it");
        assert_eq!(s.starts(), 2);
        let subs = s.subs();
        assert_eq!(subs.len(), 2, "{subs:?}");
        assert_eq!(subs[0], subs[1], "the same subs, ids kept");
        s.hosted.process().stop().await;
    });
}

fn a_recycled_process_with_subs_open_is_restarted_and_sent_the_set_again() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        quote(&mut toy).await;
        s.hosted.process().recycle().await;
        assert_eq!(
            told(&mut toy).await,
            TickEvent::Shut("stream restarting".into())
        );
        quote(&mut toy).await;
        assert_eq!(s.shut("index:$TOY"), None, "a row resumes it");
        assert_eq!(s.starts(), 2);
        assert_eq!(s.sets(), [["$TOY"], ["$TOY"]]);
        s.hosted.process().stop().await;
    });
}

fn a_streaming_process_is_pinged_and_an_unknown_kind_answer_is_alive() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        quote(&mut toy).await;
        advance(Duration::from_secs(10)).await;
        let lines = s.home.join("lines");
        settle("a ping", || {
            std::fs::read_to_string(&lines)
                .unwrap_or_default()
                .contains(r#"\"ping\":{}"#)
        })
        .await;
        // Past its 1 s deadline.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        quote(&mut toy).await;
        assert_eq!(s.starts(), 1);
        s.hosted.process().stop().await;
        every_line_validates(s.home.parent().unwrap());
    });
}

fn a_streaming_process_that_answers_no_ping_is_an_exit_and_restarts() {
    block_on(async {
        let s = streamed();
        let (mut stall, _stall) = s.open("index:$STALL");
        // Its row follows its answer on the one pipe: heard, the subscribe is answered before time jumps past its deadline.
        quote(&mut stall).await;
        advance(Duration::from_secs(10)).await;
        assert_eq!(
            told(&mut stall).await,
            TickEvent::Shut("stream restarting".into())
        );
        let log = std::fs::read_to_string(s.home.parent().unwrap().join("log")).unwrap();
        assert!(
            log.contains("exited (did not answer a ping in 1 s)"),
            "{log}"
        );
        settle("its restart", || s.subs().len() == 2).await;
        assert_eq!(s.starts(), 2);
        s.hosted.process().stop().await;
    });
}

fn a_closed_sub_leaves_the_set_and_the_empty_set_is_sent_only_to_a_running_process() {
    block_on(async {
        let s = streamed();
        let (mut toy, toy_task) = s.open("index:$TOY");
        let (mut two, two_task) = s.open("index:$TWO");
        quote(&mut toy).await;
        quote(&mut two).await;
        two_task.abort();
        settle("$TWO left the set", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        toy_task.abort();
        settle("the empty set sent", || {
            s.sets().last() == Some(&Vec::new())
        })
        .await;
        assert!(s.hosted.process().up());

        let (mut once, once_task) = s.open("index:$ONCE");
        quote(&mut once).await;
        assert_eq!(
            told(&mut once).await,
            TickEvent::Shut("stream restarting".into())
        );
        assert!(!s.hosted.process().up());
        once_task.abort();
        // Past the 1 s backoff: an empty set starts nothing.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(s.sets().last(), Some(&vec!["$ONCE".to_string()]));
        assert_eq!(s.starts(), 1);
        assert!(!s.hosted.process().up());
    });
}

fn a_row_off_its_schema_ends_its_sub_alone() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        let (mut bad, _bad) = s.open("index:$BAD");
        let (mut short, _short) = s.open("index:$SHORT");
        for (rx, said) in [
            (&mut bad, "row 0: unknown field `bid`"),
            (&mut short, "row 0: a size is never negative: -1"),
        ] {
            let TickEvent::Lapsed(why) = heard(rx).await else {
                panic!("not Lapsed")
            };
            let said = format!("stream pushed a quotes row off its schema: {said}");
            assert!(why.starts_with(&said), "{why}");
        }
        settle("$BAD left the set", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        quote(&mut toy).await;
        assert!(s.hosted.process().up());
        s.hosted.process().stop().await;
    });
}

fn an_unanswered_subscribe_lapses_the_subs_it_first_carried() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        quote(&mut toy).await;
        let (mut hang, _hang) = s.open("index:$HANG");
        assert_eq!(
            told(&mut hang).await,
            TickEvent::Lapsed("stream: 504 timeout: stream did not answer in 1 s".into())
        );
        settle("the next set sent", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        assert_eq!(s.sets()[1], ["$TOY", "$HANG"]);
        quote(&mut toy).await;
        s.hosted.process().stop().await;
    });
}

fn the_fifth_exit_lapses_every_sub() {
    block_on(async {
        let s = streamed();
        let (mut exits, _exits) = s.open("index:$EXIT");
        for backoff in [1, 2, 4, 8] {
            assert_eq!(
                told(&mut exits).await,
                TickEvent::Shut("stream restarting".into())
            );
            advance(Duration::from_secs(backoff)).await;
        }
        assert_eq!(
            told(&mut exits).await,
            TickEvent::Lapsed(
                "stream exited (exit code 3), its 5th exit in 10 minutes; off until Taji restarts"
                    .into()
            )
        );
        assert_eq!(s.starts(), 5);
    });
}

fn a_flooding_process_is_held_by_its_pipe() {
    let state = tempfile::tempdir().unwrap();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let p = process(state.path(), "stream");
            let (release, held) = std::sync::mpsc::channel::<()>();
            let held = Mutex::new(Some(held));
            // The runner's task stalls on the first push, so nothing drains its lines.
            p.on_message(move |kind, _| {
                let first = if kind == "push" {
                    held.lock().unwrap().take()
                } else {
                    None
                };
                if let Some(held) = first {
                    held.recv().unwrap();
                }
            });
            let sub = json!({ "sub": 1, "source": "stream", "product": "quotes", "class": "index",
                "asked": "$FLOOD" });
            p.call("subscribe", json!({ "subs": [sub] })).await.unwrap();
            let file = state.path().join("plugins/stream/data/written");
            let written = || {
                std::fs::read_to_string(&file)
                    .ok()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0)
            };
            let mut last = usize::MAX;
            while written() != last {
                last = written();
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            // Rows of 1 KiB: the pump's line, the reader's and its 8 KiB, and
            // the pipe's 64 KiB.
            assert!((1..128).contains(&last), "held at {last} of 5000");
            release.send(()).unwrap();
            settle("the flood drained", || written() == 5000).await;
            p.stop().await;
        });
}

fn a_sub_open_across_a_restart_ends_when_the_restarted_process_refuses_it() {
    block_on(async {
        let s = streamed();
        let (mut again, _again) = s.open("index:$AGAIN");
        quote(&mut again).await;
        assert_eq!(
            told(&mut again).await,
            TickEvent::Shut("stream restarting".into())
        );
        // In the backoff: its first subscribe is answered `502 plugin_exited`.
        let (mut late, _late) = s.open("index:$LATE");
        for rx in [&mut again, &mut late] {
            assert_eq!(
                told(rx).await,
                TickEvent::Lapsed("stream: 404 not_listed: the child lists $AGAIN no more".into())
            );
        }
        assert_eq!(s.starts(), 2);
        s.hosted.process().stop().await;
    });
}

fn a_push_over_the_hubs_depth_ends_its_sub_alone() {
    block_on(async {
        let s = streamed();
        let (mut toy, _toy) = s.open("index:$TOY");
        let (mut wide, _wide) = s.open("index:$WIDE");
        assert_eq!(
            heard(&mut wide).await,
            TickEvent::Lapsed("stream pushed 129 rows in one push, over its 128".into())
        );
        settle("$WIDE left the set", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        quote(&mut toy).await;
        s.hosted.process().stop().await;
    });
}

fn a_refused_subscribes_reason_is_clipped() {
    block_on(async {
        let s = streamed();
        let (mut long, _long) = s.open("index:$LONG");
        let TickEvent::Lapsed(why) = heard(&mut long).await else {
            panic!("not Lapsed")
        };
        assert!(why.starts_with("stream: 400 bad_ask: xxx"), "{why}");
        assert_eq!(why.len(), 200, "{why}");
        s.hosted.process().stop().await;
    });
}

fn a_refusal_in_the_hosts_own_word_is_a_bad_answer() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "forge");
        for (status, error) in [
            (502, "plugin_exited"),
            (403, "plugin_disabled"),
            (504, "timeout"),
            (502, "bad_answer"),
        ] {
            let args = json!({ "status": status, "error": error });
            let r = p
                .call("verb", json!({ "route": "forge", "args": args }))
                .await
                .unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str(), r.reason.as_str()),
                (
                    502,
                    "bad_answer",
                    format!("forge refused in `{error}`, a word only Taji says: forged").as_str()
                )
            );
        }
        let args = json!({ "status": 404, "error": "not_listed" });
        let r = p
            .call("verb", json!({ "route": "forge", "args": args }))
            .await
            .unwrap_err();
        assert_eq!((r.status, r.error.as_str()), (404, "not_listed"));
        assert!(p.up(), "a forged word is no exit");
        p.stop().await;
    });
}

const ASKER: &str = r#"
id = "asker"
name = "Asker"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "asker"]

[grants]
reads = ["quotes"]

[[kernel.verbs]]
route = "asker/ask"
description = "Ask."
schema = { type = "object" }
scopes = ["local"]
"#;

/// A [`Get`] answering `answer(product, query)`, counting its calls.
fn get_of(answer: fn(&str, &str) -> (u16, String, Vec<u8>)) -> (Get, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let get: Get = Arc::new(move |product, query| {
        counted.fetch_add(1, Ordering::Relaxed);
        let reply = answer(&product, &query);
        Box::pin(async move { reply })
    });
    (get, calls)
}

/// `ASKER` discovered with `get` and built, so its asks reach `get`.
fn hosted_asker(plugins: &Path, state: &Path, get: Get) -> Hosted {
    let stream = no_stream();
    hosted_with(plugins, state, ASKER, Asks { get, stream })
}

/// The asker child under `manifest`, discovered with `asks` and built.
fn hosted_with(plugins: &Path, state: &Path, manifest: &str, asks: Asks) -> Hosted {
    plugin_dir(plugins, "asker", manifest);
    let mut found = taji_host::discover(plugins, state, &NO_PYTHON, || DEV, asks);
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    hosted.build(&mut Build::new(Post::new(|_| {})));
    hosted
}

/// Each of `asks` asked during one call, and their answers in order.
async fn asked(p: &Process, asks: Value) -> Vec<Value> {
    let ok = p.call("verb", verb(json!({ "asks": asks }))).await.unwrap();
    ok["answers"].as_array().unwrap().clone()
}

fn get_ask(product: &str, query: &str) -> Value {
    json!({ "get": { "product": product, "query": query } })
}

fn refusal(status: u16, error: &str, reason: &str) -> Value {
    json!({ "refusal": { "status": status, "error": error, "reason": reason } })
}

const ARROW: &str = "application/vnd.apache.arrow.stream";

fn a_granted_get_answers_the_kernels_reply() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (get, calls) = get_of(|product, query| match (product, query) {
        ("quotes", "symbols=index:$TOY") => (200, ARROW.into(), b"rows".to_vec()),
        ("quotes", "") => (
            400,
            "application/json".into(),
            br#"{"error":"bad_ask","reason":"symbols: required"}"#.to_vec(),
        ),
        _ => (500, "text/plain".into(), b"oops".to_vec()),
    });
    let hosted = hosted_asker(plugins.path(), state.path(), get);
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([
                get_ask("quotes", "symbols=index:$TOY"),
                get_ask("quotes", ""),
                get_ask("quotes", "symbols=index:$OOPS"),
            ]),
        )
        .await;
        let rows =
            json!({ "ok": { "status": 200, "content_type": ARROW, "body_b64": "cm93cw==" } });
        assert_eq!(
            answers,
            [
                rows,
                refusal(400, "bad_ask", "symbols: required"),
                refusal(
                    502,
                    "bad_reply",
                    "the read answered 500 with no refusal body"
                ),
            ]
        );
        hosted.process().stop().await;
    });
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    every_line_validates(&state.path().join("plugins/asker"));
}

fn encode_arrow(batch: &arrow::record_batch::RecordBatch) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut writer = arrow::ipc::writer::StreamWriter::try_new(&mut buf, &batch.schema()).unwrap();
    writer.write(batch).unwrap();
    writer.finish().unwrap();
    buf
}

fn sample_arrow(spot: Option<&str>) -> Vec<u8> {
    use arrow::array::{
        ArrayRef, BooleanArray, Date32Array, Decimal128Array, Float64Array, Int64Array, ListArray,
        StringArray, StructArray, TimestampMicrosecondArray,
    };
    use arrow::buffer::{NullBuffer, OffsetBuffer};
    use arrow::datatypes::{DataType, Field, Fields, Schema, TimeUnit};
    use arrow::record_batch::RecordBatch;

    let list_item = Arc::new(Field::new("item", DataType::Float64, false));
    let struct_fields = Fields::from(vec![
        Field::new("name", DataType::Utf8, false),
        Field::new("qty", DataType::Int64, true),
    ]);
    let struct_item = Arc::new(Field::new(
        "item",
        DataType::Struct(struct_fields.clone()),
        false,
    ));

    let mut metadata = HashMap::new();
    if let Some(spot) = spot {
        metadata.insert("spot".into(), spot.into());
    }
    let schema = Arc::new(Schema::new_with_metadata(
        vec![
            Field::new("i", DataType::Int64, true),
            Field::new("f", DataType::Float64, true),
            Field::new("d", DataType::Decimal128(38, 10), true),
            Field::new("dt", DataType::Date32, true),
            Field::new(
                "ts",
                DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
                true,
            ),
            Field::new("s", DataType::Utf8, true),
            Field::new("b", DataType::Boolean, true),
            Field::new("nums", DataType::List(list_item.clone()), true),
            Field::new("legs", DataType::List(struct_item.clone()), true),
        ],
        metadata,
    ));

    let nums_values: ArrayRef = Arc::new(Float64Array::from(vec![1.5, 2.25]));
    let nums = ListArray::new(
        list_item,
        OffsetBuffer::new(vec![0, 2, 2].into()),
        nums_values,
        Some(NullBuffer::from(vec![true, false])),
    );

    let leg_names: ArrayRef = Arc::new(StringArray::from(vec!["a", "b"]));
    let leg_qtys: ArrayRef = Arc::new(Int64Array::from(vec![Some(3), None]));
    let leg_struct: ArrayRef =
        Arc::new(StructArray::try_new(struct_fields, vec![leg_names, leg_qtys], None).unwrap());
    let legs = ListArray::new(
        struct_item,
        OffsetBuffer::new(vec![0, 2, 2].into()),
        leg_struct,
        Some(NullBuffer::from(vec![true, false])),
    );

    let batch = RecordBatch::try_new(
        schema,
        vec![
            Arc::new(Int64Array::from(vec![Some(7), None])),
            Arc::new(Float64Array::from(vec![Some(3.5), None])),
            Arc::new(
                Decimal128Array::from(vec![Some(501_2500000000), None])
                    .with_precision_and_scale(38, 10)
                    .unwrap(),
            ),
            Arc::new(Date32Array::from(vec![Some(20_742), None])),
            Arc::new(
                TimestampMicrosecondArray::from(vec![Some(1_728_397_800_123_456), None])
                    .with_timezone("UTC"),
            ),
            Arc::new(StringArray::from(vec![Some("SPY"), None])),
            Arc::new(BooleanArray::from(vec![Some(true), None])),
            Arc::new(nums),
            Arc::new(legs),
        ],
    )
    .unwrap();
    encode_arrow(&batch)
}

/// [`sample_arrow`]'s rows as JSON.
fn sample_rows() -> Value {
    json!([
        {
            "i": 7,
            "f": 3.5,
            "d": "501.25",
            "dt": "2026-10-16",
            "ts": 1_728_397_800_123_456i64,
            "s": "SPY",
            "b": true,
            "nums": [1.5, 2.25],
            "legs": [{ "name": "a", "qty": 3 }, { "name": "b", "qty": null }]
        },
        {
            "i": null,
            "f": null,
            "d": null,
            "dt": null,
            "ts": null,
            "s": null,
            "b": null,
            "nums": null,
            "legs": null
        }
    ])
}

/// One row of `s`, a string of `len` bytes.
fn text_arrow(len: usize) -> Vec<u8> {
    use arrow::array::StringArray;
    use arrow::datatypes::{DataType, Field, Schema};
    use arrow::record_batch::RecordBatch;

    let schema = Arc::new(Schema::new(vec![Field::new("s", DataType::Utf8, false)]));
    let text = "x".repeat(len);
    let batch =
        RecordBatch::try_new(schema, vec![Arc::new(StringArray::from(vec![text]))]).unwrap();
    encode_arrow(&batch)
}

fn huge_arrow() -> Vec<u8> {
    use arrow::array::StringArray;
    use arrow::datatypes::{DataType, Field, Schema};
    use arrow::record_batch::RecordBatch;

    let schema = Arc::new(Schema::new(vec![Field::new("s", DataType::Utf8, false)]));
    let chunk = "x".repeat(1 << 20);
    let rows: Vec<&str> = vec![chunk.as_str(); 17];
    let batch = RecordBatch::try_new(schema, vec![Arc::new(StringArray::from(rows))]).unwrap();
    encode_arrow(&batch)
}

fn a_get_with_rows_decodes_arrow_and_refuses_json_and_oversized() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (get, calls) = get_of(|product, query| match (product, query) {
        ("quotes", "with_spot") => (200, ARROW.into(), sample_arrow(Some("501.25"))),
        ("quotes", "chains_spot") => (
            200,
            ARROW.into(),
            sample_arrow(Some(r#"{"equity:SPY":"501.25"}"#)),
        ),
        ("quotes", "no_spot") => (200, ARROW.into(), sample_arrow(None)),
        ("quotes", "json_reply") => (
            200,
            "application/json".into(),
            br#"{"items":["SPY"]}"#.to_vec(),
        ),
        ("quotes", "huge") => (200, ARROW.into(), huge_arrow()),
        _ => (404, "application/json".into(), b"{}".to_vec()),
    });
    let hosted = hosted_asker(plugins.path(), state.path(), get);
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([
                { "get": { "product": "quotes", "query": "with_spot", "rows": true } },
                { "get": { "product": "quotes", "query": "chains_spot", "rows": true } },
                { "get": { "product": "quotes", "query": "no_spot", "rows": true } },
                { "get": { "product": "quotes", "query": "json_reply", "rows": true } },
                { "get": { "product": "quotes", "query": "huge", "rows": true } },
                { "get": { "product": "quotes", "query": "no_spot", "rows": false } },
            ]),
        )
        .await;

        let expected_rows = sample_rows();

        // 0: with direct spot metadata
        let ok0 = &answers[0]["ok"];
        assert_eq!(ok0["rows"], expected_rows);
        assert_eq!(ok0["spot"], "501.25");
        assert!(ok0["knowable_utc"].as_i64().unwrap() >= 1_700_000_000);

        // 1: with chains-style single-symbol spot metadata
        let ok1 = &answers[1]["ok"];
        assert_eq!(ok1["rows"], expected_rows);
        assert_eq!(ok1["spot"], "501.25");

        // 2: without spot metadata -> no `spot` key
        let ok2 = &answers[2]["ok"];
        assert_eq!(ok2["rows"], expected_rows);
        assert!(ok2.get("spot").is_none());

        // 3: JSON reply refused 400 bad_ask naming the product and `rows`
        let r3 = &answers[3]["refusal"];
        assert_eq!(r3["status"], 400);
        assert_eq!(r3["error"], "bad_ask");
        let reason = r3["reason"].as_str().unwrap();
        assert!(
            reason.contains("quotes") && reason.contains("rows"),
            "{reason}"
        );

        // 4: over 16 MiB as one line -> 413 too_large
        assert_eq!(
            answers[4],
            refusal(
                413,
                "too_large",
                "the answer is over 16 MiB as one line: narrow the ask or page it with `limit`"
            )
        );

        // 5: rows: false returns the unchanged Arrow form
        let ok5 = &answers[5]["ok"];
        assert_eq!(ok5["status"], 200);
        assert_eq!(ok5["content_type"], ARROW);
        assert!(ok5["body_b64"].as_str().is_some_and(|s| !s.is_empty()));

        hosted.process().stop().await;
    });
    assert_eq!(calls.load(Ordering::Relaxed), 6);
    every_line_validates(&state.path().join("plugins/asker"));
}

fn an_ungranted_product_is_refused_naming_the_grant() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (get, calls) = get_of(|_, _| (200, ARROW.into(), Vec::new()));
    let hosted = hosted_asker(plugins.path(), state.path(), get);
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([
                get_ask("bars", "symbols=equity:AAPL&timeframe=1d"),
                get_ask("other.depth", ""),
                get_ask("asker.depth", ""),
                { "get": { "query": "" } },
            ]),
        )
        .await;
        let grant = |product: &str| {
            refusal(
                403,
                "not_granted",
                &format!(
                    "asker's manifest does not grant reads of `{product}`: add it to [grants] reads"
                ),
            )
        };
        assert_eq!(
            answers,
            [
                grant("bars"),
                grant("other.depth"),
                grant("asker.depth"),
                refusal(400, "bad_ask", "a get is {product, query}, two strings"),
            ]
        );
        hosted.process().stop().await;
    });
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "the get door is never called"
    );
}

fn a_ninth_ask_in_flight_is_dropped_unanswered() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "asker");
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let gate = held.clone();
        p.on_ask(move |_, body| -> Asked {
            let gate = gate.clone();
            Box::pin(async move {
                let _go = gate.acquire().await.unwrap();
                Ok(body)
            })
        });
        let asks: Vec<Value> = (0..9).map(|n| json!({ "get": { "n": n } })).collect();
        let call = tokio::spawn({
            let p = p.clone();
            let args = json!({ "asks": asks, "expect": 8 });
            async move { p.call("verb", verb(args)).await.unwrap() }
        });
        let log = state.path().join("plugins/asker/log");
        let dropped = "dropped ask 8: 8 asks unanswered or untaken";
        for _ in 0..250 {
            if std::fs::read_to_string(&log).is_ok_and(|t| t.contains(dropped)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        held.add_permits(8);
        let answers = call.await.unwrap()["answers"].clone();
        let want: Vec<Value> = (0..8).map(|n| json!({ "ok": { "n": n } })).collect();
        assert_eq!(answers, json!(want), "the ninth has no answer");
        let log = std::fs::read_to_string(&log).unwrap();
        assert!(log.contains(dropped), "{log}");
        held.add_permits(1);
        let again = asked(&p, json!([{ "get": { "n": 9 } }])).await;
        assert_eq!(
            again,
            [json!({ "ok": { "n": 9 } })],
            "a taken answer frees its place"
        );
        p.stop().await;
    });
}

/// A process that asks and never reads holds at most 8 answers in the
/// kernel, each 4 MiB, more than its stdin pipe takes; its asks past them
/// are dropped, and the ninth dropped in a row stops it.
fn a_process_that_never_reads_holds_at_most_8_answers() {
    let state = tempfile::tempdir().unwrap();
    let answered = Arc::new(AtomicUsize::new(0));
    block_on(async {
        let p = process(state.path(), "flood");
        let counted = answered.clone();
        p.on_ask(move |_, _| -> Asked {
            counted.fetch_add(1, Ordering::Relaxed);
            Box::pin(async { Ok(json!("x".repeat(4 << 20))) })
        });
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (
                502,
                "plugin_exited",
                "flood exited (sent 9 asks in a row past its 8 unanswered or untaken)"
            )
        );
    });
    assert_eq!(answered.load(Ordering::Relaxed), 8, "answers held");
}

fn an_ask_of_an_unknown_kind_is_refused() {
    let unknown = |kind: &str| {
        refusal(
            400,
            "unknown_ask",
            &format!("taji-plugin/1 has no `{kind}` ask"),
        )
    };
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    block_on(async {
        let p = process(state.path(), "asker");
        let answers = asked(
            &p,
            json!([
                { "bogus": {} },
                get_ask("quotes", ""),
                {},
                { "get": { "product": "quotes", "query": "" }, "x": 1 },
            ]),
        )
        .await;
        let kinds = |said: &str| {
            refusal(
                400,
                "unknown_ask",
                &format!("an ask names one kind; this one names {said}"),
            )
        };
        assert_eq!(
            answers,
            [
                unknown("bogus"),
                unknown("get"),
                kinds("none"),
                kinds("`get`, `x`")
            ],
            "no handler"
        );
        p.stop().await;
    });
    let (get, calls) = get_of(|_, _| (200, ARROW.into(), Vec::new()));
    let hosted = hosted_asker(plugins.path(), state.path(), get);
    block_on(async {
        let answers = asked(hosted.process(), json!([{ "bogus": {} }])).await;
        assert_eq!(answers, [unknown("bogus")], "a kind the host has no ask of");
        hosted.process().stop().await;
    });
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

fn an_ask_is_answered_while_a_call_to_the_process_is_in_flight() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "asker");
        let inner = Mutex::new(Some(p.clone()));
        // A read inside a read: the ask calls back into the process whose
        // call is waiting on it.
        p.on_ask(move |_, body| -> Asked {
            let inner = inner.lock().unwrap().clone().unwrap();
            Box::pin(async move { inner.call("verb", verb(body)).await })
        });
        let answers = asked(&p, json!([get_ask("quotes", "")])).await;
        assert_eq!(
            answers,
            [json!({ "ok": { "echo": { "product": "quotes", "query": "" } } })]
        );
        p.stop().await;
    });
}

fn an_answer_over_the_line_cap_is_too_large() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = Process::new(spec(state.path(), "asker", Duration::from_secs(10)), &DEV);
        p.on_ask(|_, body| -> Asked {
            Box::pin(async move {
                Ok(match body["size"].as_u64() {
                    Some(size) => json!("x".repeat(usize::try_from(size).unwrap())),
                    None => json!("small"),
                })
            })
        });
        let answers = asked(
            &p,
            json!([{ "get": { "size": taji_plugin::MAX_LINE } }, { "get": {} }]),
        )
        .await;
        assert_eq!(
            answers,
            [
                refusal(
                    413,
                    "too_large",
                    "the answer is over 16 MiB as one line: narrow the ask or page it with `limit`"
                ),
                json!({ "ok": "small" }),
            ]
        );
        p.stop().await;
    });
}

const KEYED: &str = r#"
id = "keyed"
name = "Keyed"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "keyed"]
call_timeout_s = 2

[[sources]]
id = "keyed"
reads = [{ class = "index", product = "keyed.levels", span = "history" }]

[[products]]
name = "levels"
description = "A toy ladder."
columns = [{ name = "ts_utc", type = "int" }]

[sign_in]
kind = "key"
hosts = ["127.0.0.1:9"]
"#;

/// Made-up keys, each ending in the label the `keyed` child answers `check` by.
const OKAY: &str = "made-up-key-7f3a-okay";
const OKAY_TOO: &str = "made-up-key-91c2-okay";
const NOPE: &str = "made-up-key-0b4d-nope";
const DOWN: &str = "made-up-key-55e1-down";

/// A kernel's side holding one login, and a gate for reads; each lapse's
/// sentence kept.
#[derive(Default)]
struct Keyring {
    held: Mutex<Option<Login>>,
    lapsed: Mutex<Vec<String>>,
}

impl Host for Keyring {
    fn gate(&self, _: &str) -> Result<Arc<SourceGate>, VendorError> {
        Ok(Arc::new(SourceGate::new(2)))
    }
    fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
        None
    }
    fn seat_grants(&self, _: &str, _: Plan) {}
    fn forget_grants(&self, _: &str) {}
    fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
        None
    }
    fn lapse(&self, _: &str, why: &str) {
        self.lapsed.lock().unwrap().push(why.into());
    }
    fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
    fn login(&self, _: &str, env: Option<Env>) -> Option<Login> {
        env.is_none()
            .then(|| self.held.lock().unwrap().clone())
            .flatten()
    }
}

/// A plugin that signs in, discovered on a fresh state, its source built as
/// a hub builds it.
struct SignsIn {
    id: &'static str,
    hosted: Hosted,
    source: Arc<dyn Source>,
    cx: Cx,
    ring: Arc<Keyring>,
    /// Its `<state dir>/plugins/<id>`.
    home: PathBuf,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// The `keyed` plugin, inside a runtime: the source's `Cx` is on the current one.
fn keyed() -> SignsIn {
    signs_in("keyed", KEYED)
}

/// Plugin `id` of `manifest`, as [`keyed`].
fn signs_in(id: &'static str, manifest: &str) -> SignsIn {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), id, manifest);
    let mut found =
        taji_host::discover(plugins.path(), state.path(), &NO_PYTHON, || DEV, starting());
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let mut b = Build::new(Post::new(|_| {}));
    hosted.build(&mut b);
    let source = (b.sources[0])();
    let ring = Arc::new(Keyring::default());
    let host: Weak<dyn Host> = Arc::downgrade(&(ring.clone() as Arc<dyn Host>));
    SignsIn {
        id,
        hosted,
        source,
        cx: Cx::hub(host, tokio::runtime::Handle::current(), id),
        ring,
        home: state.path().join("plugins").join(id),
        _dirs: (plugins, state),
    }
}

/// A data-key login of the `keyed` plugin, in a table of its own.
fn key(value: &str) -> Login {
    fixed("keyed", &["key"], &[("key", value)]).1
}

impl SignsIn {
    fn hold(&self, login: Option<&Login>) {
        *self.ring.held.lock().unwrap() = login.cloned();
    }

    /// Each hello answer the child read, in order.
    fn hellos(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.home.join("data/lines")).unwrap_or_default();
        text.lines()
            .filter_map(|row| {
                let row: Value = serde_json::from_str(row).unwrap();
                let line: Value = serde_json::from_str(row["line"].as_str()?).ok()?;
                (row["dir"] == "in" && line.get("hello").is_some()).then_some(line)
            })
            .collect()
    }

    /// Its process's pid, starting it when idle.
    async fn pid(&self) -> Value {
        let p = self.hosted.process();
        p.call("verb", verb(json!({}))).await.unwrap()["pid"].clone()
    }

    fn read(&self) -> impl Future<Output = Result<Value, VendorError>> {
        let ask = Unit {
            product: DataProduct::of_wire(&format!("{}.levels", self.id)).unwrap(),
            class: InstrumentClass::Index,
            asked: Some(parse_item("index:$TOY").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: std::collections::BTreeMap::new(),
            refresh: false,
        };
        let (source, cx) = (self.source.clone(), self.cx.clone());
        async move { source.read(&cx, &ask).await }
    }
}

/// The hello's `login` as `login` greets: its id, its label and its key's marker.
fn greeting(login: &Login) -> Value {
    json!({ "id": login.id().to_string(), "label": login.label(),
        "secrets": { "key": login.secret("key").to_string() } })
}

fn the_hello_carries_the_admitted_markers_and_no_value() {
    block_on(async {
        let k = keyed();
        let login = key(OKAY);
        k.hold(Some(&login));
        assert!(k.source.seat(&k.cx).is_some());
        assert_eq!(k.source.hosts(), ["127.0.0.1:9"]);
        k.pid().await;
        assert_eq!(
            k.hellos(),
            [json!({ "hello": "taji-plugin/1",
            "taji": taji_plugin::API, "login": greeting(&login) })]
        );
        assert_eq!(k.read().await.unwrap(), json!({ "rows": [] }));
        k.hosted.process().stop().await;
        every_line_validates(&k.home);
        for file in ["data/lines", "log"] {
            let text = std::fs::read_to_string(k.home.join(file)).unwrap();
            assert!(!text.contains(OKAY), "{file} holds the key");
        }
    });
}

fn a_changed_login_recycles_and_greets_again() {
    block_on(async {
        let k = keyed();
        let (a, b) = (key(OKAY), key(OKAY_TOO));
        k.hold(Some(&a));
        assert!(!k.source.seat(&k.cx).unwrap().kept, "a first login");
        let first = k.pid().await;
        assert!(k.source.seat(&k.cx).unwrap().kept, "the same login");
        assert_eq!(k.pid().await, first, "kept running");
        k.hold(Some(&b));
        assert!(!k.source.seat(&k.cx).unwrap().kept);
        settle("the recycle", || !k.hosted.process().up()).await;
        let second = k.pid().await;
        assert_ne!(second, first);
        k.hold(None);
        assert!(k.source.seat(&k.cx).is_none());
        settle("the recycle", || !k.hosted.process().up()).await;
        assert!(matches!(
            k.read().await,
            Err(VendorError::NoStoredCredentials)
        ));
        k.pid().await;
        let logins: Vec<Value> = k.hellos().iter().map(|h| h["login"].clone()).collect();
        assert_eq!(logins, [greeting(&a), greeting(&b), Value::Null]);
        k.hosted.process().stop().await;
    });
}

fn recycle_is_not_a_crash() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "hang");
        for _ in 0..6 {
            let hung = tokio::spawn({
                let p = p.clone();
                async move { p.call("verb", verb(json!({}))).await }
            });
            settle("the run", || p.up()).await;
            p.recycle().await;
            let r = hung.await.unwrap().unwrap_err();
            assert_eq!((r.status, r.error.as_str()), (502, "plugin_exited"));
            assert!(!p.up());
            assert_eq!(p.status(), Ok(()));
        }
        let hung = tokio::spawn({
            let p = p.clone();
            async move { p.call("verb", verb(json!({}))).await }
        });
        settle("the run", || p.up()).await;
        let exited = p.call("verb", verb(json!({ "exit": true }))).await;
        assert_eq!(exited.unwrap_err().error, "plugin_exited");
        assert_eq!(hung.await.unwrap().unwrap_err().error, "plugin_exited");
        assert_eq!(
            p.status(),
            Ok(()),
            "an exit after six recycles is its first"
        );
        p.stop().await;
        let e = process(state.path(), "echo");
        let later = e.recycle();
        let pid = e.call("verb", verb(json!({}))).await.unwrap()["pid"].clone();
        later.await;
        assert!(e.up(), "a recycle asked before a run keeps it");
        assert_eq!(e.call("verb", verb(json!({}))).await.unwrap()["pid"], pid);
        e.recycle().await;
        assert_ne!(e.call("verb", verb(json!({}))).await.unwrap()["pid"], pid);
        e.stop().await;
    });
}

fn an_unlinked_source_calls_nothing() {
    block_on(async {
        let k = keyed();
        assert!(k.source.seat(&k.cx).is_none());
        assert!(matches!(
            k.read().await,
            Err(VendorError::NoStoredCredentials)
        ));
        let (tx, _rx) = tick_channel(4);
        let opened = k.source.open_ticks(&k.cx, &quotes_of("index:$TOY"), tx);
        assert!(matches!(opened, Err(VendorError::NoStoredCredentials)));
        assert!(!k.hosted.process().up());
        assert!(k.hellos().is_empty(), "no process started");
        assert!(!k.source.expired());
    });
}

fn check_maps_ok_refused_and_unreachable() {
    block_on(async {
        let k = keyed();
        let seated = key(OKAY);
        k.hold(Some(&seated));
        k.source.seat(&k.cx).unwrap();
        let mut greeted = Vec::new();
        for (value, verdict) in [
            (
                NOPE,
                KeyVerdict::Refused("the vendor refused the key".into()),
            ),
            (DOWN, KeyVerdict::Unreachable),
            (OKAY_TOO, KeyVerdict::Accepted),
        ] {
            let login = key(value);
            let (said, plan) = k.source.check(&login).await.unwrap();
            assert_eq!((said, plan), (verdict.clone(), None), "{value}");
            k.pid().await;
            greeted.push(greeting(&login));
            if verdict != KeyVerdict::Accepted {
                greeted.push(greeting(&seated));
            }
        }
        let logins: Vec<Value> = k.hellos().iter().map(|h| h["login"].clone()).collect();
        assert_eq!(logins, greeted, "a refused or unreached login is put back");
        k.hosted.process().stop().await;
    });
}

/// The `signer` plugin: an OAuth sign-in whose token url is `vendor`'s.
fn signer(vendor: &MockServer) -> SignsIn {
    let at = format!("127.0.0.1:{}", vendor.address().port());
    let manifest = format!(
        r#"
id = "signer"
name = "Signer"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "signer", "{at}"]
call_timeout_s = 5

[[sources]]
id = "signer"
reads = [{{ class = "index", product = "signer.levels", span = "history" }}]

[[products]]
name = "levels"
description = "A toy ladder."
columns = [{{ name = "ts_utc", type = "int" }}]

[sign_in]
kind = "oauth"
hosts = ["{at}"]
authorize = "https://{at}/authorize"
token = "http://{at}/token"
callback = "http://localhost:8765/cb"
client_auth = "form"
seal = [{{ url = "http://{at}/token", fields = ["/access_token", "/refresh_token"] }}]
"#
    );
    signs_in("signer", &manifest)
}

/// Made-up sign-in values, which no line, log or answer the process sees may hold.
const CLIENT: &str = "made-up-client-3c8e";
const SECRET: &str = "made-up-secret-d41f";
const REFRESH: &str = "made-up-refresh-one-72b0";
const REFRESH_TWO: &str = "made-up-refresh-two-11aa";
const ACCESS: &str = "made-up-access-e9d5";

/// A sign-in of the `signer` plugin with `refresh`, in a table of its own.
fn signed_in(refresh: &str) -> Login {
    fixed(
        "signer",
        &["client_id", "refresh_token"],
        &[
            ("client_id", CLIENT),
            ("client_secret", SECRET),
            ("refresh_token", refresh),
        ],
    )
    .1
}

/// A token url answering `status` with `body` to its first `times` refreshes.
async fn token(vendor: &MockServer, status: u16, body: Value, times: u64) {
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .up_to_n_times(times)
        .mount(vendor)
        .await;
}

fn rotated() -> Value {
    json!({ "access_token": ACCESS, "refresh_token": REFRESH_TWO, "expires_in": 1800 })
}

impl SignsIn {
    /// Each refresh answer the child read, `{head, body}`.
    fn refreshes(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.home.join("data/refreshes")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// No line it read or wrote, no log line and no answer it was relayed
    /// holds a sign-in value.
    fn holds_no_value(&self) {
        for file in ["data/lines", "data/refreshes", "log"] {
            let text = std::fs::read_to_string(self.home.join(file)).unwrap_or_default();
            for value in [CLIENT, SECRET, REFRESH, REFRESH_TWO, ACCESS] {
                assert!(!text.contains(value), "{file} holds {value}");
            }
        }
    }
}

/// The hello's `login` as a sign-in greets: the three admitted fields' markers.
fn signed_greeting(login: &Login) -> Value {
    json!({ "id": login.id().to_string(), "label": login.label(), "secrets": {
        "client_id": login.secret("client_id").to_string(),
        "client_secret": login.secret("client_secret").to_string(),
        "refresh_token": login.secret("refresh_token").to_string(),
    } })
}

fn the_hello_never_carries_access_token() {
    block_on(async {
        let vendor = MockServer::start().await;
        token(&vendor, 200, rotated(), u64::MAX).await;
        let s = signer(&vendor);
        let login = signed_in(REFRESH);
        s.hold(Some(&login));
        s.source.seat(&s.cx).unwrap();
        assert_eq!(s.read().await.unwrap(), json!({ "rows": [] }));
        let sealed: Value =
            serde_json::from_str(s.refreshes()[0]["body"].as_str().unwrap()).unwrap();
        assert_eq!(
            sealed["access_token"],
            login.secret("access_token").to_string(),
            "the refresh is answered the access token's marker"
        );
        s.hosted.process().recycle().await;
        s.pid().await;
        let logins: Vec<Value> = s.hellos().iter().map(|h| h["login"].clone()).collect();
        assert_eq!(
            logins,
            [signed_greeting(&login), signed_greeting(&login)],
            "greeted again after a seal, still without it"
        );
        s.hosted.process().stop().await;
        every_line_validates(&s.home);
        s.holds_no_value();
    });
}

/// A sign-in refused at its refresh, as [`a_refused_refresh_forgets_lapses_and_recycles`]
/// leaves it: the `signer` plugin holding `login`, each forget counted.
async fn refused(vendor: &MockServer, login: &Login) -> (SignsIn, Arc<AtomicUsize>) {
    let s = signer(vendor);
    let forgot = Arc::new(AtomicUsize::new(0));
    s.hosted.forget_with({
        let forgot = forgot.clone();
        move || {
            forgot.fetch_add(1, Ordering::SeqCst);
        }
    });
    s.hold(Some(login));
    assert!(s.source.seat(&s.cx).is_some());
    let pid = s.pid().await;
    assert!(s.read().await.is_err(), "the refresh was refused");
    settle("the recycle", || !s.hosted.process().up()).await;
    assert_ne!(s.pid().await, pid);
    (s, forgot)
}

fn a_refused_refresh_forgets_lapses_and_recycles() {
    block_on(async {
        let vendor = MockServer::start().await;
        token(&vendor, 400, json!({ "error": "invalid_grant" }), u64::MAX).await;
        let login = signed_in(REFRESH);
        let (s, forgot) = refused(&vendor, &login).await;
        assert_eq!(forgot.load(Ordering::SeqCst), 1, "forgotten once");
        assert_eq!(
            *s.ring.lapsed.lock().unwrap(),
            ["127.0.0.1 refused to refresh the sign-in (HTTP 400): sign in again"]
        );
        assert!(s.source.expired());
        assert!(
            s.source.seat(&s.cx).is_none(),
            "the same login admitted again stays refused"
        );
        assert!(matches!(
            s.read().await,
            Err(VendorError::NoStoredCredentials)
        ));
        let logins: Vec<Value> = s.hellos().iter().map(|h| h["login"].clone()).collect();
        assert_eq!(logins, [signed_greeting(&login), Value::Null]);
        assert_eq!(vendor.received_requests().await.unwrap().len(), 1);
        s.hosted.process().stop().await;
        s.holds_no_value();
    });
}

fn a_new_sign_in_clears_it() {
    block_on(async {
        let vendor = MockServer::start().await;
        token(&vendor, 400, json!({ "error": "invalid_grant" }), 1).await;
        token(&vendor, 200, rotated(), u64::MAX).await;
        let spent = signed_in(REFRESH);
        let (s, _) = refused(&vendor, &spent).await;
        assert!(s.source.expired());
        let new = signed_in("made-up-refresh-new-5a17");
        s.hold(Some(&new));
        assert!(!s.source.seat(&s.cx).unwrap().kept);
        settle("the recycle", || !s.hosted.process().up()).await;
        assert!(!s.source.expired());
        assert_eq!(s.read().await.unwrap(), json!({ "rows": [] }));
        let logins: Vec<Value> = s.hellos().iter().map(|h| h["login"].clone()).collect();
        assert_eq!(logins.last(), Some(&signed_greeting(&new)));
        s.hold(Some(&spent));
        assert!(
            s.source.seat(&s.cx).is_some(),
            "the new sign-in left no login refused"
        );
        s.hosted.process().stop().await;
        s.holds_no_value();
    });
}

const BARS: &str = r#"
id = "feed"
name = "Feed"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "bars"]
call_timeout_s = 2

[[sources]]
id = "feed"
reads = [{ class = "crypto", product = "bars", span = "history" }]
bars = { timeframes = ["1m"] }
"#;

fn a_bars_read_is_a_read_call() {
    block_on(async {
        let f = sourced("feed", BARS);
        let history = f
            .source
            .seat(&f.cx)
            .unwrap()
            .history
            .expect("the seat files history");
        // Each `read` line the child was sent.
        let reads = || -> Vec<Value> {
            let text = std::fs::read_to_string(f.home.join("lines")).unwrap_or_default();
            text.lines()
                .filter_map(|row| {
                    let row: Value = serde_json::from_str(row).unwrap();
                    let line: Value = serde_json::from_str(row["line"].as_str()?).ok()?;
                    (row["dir"] == "in")
                        .then(|| line.get("read").cloned())
                        .flatten()
                })
                .collect()
        };
        let (from, to) = (1_704_153_600, 1_704_153_600 + 600);
        let ask = |item: &Subject, tf| {
            history.get_bars_session(item, tf, from, to, Adjustment::Raw, EquitySession::Regular)
        };

        let toy = parse_item("crypto:TOY/USD").unwrap();
        let bars = ask(&toy, Timeframe::OneMinute).await.unwrap();
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            [from, from + 60, from + 120]
        );
        assert_eq!(bars[0].high.to_string(), "101.00");
        assert_eq!(
            reads(),
            [
                json!({ "source": "feed", "product": "bars", "class": "crypto",
                "asked": "TOY/USD", "from": from, "to": to, "limit": null,
                "words": { "timeframe": "1m", "session": "regular", "adjustment": "raw" } })
            ]
        );

        let nope = parse_item("crypto:NOPE/USD").unwrap();
        let e = ask(&nope, Timeframe::OneMinute).await.unwrap_err();
        assert!(
            matches!(f.source.error(&nope, e), VendorError::NotListed { symbol, .. } if symbol == nope.key())
        );

        assert_eq!(reads().len(), 2);
        let e = ask(&toy, Timeframe::Daily).await.unwrap_err();
        assert!(
            matches!(&e, BrokerageError::Unsupported(why) if why == "feed reads 1m bars"),
            "{e:?}"
        );
        assert_eq!(reads().len(), 2, "an undeclared timeframe sends no line");

        let out = parse_item("crypto:OUT/USD").unwrap();
        let e = ask(&out, Timeframe::OneMinute).await.unwrap_err();
        assert!(
            matches!(&e, BrokerageError::Provider(why) if *why == format!("feed: row 0: outside [{from}, {to})")),
            "{e:?}"
        );

        f.hosted.process().stop().await;
        every_line_validates(f.home.parent().unwrap());
    });
}

/// The next bar, within 10 s.
async fn bar(rx: &mut broadcast::Receiver<BarEvent>) -> BarSnapshot {
    match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
        Ok(Ok(BarEvent::Live(snapshot))) => snapshot,
        other => panic!("not a live bar: {other:?}"),
    }
}

/// Within 10 s, `rx` closed, past any bar still held.
async fn closed(rx: &mut broadcast::Receiver<BarEvent>) {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
            Ok(Err(broadcast::error::RecvError::Closed)) => return,
            Ok(_) => {}
            Err(_) => panic!("still open after 10 s"),
        }
    }
}

const BARS_LIVE: &str = r#"
id = "bars"
name = "Bars"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "bars"]
call_timeout_s = 2

[[sources]]
id = "bars"
reads = [{ class = "crypto", product = "bars", span = "live", delay_s = 0 }]
bars = { timeframes = ["1m"] }
"#;

fn a_bars_sub_streams_and_is_resent_after_a_restart() {
    block_on(async {
        let f = sourced("bars", BARS_LIVE);
        let seated = f.source.seat(&f.cx).unwrap();
        assert!(seated.history.is_none(), "a live-only row files no history");
        let live = seated.live.expect("the seat files live");
        let p = f.hosted.process();
        let home = f.home.clone();
        // Each `subscribe`'s subs, as the child read them; a line it is
        // still writing is not yet one.
        let subs = || -> Vec<Value> {
            (std::fs::read_to_string(home.join("subs")).unwrap_or_default())
                .split_inclusive('\n')
                .filter(|line| line.ends_with('\n'))
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        };
        let toy = parse_item("crypto:TOY/USD").unwrap();
        let mut status = live.stream_status_rx(&toy).unwrap();
        let mut rx = live
            .subscribe_bars(&toy, Timeframe::OneMinute, None)
            .await
            .unwrap();
        let mut again = live
            .subscribe_bars(&toy, Timeframe::OneMinute, None)
            .await
            .unwrap();
        let three = [(BARS_AT, true), (BARS_AT + 60, false), (BARS_AT + 60, true)];
        for rx in [&mut rx, &mut again] {
            for (time, is_closed) in three {
                let b = bar(rx).await;
                assert_eq!(
                    (b.symbol.as_str(), b.timeframe, b.bar.time, b.is_closed),
                    ("TOY/USD", Timeframe::OneMinute, time, is_closed)
                );
            }
        }
        assert_eq!(
            subs(),
            [
                json!([{ "sub": 1, "source": "bars", "product": "bars", "class": "crypto",
                "asked": "TOY/USD", "words": { "timeframe": "1m" } }])
            ],
            "a second open is another receiver of the one sub"
        );

        p.call("verb", verb(json!({ "exit": true })))
            .await
            .unwrap_err();
        for said in [StreamStatus::Reconnecting, StreamStatus::Connected] {
            let heard = tokio::time::timeout(Duration::from_secs(10), status.recv()).await;
            assert_eq!(heard.unwrap().unwrap(), said);
        }
        for rx in [&mut rx, &mut again] {
            for (time, is_closed) in three {
                let b = bar(rx).await;
                assert_eq!((b.bar.time, b.is_closed), (time, is_closed));
            }
        }
        let sent = subs();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[0], sent[1], "the set resent unchanged, its words kept");

        // A sub whose receiver is dropped is closed by its next push: after
        // another restart the child pushes it, and the set is sent without it.
        let gone = parse_item("crypto:GONE/USD").unwrap();
        let mut dropped = live
            .subscribe_bars(&gone, Timeframe::OneMinute, None)
            .await
            .unwrap();
        bar(&mut dropped).await;
        drop(dropped);
        p.call("verb", verb(json!({ "exit": true })))
            .await
            .unwrap_err();
        let kept = json!([{ "sub": 1, "source": "bars", "product": "bars", "class": "crypto",
            "asked": "TOY/USD", "words": { "timeframe": "1m" } }]);
        settle("the set sent without the dropped sub", || {
            subs().last() == Some(&kept)
        })
        .await;

        live.unsubscribe(&toy, Timeframe::OneMinute).await.unwrap();
        closed(&mut rx).await;
        closed(&mut again).await;
        settle("the empty set sent", || subs().last() == Some(&json!([]))).await;
        assert_eq!(live.ended(&toy), None, "a close is no end");

        let end = parse_item("crypto:END/USD").unwrap();
        closed(
            &mut live
                .subscribe_bars(&end, Timeframe::OneMinute, None)
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            live.ended(&end).as_deref(),
            Some("404: the child lists no END/USD")
        );
        let off = parse_item("crypto:OFF/USD").unwrap();
        closed(
            &mut live
                .subscribe_bars(&off, Timeframe::OneMinute, None)
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            live.ended(&off),
            Some(format!(
                "bars pushed a bars row off its schema: row 0: ts_utc {} is off the 1m grid",
                BARS_AT + 1
            ))
        );

        p.stop().await;
        every_line_validates(home.parent().unwrap());
    });
}

const QUOTES_NOW: &str = r#"
id = "quotes"
name = "Quotes"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "quotes"]
call_timeout_s = 2

[[sources]]
id = "quotes"
reads = [{ class = "crypto", product = "quotes", span = "now" }]
"#;

fn a_quote_at_now_is_one_read() {
    block_on(async {
        let s = signs_in("quotes", QUOTES_NOW);
        let words = std::collections::BTreeMap::from([("fields".to_string(), "all".to_string())]);
        let quote = |item: &str| {
            let (source, cx, words) = (s.source.clone(), s.cx.clone(), words.clone());
            let item = parse_item(item).unwrap();
            async move { source.quote(&cx, &item, &words, 77).await }
        };

        let (q, t) = quote("crypto:TOY/USD").await.unwrap();
        let (q, t) = (q.unwrap(), t.unwrap());
        assert_eq!(
            (q.symbol.as_str(), q.class, q.ts_init, q.delayed),
            ("TOY/USD", InstrumentClass::Crypto, 77, Some(true))
        );
        assert_eq!(
            (
                q.bid_price.unwrap().to_string(),
                q.ask_price.unwrap().to_string()
            ),
            ("99.95".to_string(), "100.05".to_string())
        );
        assert_eq!(
            (t.price.to_string(), t.delayed),
            ("100.00".into(), Some(false))
        );
        let read = json!({ "source": "quotes", "product": "quotes", "class": "crypto",
            "asked": "TOY/USD", "from": null, "to": null, "limit": null,
            "words": { "fields": "all" } });
        let sent: Vec<Value> = (std::fs::read_to_string(s.home.join("data/lines")).unwrap())
            .lines()
            .filter_map(|row| {
                let row: Value = serde_json::from_str(row).unwrap();
                let line: Value = serde_json::from_str(row["line"].as_str()?).ok()?;
                (row["dir"] == "in")
                    .then(|| line.get("read").cloned())
                    .flatten()
            })
            .collect();
        assert_eq!(sent, [read], "one quote is one read call");

        let (q, t) = quote("crypto:TRADE/USD").await.unwrap();
        assert!(q.is_none() && t.is_some(), "a trade alone is a pair");

        let none = quote("crypto:NONE/USD").await;
        assert!(
            matches!(&none, Err(VendorError::NotListed { symbol, .. }) if symbol == "NONE/USD"),
            "no row is not a (None, None) pair: {none:?}"
        );
        let nope = quote("crypto:NOPE/USD").await;
        assert!(
            matches!(&nope, Err(VendorError::NotListed { symbol, .. }) if symbol == "NOPE/USD"),
            "{nope:?}"
        );
        let two = quote("crypto:TWO/USD").await;
        assert!(
            matches!(&two, Err(VendorError::Vendor(why)) if why == "quotes: row 1: a second quote row"),
            "{two:?}"
        );

        s.hosted.process().stop().await;
        every_line_validates(&s.home);
    });
}

fn a_clean_start_creates_the_log_with_its_pid() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "echo");
        let ok = p.call("verb", verb(json!({}))).await.unwrap();
        let pid = ok["pid"].as_u64().unwrap();
        let log = std::fs::read_to_string(state.path().join("plugins/echo/log")).unwrap();
        assert!(
            log.lines()
                .any(|line| line.contains(&format!("started pid {pid}"))),
            "{log}"
        );
        p.stop().await;
    });
}

fn a_404_refusal_logs_its_status_error_and_reason() {
    block_on(async {
        let s = signs_in("quotes", QUOTES_NOW);
        let item = parse_item("crypto:NOPE/USD").unwrap();
        let err = s
            .source
            .quote(&s.cx, &item, &std::collections::BTreeMap::new(), 77)
            .await
            .unwrap_err();
        assert!(
            matches!(err, VendorError::NotListed { ref symbol, .. } if symbol == "NOPE/USD"),
            "{err:?}"
        );
        s.hosted.process().stop().await;
        let log = std::fs::read_to_string(s.home.join("log")).unwrap();
        assert!(
            log.lines().any(|line| {
                line.contains("404")
                    && line.contains("not_listed")
                    && line.contains("the child lists no NOPE/USD")
            }),
            "{log}"
        );
    });
}

const BOOK: &str = r#"
id = "book"
name = "Book"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "depth"]
call_timeout_s = 2

[[sources]]
id = "book"
reads = [
  { class = "crypto", product = "depth", span = "now" },
  { class = "crypto", product = "depth", span = "live", delay_s = 0 },
]
"#;

fn a_book_is_read_and_streamed_whole() {
    block_on(async {
        let f = signs_in("book", BOOK);
        let read = |item: &str| {
            let unit = Unit {
                product: DataProduct::Depth,
                class: InstrumentClass::Crypto,
                asked: Some(parse_item(item).unwrap()),
                from: None,
                to: None,
                limit: None,
                words: Default::default(),
                refresh: false,
            };
            let (source, cx) = (f.source.clone(), f.cx.clone());
            async move { source.read(&cx, &unit).await }
        };

        let raw = read("crypto:TOY/USD").await.unwrap();
        let Rows::Depth(held) = (f.source.facts().rows)(DataProduct::Depth, &raw, 5) else {
            panic!("not depth rows");
        };
        let row = |side: &str, level, price: &str, size: Option<&str>| reference::depth::Row {
            symbol: "TOY/USD".into(),
            ts_event: 5_000_000_000,
            ts_init: 5_000_000_000,
            side: Some(side.into()),
            level,
            price: Some(price.parse().unwrap()),
            size: size.map(|s| s.parse().unwrap()),
            ..Default::default()
        };
        let want = vec![
            reference::depth::Row {
                ts_event: 1_700_000_000_000_000_000,
                count: Some(3),
                ..row("bid", 0, "99.95", Some("10"))
            },
            row("bid", 1, "99.90", Some("20")),
            row("ask", 0, "100.05", Some("11")),
            row("ask", 1, "100.10", None),
        ];
        assert_eq!(
            held, want,
            "the asked symbol, seen in ns, the row's stamp or seen"
        );

        let own = read("crypto:SYM/USD").await;
        assert!(
            matches!(&own, Err(VendorError::Vendor(why)) if why == "book: row 0: unknown field `symbol`"),
            "{own:?}"
        );

        let open = |item: &str| {
            let (tx, rx) = tick_channel(16);
            let ask = TickAsk {
                product: DataProduct::Depth,
                class: InstrumentClass::Crypto,
                asked: parse_item(item).unwrap(),
                ..quotes_of("index:$TOY")
            };
            let task = f.source.open_ticks(&f.cx, &ask, tx).unwrap();
            (rx, task)
        };
        let (mut toy, _toy) = open("crypto:TOY/USD");
        for _ in 0..2 {
            let TickEvent::Batch(batch) = heard(&mut toy).await else {
                panic!("not a batch");
            };
            assert_eq!(batch.schema(), reference::depth::schema());
            assert_eq!(batch.num_rows(), 4, "one push is one whole book");
        }
        let (mut bad, _bad) = open("crypto:BAD/USD");
        assert_eq!(
            heard(&mut bad).await,
            TickEvent::Lapsed(
                "book pushed a depth row off its schema: row 1: a size is never negative: -1"
                    .into()
            )
        );

        f.hosted.process().stop().await;
        every_line_validates(&f.home);
    });
}

const CHAIN: &str = r#"
id = "chain"
name = "Chain"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "chain"]
call_timeout_s = 2

[[sources]]
id = "chain"
reads = [{ class = "option", product = "chains", span = "history" }]
"#;

fn a_chain_is_the_hubs_chain() {
    block_on(async {
        let f = signs_in("chain", CHAIN);
        let read = |item: &str, strikes: &str| {
            let unit = Unit {
                product: DataProduct::Chains,
                class: InstrumentClass::Option,
                asked: Some(parse_item(item).unwrap()),
                from: None,
                to: None,
                limit: None,
                words: [
                    ("expiry_from", "2020-01-01"),
                    ("expiry_to", "2099-12-31"),
                    ("strikes", strikes),
                ]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
                refresh: false,
            };
            let (source, cx) = (f.source.clone(), f.cx.clone());
            async move { source.read(&cx, &unit).await }
        };

        let raw = read("equity:TOY", "all").await.unwrap();
        let chain: Chain = serde_json::from_value(raw).unwrap();
        assert_eq!(
            (chain.underlying.as_str(), chain.spot, chain.rows.len()),
            ("TOY", Some("101.00".parse().unwrap()), 12)
        );
        let expiries: Vec<String> = chain
            .expiries
            .iter()
            .map(|e| e.expiry.to_string())
            .collect();
        assert_eq!(expiries, ["2030-01-19", "2030-02-15"]);
        for row in &chain.rows {
            let (bid, ask): (Decimal, Decimal) = match row.right {
                OptionRight::Call => ("5.10".parse().unwrap(), "5.30".parse().unwrap()),
                OptionRight::Put => ("3.10".parse().unwrap(), "3.50".parse().unwrap()),
            };
            assert_eq!(
                (row.bid, row.ask, row.mid),
                (Some(bid), Some(ask), Some((bid + ask) / Decimal::TWO)),
                "{}",
                row.contract
            );
        }

        let raw = read("equity:TOY", "1").await.unwrap();
        let near: Chain = serde_json::from_value(raw).unwrap();
        assert!(
            near.rows.len() == 4 && near.rows.iter().all(|r| r.strike == Decimal::from(100)),
            "strikes=1 keeps the strike nearest the spot: {:?}",
            near.rows.iter().map(|r| &r.contract).collect::<Vec<_>>()
        );

        let bad = read("equity:BAD", "all").await;
        assert!(
            matches!(&bad, Err(VendorError::Vendor(why)) if why == "chain: row 0: TOY300119C00090000 is no option of BAD"),
            "{bad:?}"
        );
        let index = read("index:$TOY", "all").await;
        assert!(
            (index.as_ref()).is_ok_and(|raw| raw["rows"].as_array().is_some_and(|r| r.len() == 12)),
            "an index's contracts list under its bare root: {index:?}"
        );

        f.hosted.process().stop().await;
        every_line_validates(&f.home);
    });
}

const EARNINGS: &str = r#"
id = "earnings"
name = "Earnings"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "earnings"]
call_timeout_s = 2

[[sources]]
id = "earnings"
reads = [{ class = "equity", product = "earnings", span = "history" }]
"#;

fn an_earnings_read_is_the_hubs_rows() {
    block_on(async {
        let f = signs_in("earnings", EARNINGS);
        let unit = Unit {
            product: DataProduct::Earnings,
            class: InstrumentClass::Equity,
            asked: Some(parse_item("equity:TOY").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        let raw = f.source.read(&f.cx, &unit).await.unwrap();
        assert_eq!(raw["rows"], earnings_rows(0)["ok"]["rows"]);
        let Rows::Earnings(held) = (f.source.facts().rows)(DataProduct::Earnings, &raw, 0) else {
            panic!("not earnings rows");
        };
        let dates: Vec<String> = held
            .iter()
            .map(|r| r.report_date.unwrap().to_string())
            .collect();
        assert_eq!(dates, ["2024-01-25", "2024-04-25"]);

        f.hosted.process().stop().await;
        every_line_validates(&f.home);
    });
}

const HOSTILE: &str = r#"
id = "hostile"
name = "Hostile"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "hostile"]
call_timeout_s = 2

[[sources]]
id = "hostile"
reads = [
  { class = "crypto", product = "bars", span = "history" },
  { class = "crypto", product = "quotes", span = "now" },
  { class = "option", product = "chains", span = "history" },
]
bars = { timeframes = ["1m"] }
"#;

impl SignsIn {
    /// Its 1m bars of `item` over [`BARS_AT`]'s minute.
    async fn minute(&self, item: &str) -> Result<Vec<OHLCV>, BrokerageError> {
        let history = self.source.seat(&self.cx).unwrap().history.unwrap();
        let item = parse_item(item).unwrap();
        (history.get_bars_session(
            &item,
            Timeframe::OneMinute,
            BARS_AT,
            BARS_AT + 60,
            Adjustment::Raw,
            EquitySession::Regular,
        ))
        .await
    }

    async fn quote_now(&self, item: &str) -> Result<Pair, VendorError> {
        let item = parse_item(item).unwrap();
        let words = std::collections::BTreeMap::new();
        self.source.quote(&self.cx, &item, &words, 77).await
    }
}

/// A decimal no store column holds is refused where its row is typed, before
/// any fold of it overflows: a bar's volume, a quote's bid and ask, and a
/// chain row's, whose mid would.
fn a_decimal_past_the_stores_range_is_refused() {
    block_on(async {
        let h = signs_in("hostile", HOSTILE);
        let why = format!("hostile: row 0: {MAX} is past what the store holds");
        let bars = h.minute("crypto:MAX/USD").await;
        assert!(
            matches!(&bars, Err(BrokerageError::Provider(e)) if *e == why),
            "{bars:?}"
        );
        let quote = h.quote_now("crypto:MAX/USD").await;
        assert!(
            matches!(&quote, Err(VendorError::Vendor(e)) if *e == why),
            "{quote:?}"
        );
        let unit = Unit {
            product: DataProduct::Chains,
            class: InstrumentClass::Option,
            asked: Some(parse_item("equity:TOY").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: [("expiry_from", "2020-01-01"), ("expiry_to", "2099-12-31")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
            refresh: false,
        };
        let chain = h.source.read(&h.cx, &unit).await;
        assert!(
            matches!(&chain, Err(VendorError::Vendor(e)) if *e == why),
            "{chain:?}"
        );
        h.hosted.process().stop().await;
    });
}

/// A bar's or a trade's price of zero or less is refused.
fn a_price_at_or_below_zero_is_refused() {
    block_on(async {
        let h = signs_in("hostile", HOSTILE);
        for (item, n) in [("crypto:NEG/USD", "-1"), ("crypto:ZERO/USD", "0")] {
            let why = format!("hostile: row 0: a price is never zero or negative: {n}");
            let bars = h.minute(item).await;
            assert!(
                matches!(&bars, Err(BrokerageError::Provider(e)) if *e == why),
                "{bars:?}"
            );
            let trade = h.quote_now(item).await;
            assert!(
                matches!(&trade, Err(VendorError::Vendor(e)) if *e == why),
                "{trade:?}"
            );
        }
        h.hosted.process().stop().await;
    });
}

/// A read's or a verb's refusal reason of 4 MiB reaches the hub clipped.
fn a_refused_read_or_verbs_reason_is_clipped() {
    block_on(async {
        let h = signs_in("hostile", HOSTILE);
        let clipped = "x".repeat(200);
        let quote = h.quote_now("crypto:LONG/USD").await;
        let why = format!("hostile: 503 unavailable: {clipped}");
        assert!(
            matches!(&quote, Err(VendorError::Vendor(e)) if *e == why),
            "{}",
            format!("{quote:?}").len()
        );
        let verb = (h.hosted.process())
            .call("verb", json!({ "route": "hostile", "args": {} }))
            .await
            .unwrap_err();
        assert_eq!(
            (verb.status, verb.error.as_str(), verb.reason.len()),
            (503, "unavailable", 200)
        );
        h.hosted.process().stop().await;
    });
}

#[cfg(unix)]
fn close_stdout() {
    // SAFETY: fd 1 is this test child's stdout, closed to trigger EOF before exit.
    unsafe {
        libc::close(1);
    }
}

#[cfg(windows)]
fn close_stdout() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: closes this test child's stdout handle to trigger EOF before exit.
    unsafe {
        CloseHandle(GetStdHandle(STD_OUTPUT_HANDLE));
    }
}

fn a_closed_stdout_says_why_and_keeps_a_prompt_exit_status() {
    block_on(async {
        let state = tempfile::tempdir().unwrap();
        let p = process(state.path(), "close_stdout");
        let err = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((err.status, err.error.as_str()), (502, "plugin_exited"));
        assert_eq!(err.reason, "close_stdout exited (closed stdout)");
        let log = std::fs::read_to_string(state.path().join("plugins/close_stdout/log")).unwrap();
        assert!(log.contains("taji: exited (closed stdout)\n"), "{log}");
        p.stop().await;

        let state2 = tempfile::tempdir().unwrap();
        let p2 = process(state2.path(), "close_stdout");
        let err2 = p2
            .call("verb", verb(json!({ "exit_after": true })))
            .await
            .unwrap_err();
        assert_eq!((err2.status, err2.error.as_str()), (502, "plugin_exited"));
        assert_eq!(err2.reason, "close_stdout exited (exit code 3)");
        let log2 = std::fs::read_to_string(state2.path().join("plugins/close_stdout/log")).unwrap();
        assert!(log2.contains("taji: exited (exit code 3)\n"), "{log2}");
        p2.stop().await;
    });
}

/// `ASKER` reading `chains`, `depth` and `trades`.
const STREAMER: &str = r#"
id = "asker"
name = "Asker"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "asker"]

[grants]
reads = ["chains", "depth", "trades"]

[[kernel.verbs]]
route = "asker/ask"
description = "Ask."
schema = { type = "object" }
scopes = ["local"]
"#;

/// Each subscription a [`stub`] opened: its product, query, sender and `every`.
type Opened = Arc<Mutex<Vec<(String, String, mpsc::Sender<Fed>, Option<Duration>)>>>;

/// A [`Stream`] the test drives through [`Opened`].
fn stub() -> (Stream, Opened) {
    let opened = Opened::default();
    let held = opened.clone();
    let stream: Stream = Arc::new(move |product, query, every| {
        let (tx, rx) = mpsc::channel(FED_DEPTH);
        held.lock().unwrap().push((product, query, tx, every));
        Ok(rx)
    });
    (stream, opened)
}

/// The asker under [`STREAMER`] on [`stub`], and its home.
fn streaming(plugins: &Path, state: &Path) -> (Hosted, Opened, PathBuf) {
    let (stream, opened) = stub();
    let get = starting().get;
    let hosted = hosted_with(plugins, state, STREAMER, Asks { get, stream });
    (hosted, opened, state.join("plugins/asker"))
}

fn stream_ask(query: &str) -> Value {
    json!({ "stream": { "product": "chains", "query": query } })
}

fn depth_ask(query: &str) -> Value {
    json!({ "stream": { "product": "depth", "query": query } })
}

/// The sender of the `i`th subscription opened.
fn sender(opened: &Opened, i: usize) -> mpsc::Sender<Fed> {
    opened.lock().unwrap()[i].2.clone()
}

fn snapshot(knowable_utc: i64, arrow: Vec<u8>) -> Fed {
    Fed::Arrow {
        knowable_utc,
        knowable_ms: knowable_utc * 1000,
        symbol: None,
        arrow,
    }
}

/// A depth book of `symbol` at `ms`.
fn book(ms: i64, symbol: &str) -> Fed {
    Fed::Arrow {
        knowable_utc: ms.div_euclid(1000),
        knowable_ms: ms,
        symbol: Some(symbol.into()),
        arrow: sample_arrow(None),
    }
}

/// The feed frames the child read, in order; a line it is still writing is
/// not yet one.
fn frames(home: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap_or_default();
    text.split_inclusive('\n')
        .filter(|row| row.ends_with('\n'))
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["dir"] == "in")
        .map(|row| serde_json::from_str::<Value>(row["line"].as_str().unwrap()).unwrap())
        .filter(|line| line.get("feed").is_some())
        .collect()
}

/// Waits up to 10 s for `done`.
async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never {what}");
}

/// A `trades` batch of `rows` one-key rows, `v` its first row's value.
fn trades(knowable_utc: i64, v: u64, rows: u64) -> Fed {
    Fed::Json {
        knowable_utc,
        knowable_ms: knowable_utc * 1000,
        symbol: None,
        rows: (v..v + rows).map(|v| json!({ "v": v })).collect(),
        spot: None,
        scope: None,
    }
}

/// [`frames`] less their rows.
fn heads(home: &Path) -> Vec<Value> {
    (frames(home).into_iter())
        .map(|mut frame| {
            frame.as_object_mut().unwrap().remove("rows");
            frame
        })
        .collect()
}

fn a_snapshot_feed_frames_each_snapshot_it_is_handed() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([stream_ask("symbols=index:%24SPX&every=60")]),
        )
        .await;
        assert_eq!(answers, [json!({ "ok": { "feed": 0 } })]);
        let (product, query) = {
            let opened = opened.lock().unwrap();
            (opened[0].0.clone(), opened[0].1.clone())
        };
        assert_eq!(
            (product.as_str(), query.as_str()),
            ("chains", "symbols=index:%24SPX")
        );
        let tx = sender(&opened, 0);
        for (at, spot) in [(100, "6013.10"), (110, "6013.20"), (170, "6013.30")] {
            tx.send(snapshot(at, sample_arrow(Some(spot))))
                .await
                .unwrap();
        }
        until("framed thrice", || frames(&home).len() == 3).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let frame = |seq, at, spot| json!({ "feed": 0, "seq": seq, "knowable_utc": at, "knowable_ms": at * 1000, "rows": sample_rows(), "spot": spot });
        assert_eq!(
            frames(&home),
            [
                frame(1, 100, "6013.10"),
                frame(2, 110, "6013.20"),
                frame(3, 170, "6013.30")
            ]
        );
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

fn a_json_batch_frames_its_depth_scope() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        let ask = depth_ask("symbols=equity:SPY&every=1");
        asked(hosted.process(), json!([ask])).await;
        let tx = sender(&opened, 0);
        let scope = json!({ "levels": 10, "venues": ["XNAS"] });
        for scope in [Some(scope.clone()), None] {
            tx.send(Fed::Json {
                knowable_utc: 1,
                knowable_ms: 1000,
                symbol: None,
                rows: Vec::new(),
                spot: None,
                scope,
            })
            .await
            .unwrap();
        }
        until("framed twice", || frames(&home).len() == 2).await;
        let said = frames(&home);
        assert_eq!(said[0]["scope"], scope);
        assert!(said[1].get("scope").is_none());
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

fn an_events_feed_numbers_rows_and_names_lost_ones_in_a_gap() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        let ask = json!({ "stream": { "product": "trades", "query": "symbols=equity:SPY" } });
        assert_eq!(
            asked(hosted.process(), json!([ask])).await,
            [json!({ "ok": { "feed": 0 } })]
        );
        let tx = sender(&opened, 0);
        let lapsed = Refusal::new(503, "lapsed", "the hub's subscription ended");
        for fed in [
            trades(1, 1, 3),
            Fed::Lost(2),
            trades(2, 0, 0),
            snapshot(3, sample_arrow(None)),
            Fed::Lost(1),
            Fed::End(lapsed),
        ] {
            tx.send(fed).await.unwrap();
        }
        until("ended", || frames(&home).len() == 5).await;
        let end =
            json!({ "status": 503, "error": "lapsed", "reason": "the hub's subscription ended" });
        let said = frames(&home);
        assert_eq!(said[0]["rows"].as_array().unwrap().len(), 3);
        assert_eq!(said[2]["rows"], sample_rows());
        assert_eq!(
            heads(&home),
            [
                json!({ "feed": 0, "seq": 1, "knowable_utc": 1, "knowable_ms": 1000 }),
                json!({ "feed": 0, "gap": { "from_seq": 4, "to_seq": 5 } }),
                json!({ "feed": 0, "seq": 6, "knowable_utc": 3, "knowable_ms": 3000 }),
                json!({ "feed": 0, "gap": { "from_seq": 8, "to_seq": 8 } }),
                json!({ "feed": 0, "end": end }),
            ]
        );
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

fn an_events_feed_drops_no_frame_while_its_reader_is_slow() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        let p = hosted.process();
        let ask = json!({ "stream": { "product": "trades", "query": "symbols=equity:SPY" } });
        asked(p, json!([ask])).await;
        let tx = sender(&opened, 0);
        let paused = p.call("verb", verb(json!({ "pause_ms": 3000 })));
        let drive = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            // Past any pipe's buffer: unwritten while the child sleeps.
            let big = Fed::Json {
                knowable_utc: 1,
                knowable_ms: 1000,
                symbol: None,
                rows: vec![json!({ "s": "x".repeat(2 << 20) })],
                spot: None,
                scope: None,
            };
            for fed in [
                big,
                trades(2, 2, 2),
                trades(3, 4, 1),
                Fed::Lost(1),
                trades(4, 6, 1),
                trades(5, 7, 3),
            ] {
                tx.send(fed).await.unwrap();
            }
            until("framed after the pause", || frames(&home).len() == 6).await;
        };
        let (paused, ()) = tokio::join!(paused, drive);
        paused.unwrap();
        assert_eq!(
            heads(&home),
            [
                json!({ "feed": 0, "seq": 1, "knowable_utc": 1, "knowable_ms": 1000 }),
                json!({ "feed": 0, "seq": 2, "knowable_utc": 2, "knowable_ms": 2000 }),
                json!({ "feed": 0, "seq": 4, "knowable_utc": 3, "knowable_ms": 3000 }),
                json!({ "feed": 0, "gap": { "from_seq": 5, "to_seq": 5 } }),
                json!({ "feed": 0, "seq": 6, "knowable_utc": 4, "knowable_ms": 4000 }),
                json!({ "feed": 0, "seq": 7, "knowable_utc": 5, "knowable_ms": 5000 }),
            ]
        );
        p.stop().await;
    });
    every_line_validates(&home);
}

fn depth_takes_an_every_to_the_millisecond_and_none_is_each_event() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, _) = streaming(plugins.path(), state.path());
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([
                depth_ask("symbols=equity:SPY&every=0.25"),
                depth_ask("symbols=equity:SPY&every=3600"),
                depth_ask("symbols=equity:SPY"),
                stream_ask("symbols=index:%24SPX&every=1"),
                stream_ask("symbols=index:%24SPX"),
            ]),
        )
        .await;
        assert!(
            answers.iter().all(|a| a["ok"]["feed"].is_u64()),
            "{answers:?}"
        );
        let everys: Vec<_> = opened.lock().unwrap().iter().map(|o| o.3).collect();
        let ms = |n| Some(Duration::from_millis(n));
        assert_eq!(everys, [ms(250), ms(3_600_000), None, ms(1000), ms(60_000)]);
        let queries: Vec<_> = opened.lock().unwrap().iter().map(|o| o.1.clone()).collect();
        assert_eq!(queries[0], "symbols=equity:SPY", "every is parsed out");
        hosted.process().stop().await;
    });
}

fn a_shut_is_framed_with_its_symbol_and_reason_and_no_seq() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        asked(hosted.process(), json!([depth_ask("symbols=equity:SPY")])).await;
        let tx = sender(&opened, 0);
        tx.send(book(1500, "equity:SPY")).await.unwrap();
        tx.send(Fed::Shut {
            knowable_ms: 2250,
            symbol: "equity:SPY".into(),
            reason: "robinhood lapsed".into(),
        })
        .await
        .unwrap();
        tx.send(book(3000, "equity:SPY")).await.unwrap();
        until("framed", || frames(&home).len() == 3).await;
        let said = frames(&home);
        assert_eq!(said[0]["seq"], 1);
        assert_eq!(
            said[1],
            json!({
                "feed": 0,
                "knowable_ms": 2250,
                "knowable_utc": 2,
                "shut": { "symbol": "equity:SPY", "reason": "robinhood lapsed" },
            })
        );
        assert_eq!(said[2]["seq"], 2, "a shut takes no seq");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// The kernel frames a depth slice on its grid: the host drops none of its
/// frames, an off-grid one in a cell already framed included.
fn a_depth_feed_with_every_frames_a_close_and_a_flush_in_one_cell_then_the_shut() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        asked(
            hosted.process(),
            json!([depth_ask("symbols=equity:SPY&every=0.25")]),
        )
        .await;
        let tx = sender(&opened, 0);
        // A slice's close, then the flush before a lapse's shut.
        tx.send(book(1250, "equity:SPY")).await.unwrap();
        tx.send(book(1300, "equity:SPY")).await.unwrap();
        tx.send(Fed::Shut {
            knowable_ms: 1300,
            symbol: "equity:SPY".into(),
            reason: "the upstream ended".into(),
        })
        .await
        .unwrap();
        until("framed", || frames(&home).len() == 3).await;
        let said = frames(&home);
        let at = |i: usize| (said[i]["seq"].clone(), said[i]["knowable_ms"].clone());
        assert_eq!(
            [at(0), at(1)],
            [(json!(1), json!(1250)), (json!(2), json!(1300))]
        );
        assert_eq!(said[2]["shut"]["symbol"], "equity:SPY");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

fn each_stream_refusal_names_its_cause() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, _) = streaming(plugins.path(), state.path());
    block_on(async {
        let p = hosted.process();
        let every =
            "every is seconds to the millisecond, 0.25 to 3600 on depth, 1 to 3600 on chains: not";
        let answers = asked(
            p,
            json!([
                { "stream": { "product": "bars", "query": "symbols=equity:SPY" } },
                { "stream": { "product": "trades", "query": "symbols=equity:SPY&every=5" } },
                stream_ask("symbols=index:%24SPX&every=0"),
                stream_ask("symbols=index:%24SPX&every=3601"),
                stream_ask("symbols=index:%24SPX&every=0.25"),
                depth_ask("symbols=equity:SPY&every=0.1"),
                depth_ask("symbols=equity:SPY&every=0.2501"),
                stream_ask("symbols=index:%24SPX&provider=other"),
                { "stream": { "product": "chains" } },
                { "unsubscribe": { "feed": 99 } },
            ]),
        )
        .await;
        assert_eq!(
            answers,
            [
                refusal(
                    400,
                    "bad_ask",
                    "`bars` does not stream; streamed: chains, depth, trades"
                ),
                refusal(
                    400,
                    "bad_ask",
                    "`trades` is lossless: every row is sent; `every` does not apply"
                ),
                refusal(400, "bad_ask", &format!("{every} `0`")),
                refusal(400, "bad_ask", &format!("{every} `3601`")),
                refusal(400, "bad_ask", &format!("{every} `0.25`")),
                refusal(400, "bad_ask", &format!("{every} `0.1`")),
                refusal(400, "bad_ask", &format!("{every} `0.2501`")),
                refusal(403, "not_granted", "asker may pin only its own source"),
                refusal(400, "bad_ask", "a stream is {product, query}, two strings"),
                refusal(404, "not_listed", "feed 99 is not open"),
            ]
        );
        assert!(opened.lock().unwrap().is_empty(), "no refusal opens one");
        // Eight places: two calls of eight, then the 17th.
        for _ in 0..2 {
            let asks: Vec<Value> = (0..8).map(|_| stream_ask("symbols=index:%24SPX")).collect();
            let answers = asked(p, Value::Array(asks)).await;
            assert!(
                answers.iter().all(|a| a["ok"]["feed"].is_u64()),
                "{answers:?}"
            );
        }
        let answers = asked(p, json!([stream_ask("symbols=index:%24SPX")])).await;
        assert_eq!(
            answers,
            [refusal(
                400,
                "bad_ask",
                "16 feeds are open, the most a plugin holds: unsubscribe one first"
            )]
        );
        assert_eq!(opened.lock().unwrap().len(), 16);
        p.stop().await;
    });

    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (stream, opened) = stub();
    let get = starting().get;
    let hosted = hosted_with(plugins.path(), state.path(), ASKER, Asks { get, stream });
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([stream_ask("symbols=index:%24SPX")]),
        )
        .await;
        assert_eq!(
            answers,
            [refusal(
                403,
                "not_granted",
                "asker's manifest does not grant reads of `chains`: add it to [grants] reads"
            )]
        );
        hosted.process().stop().await;
    });
    assert!(opened.lock().unwrap().is_empty());
}

fn an_unsubscribe_or_an_end_closes_a_feed_and_an_exit_drops_every_one() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, opened, home) = streaming(plugins.path(), state.path());
    block_on(async {
        let p = hosted.process();
        let answers = asked(
            p,
            json!([
                stream_ask("symbols=index:%24SPX&every=1"),
                stream_ask("symbols=equity:SPY&every=1"),
                stream_ask("symbols=equity:QQQ&every=1"),
            ]),
        )
        .await;
        let feeds: Vec<u64> = answers
            .iter()
            .map(|a| a["ok"]["feed"].as_u64().unwrap())
            .collect();
        let (unsubscribed, ended, exited) =
            (sender(&opened, 0), sender(&opened, 1), sender(&opened, 2));

        unsubscribed.try_send(snapshot(1, text_arrow(1))).unwrap();
        until("framed", || frames(&home).len() == 1).await;
        let unsubscribe = json!({ "unsubscribe": { "feed": feeds[0] } });
        assert_eq!(asked(p, json!([unsubscribe])).await, [json!({ "ok": {} })]);
        until("its subscription dropped", || unsubscribed.is_closed()).await;
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert_eq!(frames(&home).len(), 1, "no frame after its unsubscribe");

        let plan = Refusal::new(403, "plan", "the plan does not stream SPY's chain");
        ended.try_send(Fed::End(plan)).unwrap();
        until("ended", || frames(&home).len() == 2).await;
        let end = json!({ "status": 403, "error": "plan", "reason": "the plan does not stream SPY's chain" });
        assert_eq!(frames(&home)[1], json!({ "feed": feeds[1], "end": end }));
        until("its subscription dropped", || ended.is_closed()).await;
        let closed = [unsubscribe, json!({ "unsubscribe": { "feed": feeds[1] } })];
        let not_open = |n: u64| refusal(404, "not_listed", &format!("feed {n} is not open"));
        assert_eq!(
            asked(p, json!(closed)).await,
            [not_open(feeds[0]), not_open(feeds[1])]
        );

        assert!(!exited.is_closed());
        let r = p
            .call("verb", verb(json!({ "exit": true })))
            .await
            .unwrap_err();
        assert_eq!(r.error, "plugin_exited");
        until("every subscription dropped", || exited.is_closed()).await;
        p.stop().await;
    });
    every_line_validates(&home);
}

const FEATURE: &str = r#"
id = "feature"
name = "Feature"
version = "0.3.0"
taji = ">=0.1, <0.2"

[process]
run = ["child", "child", "feature"]
call_timeout_s = 5

[grants]
reads = ["quotes"]

[[sources]]
id = "feature"
reads = [{ class = "index", product = "feature.levels", span = "history" }]

[[products]]
name = "levels"
description = "Levels."
shape = "values"
store = true
words = [{ name = "lens", type = "string", values = ["gamma", "delta"], default = "gamma" }]
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]
"#;

/// A kernel's side of a source's door with a gate and a store in memory:
/// each key's span, grown as the store grows one, and its rows.
#[derive(Default)]
struct Shelf(Mutex<Vec<Shelved>>);

/// A key, its span and its rows.
type Shelved = (ProductKey, (i64, i64), Vec<(i64, String)>);

impl Host for Shelf {
    fn gate(&self, _: &str) -> Result<Arc<SourceGate>, VendorError> {
        Ok(Arc::new(SourceGate::new(2)))
    }
    fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
        None
    }
    fn seat_grants(&self, _: &str, _: Plan) {}
    fn forget_grants(&self, _: &str) {}
    fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
        None
    }
    fn lapse(&self, _: &str, _: &str) {}
    fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
    fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
        None
    }
    fn range(&self, _: &str, key: &ProductKey) -> Option<(i64, i64)> {
        let held = self.0.lock().unwrap();
        held.iter()
            .find(|(k, ..)| k == key)
            .map(|(_, span, _)| *span)
    }
    fn load(
        &self,
        _: &str,
        key: &ProductKey,
        from: i64,
        to: i64,
    ) -> Result<Vec<(i64, String)>, String> {
        let held = self.0.lock().unwrap();
        Ok((held.iter().find(|(k, ..)| k == key))
            .map(|(_, span, rows)| {
                (rows.iter())
                    .filter(|(ts, _)| from.max(span.0) <= *ts && *ts < to.min(span.1))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }
    fn write(
        &self,
        _: &str,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        _: i64,
    ) -> Result<(), String> {
        let mut held = self.0.lock().unwrap();
        match held.iter_mut().find(|(k, ..)| k == key) {
            Some((_, (start, end), kept)) => {
                if *start < *end && span.0 <= *end && *start <= span.1 {
                    (*start, *end) = ((*start).min(span.0), (*end).max(span.1));
                } else if *start >= *end {
                    (*start, *end) = span;
                }
                kept.extend_from_slice(rows);
            }
            None => held.push((key.clone(), span, rows.to_vec())),
        }
        Ok(())
    }
}

const FROM: i64 = 1_704_153_600;

/// A `quotes` answer of one row: `ts` at `ts_us`, `ts_init` at `init_ns`.
fn quote_input(ts_us: i64, init_ns: i64) -> Vec<u8> {
    use arrow::array::{Int64Array, TimestampMicrosecondArray};
    use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
    let ts = TimestampMicrosecondArray::from(vec![ts_us]).with_timezone("UTC");
    let schema = Arc::new(Schema::new(vec![
        Field::new(
            "ts",
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            false,
        ),
        Field::new("ts_init", DataType::Int64, false),
    ]));
    let batch = arrow::record_batch::RecordBatch::try_new(
        schema,
        vec![Arc::new(ts), Arc::new(Int64Array::from(vec![init_ns]))],
    )
    .unwrap();
    encode_arrow(&batch)
}

/// `FEATURE` discovered with `get` and built: its directories, host and source.
fn feature(
    get: Get,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Hosted,
    Arc<dyn Source>,
) {
    feature_of("feature", FEATURE, get)
}

/// Plugin `id`'s `manifest` (`FEATURE`'s child) discovered with `get` and built.
fn feature_of(
    id: &str,
    manifest: &str,
    get: Get,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Hosted,
    Arc<dyn Source>,
) {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), id, manifest);
    let mut found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        || DEV,
        Asks {
            get,
            stream: no_stream(),
        },
    );
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let mut b = Build::new(Post::new(|_| {}));
    hosted.build(&mut b);
    let source = (b.sources[0])();
    (plugins, state, hosted, source)
}

/// A read of `feature.levels` over `[from, to)`.
fn levels(from: i64, to: i64, words: &[(&str, &str)]) -> Unit {
    ask_of("feature", Some(from), Some(to), words)
}

/// A read of plugin `id`'s `levels` over `[from, to)`, either end open.
fn ask_of(id: &str, from: Option<i64>, to: Option<i64>, words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::of_wire(&format!("{id}.levels")).unwrap(),
        class: InstrumentClass::Index,
        asked: Some(parse_item("index:$TOY").unwrap()),
        from,
        to,
        limit: None,
        words: (words.iter())
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// A `history` row is knowable when Taji had the inputs at or before it
/// (each `quotes` answer's rows state it), its plugin's version stamps it,
/// and recorded, its span is read off the store, its words' defaults
/// filled, with no second `read`.
fn a_feature_history_is_stamped_recorded_and_asked_once() {
    let (get, calls) = get_of(|_, query| {
        let (ts, init) = if query.ends_with("at=100") {
            (FROM * 1_000_000, FROM * 1_000_000_000 + 1_500_000_000)
        } else {
            ((FROM + 60) * 1_000_000, (FROM + 61) * 1_000_000_000)
        };
        (200, ARROW.into(), quote_input(ts, init))
    });
    let (_plugins, state, hosted, source) = feature(get);
    let home = state.path().join("plugins/feature");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let read = |words: &[(&str, &str)]| {
            let unit = levels(FROM, FROM + 180, words);
            let (source, cx) = (source.clone(), cx.clone());
            async move { source.read(&cx, &unit).await.unwrap() }
        };
        let rows = |recorded: bool| -> Value {
            let rows: Vec<Value> = [
                (FROM, FROM + 2),
                (FROM + 60, FROM + 61),
                (FROM + 120, FROM + 120),
            ]
            .map(|(ts, knowable)| {
                json!({ "ts_utc": ts, "v": ts as f64, "knowable_utc": knowable,
                    "recorded": recorded, "version": "0.3.0" })
            })
            .into();
            json!({ "rows": rows })
        };
        assert_eq!(read(&[]).await, rows(false));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(read(&[("lens", "gamma")]).await, rows(true));
        assert_eq!(calls.load(Ordering::Relaxed), 2, "no second history");
        let text = std::fs::read_to_string(home.join("data/lines")).unwrap();
        let reads = (text.lines())
            .filter(|row| row.contains(r#"\"read\":"#) && row.contains(r#""dir":"in""#))
            .count();
        assert_eq!(reads, 1, "{text}");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// What a call records ends before the call began: a row landing while it
/// ran is asked for again.
fn a_recorded_claim_ends_before_its_call_began() {
    let get: Get = Arc::new(|_, _| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(1100)).await;
            (200, ARROW.into(), quote_input(0, 0))
        })
    });
    let (_plugins, state, hosted, source) = feature(get);
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let now = || {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            i64::try_from(now.unwrap().as_secs()).unwrap()
        };
        let before = now();
        source
            .read(&cx, &levels(before - 120, before + 120, &[]))
            .await
            .unwrap();
        let after = now();
        let end = shelf.0.lock().unwrap()[0].1.1;
        assert!(
            before - 1 <= end && end < after - 1,
            "{before} {end} {after}"
        );
        hosted.process().stop().await;
    });
    every_line_validates(&state.path().join("plugins/feature"));
}

fn now_s() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(now.unwrap().as_secs()).unwrap()
}

/// The `[from, to)` of each `read` the child at `home` was sent.
fn history_asks(home: &Path) -> Vec<(Value, Value)> {
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap();
    (text.lines())
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["dir"] == "in")
        .map(|row| serde_json::from_str::<Value>(row["line"].as_str().unwrap()).unwrap())
        .filter(|line| line.get("read").is_some())
        .map(|line| (line["read"]["from"].clone(), line["read"]["to"].clone()))
        .collect()
}

/// A bare read of a stored product answers its newest recorded row alone,
/// asking `history` nothing where the store reaches the read's end.
fn a_bare_read_answers_the_newest_recorded_row() {
    let (get, _) = get_of(|_, _| {
        (
            200,
            ARROW.into(),
            quote_input(FROM * 1_000_000, FROM * 1_000_000_000),
        )
    });
    let (_plugins, state, hosted, source) = feature(get);
    let home = state.path().join("plugins/feature");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let now = now_s();
        source
            .read(&cx, &levels(now - 300, now - 240, &[]))
            .await
            .unwrap();
        let (t1, t2) = (now - 3600, now - 600);
        let row = |ts: i64| json!({ "ts_utc": ts, "v": ts as f64, "knowable_utc": ts, "version": "0.3.0" });
        {
            let mut held = shelf.0.lock().unwrap();
            let key = held[0].0.clone();
            held[0] = (
                key,
                (now - 100_000, now + 1000),
                [t1, t2].map(|ts| (ts, row(ts).to_string())).into(),
            );
        }
        let bare = ask_of("feature", None, None, &[]);
        let answer = source.read(&cx, &bare).await.unwrap();
        let mut newest = row(t2);
        newest["recorded"] = true.into();
        assert_eq!(answer, json!({ "rows": [newest] }));
        assert_eq!(history_asks(&home).len(), 1, "no history for a held span");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// A read with `from` and no `to` is closed at now + 1 before `history`.
fn an_open_to_is_closed_at_now_plus_one() {
    let (get, _) = get_of(|_, _| (200, ARROW.into(), quote_input(0, 0)));
    let (_plugins, state, hosted, source) = feature(get);
    let home = state.path().join("plugins/feature");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let before = now_s();
        let from = before - 120;
        let answer = source
            .read(&cx, &ask_of("feature", Some(from), None, &[]))
            .await
            .unwrap();
        let after = now_s();
        let asks = history_asks(&home);
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].0, json!(from));
        let to = asks[0].1.as_i64().expect("a closed to");
        assert!(before < to && to <= after + 1, "{before} {to} {after}");
        let ts: Vec<i64> = (answer["rows"].as_array().unwrap().iter())
            .map(|row| row["ts_utc"].as_i64().unwrap())
            .collect();
        assert_eq!(ts, (from..to).step_by(60).collect::<Vec<_>>());
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// `FEATURE` as plugin `plain`, its product unstored.
fn plain() -> String {
    (FEATURE.replace("id = \"feature\"", "id = \"plain\""))
        .replace("feature.levels", "plain.levels")
        .replace("store = true\n", "")
}

/// A bare read of a product with no `store` asks the day before now + 1 and
/// answers the newest row of it.
fn a_bare_read_of_an_unstored_product_asks_the_last_day() {
    let plain = plain();
    let (get, _) = get_of(|_, _| (200, ARROW.into(), quote_input(0, 0)));
    let (_plugins, state, hosted, source) = feature_of("plain", &plain, get);
    let home = state.path().join("plugins/plain");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "plain");
        let before = now_s();
        let answer = source
            .read(&cx, &ask_of("plain", None, None, &[]))
            .await
            .unwrap();
        let after = now_s();
        let asks = history_asks(&home);
        assert_eq!(asks.len(), 1);
        let to = asks[0].1.as_i64().expect("a closed to");
        assert!(before < to && to <= after + 1, "{before} {to} {after}");
        assert_eq!(asks[0].0, json!(to - 86_400));
        let newest = to - 86_400 + 60 * 1439;
        let rows = answer["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{answer}");
        assert_eq!(rows[0]["ts_utc"], newest);
        assert_eq!(rows[0]["v"], newest as f64);
        assert_eq!(rows[0]["recorded"], false);
        assert!(shelf.0.lock().unwrap().is_empty());
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// A bare read answers the newest instant's row, the first answered there:
/// a `values` product is one row an instant.
fn a_bare_read_answers_the_first_row_of_the_newest_instant() {
    let (get, _) = get_of(|_, _| (200, ARROW.into(), quote_input(0, 0)));
    let (_plugins, state, hosted, source) = feature_of("plain", &plain(), get);
    let home = state.path().join("plugins/plain");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "plain");
        let ask = ask_of("plain", None, None, &[("lens", "delta")]);
        let answer = source.read(&cx, &ask).await.unwrap();
        let from = history_asks(&home)[0].0.as_i64().unwrap();
        let rows = answer["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{answer}");
        assert_eq!(rows[0]["ts_utc"], from + 60, "{answer}");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}
