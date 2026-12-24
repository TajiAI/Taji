//! The runner against a second, hand-written speaker of `taji-plugin/1`: this
//! test binary, re-executed as `child <mode>`. Each child appends every line
//! it reads and writes to `$HOME/lines`, which the tests hold to
//! `schema/taji.json`'s `KernelMessage` and `PluginMessage`.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
use taji_host::process::{OPEN_CEILING, OPEN_MAX};
use taji_host::{
    Asked, Asks, Backend, FED_DEPTH, Fed, Gate, Get, Hosted, Kind, Phase, Process, Runtime, Scan,
    Scanned, Spec, Stream,
};
use taji_plugin::vendor::types::{Adjustment, BarSnapshot, OHLCV, Timeframe};
use taji_plugin::vendor::{
    Env, Gate as SourceGate, Host, KeyVerdict, OrderAction, OrderEvent, Pair, Plan, ProductKey,
    Rows, Source, Span, TickAsk, TickEvent, TickRx, Unit, VendorError, Warm, tick_channel,
};
use taji_plugin::{Build, Call, Cx, DeskMove, Emit, Frame, NodeCtx, Plugin, Post, Refusal, Scope};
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
    let tests: [(&str, fn()); 131] = [
        (
            "two_writers_never_split_a_row",
            two_writers_never_split_a_row,
        ),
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
            "a_silent_start_is_an_exit_and_is_tried_again",
            a_silent_start_is_an_exit_and_is_tried_again,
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
            "a_handlers_wait_holds_the_next_line",
            a_handlers_wait_holds_the_next_line,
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
            "a_process_sends_its_book_as_order_events",
            a_process_sends_its_book_as_order_events,
        ),
        (
            "a_push_on_a_sub_read_by_order_ends_it",
            a_push_on_a_sub_read_by_order_ends_it,
        ),
        (
            "order_events_on_a_sub_not_read_by_order_end_it",
            order_events_on_a_sub_not_read_by_order_end_it,
        ),
        (
            "order_events_over_the_cap_end_their_sub",
            order_events_over_the_cap_end_their_sub,
        ),
        (
            "an_order_event_off_its_schema_ends_its_sub",
            an_order_event_off_its_schema_ends_its_sub,
        ),
        ("an_exit_sends_the_book_a_gap", an_exit_sends_the_book_a_gap),
        (
            "a_full_book_holds_the_process_and_loses_nothing",
            a_full_book_holds_the_process_and_loses_nothing,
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
            "a_refusals_at_reaches_the_caller_and_one_off_its_bounds_is_a_bad_answer",
            a_refusals_at_reaches_the_caller_and_one_off_its_bounds_is_a_bad_answer,
        ),
        (
            "a_granted_get_answers_the_kernels_reply",
            a_granted_get_answers_the_kernels_reply,
        ),
        (
            "a_scan_of_an_ungranted_product_is_refused",
            a_scan_of_an_ungranted_product_is_refused,
        ),
        (
            "a_scan_frames_on_its_credit_until_its_stop",
            a_scan_frames_on_its_credit_until_its_stop,
        ),
        (
            "a_scan_open_at_its_exit_sends_no_frame",
            a_scan_open_at_its_exit_sends_no_frame,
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
            "a_written_keyed_plugins_hello_holds_a_marker_and_no_value",
            a_written_keyed_plugins_hello_holds_a_marker_and_no_value,
        ),
        (
            "a_written_keyed_plugins_upgrade_holding_its_marker_is_refused",
            a_written_keyed_plugins_upgrade_holding_its_marker_is_refused,
        ),
        (
            "a_changed_login_recycles_and_greets_again",
            a_changed_login_recycles_and_greets_again,
        ),
        ("recycle_is_not_a_crash", recycle_is_not_a_crash),
        (
            "a_recycle_that_reaches_an_exit_first_restarts_at_once_uncounted",
            a_recycle_that_reaches_an_exit_first_restarts_at_once_uncounted,
        ),
        (
            "an_unlinked_source_calls_nothing",
            an_unlinked_source_calls_nothing,
        ),
        (
            "check_maps_ok_refused_and_unreachable",
            check_maps_ok_refused_and_unreachable,
        ),
        (
            "check_of_a_process_turned_off_is_unreachable",
            check_of_a_process_turned_off_is_unreachable,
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
            "a_seconds_bars_read_is_a_read_call",
            a_seconds_bars_read_is_a_read_call,
        ),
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
            "a_desk_changes_verb_names_its_bound_node",
            a_desk_changes_verb_names_its_bound_node,
        ),
        (
            "a_set_of_a_bound_node_is_dropped",
            a_set_of_a_bound_node_is_dropped,
        ),
        (
            "a_changes_verb_call_outlives_call_timeout",
            a_changes_verb_call_outlives_call_timeout,
        ),
        (
            "a_202_call_past_its_ceiling_is_settled",
            a_202_call_past_its_ceiling_is_settled,
        ),
        ("a_ninth_open_call_is_refused", a_ninth_open_call_is_refused),
        (
            "a_buy_after_its_call_settled_is_refused",
            a_buy_after_its_call_settled_is_refused,
        ),
        (
            "a_buy_sent_after_its_calls_answer_is_refused",
            a_buy_sent_after_its_calls_answer_is_refused,
        ),
        (
            "a_dry_run_buy_outside_an_open_call_is_refused",
            a_dry_run_buy_outside_an_open_call_is_refused,
        ),
        (
            "a_buy_from_a_deskless_call_is_refused",
            a_buy_from_a_deskless_call_is_refused,
        ),
        (
            "a_buy_inside_a_pages_call_is_refused",
            a_buy_inside_a_pages_call_is_refused,
        ),
        (
            "a_verb_call_names_whose_token_called",
            a_verb_call_names_whose_token_called,
        ),
        (
            "a_202_call_past_its_ceiling_is_settled_and_its_buy_refused",
            a_202_call_past_its_ceiling_is_settled_and_its_buy_refused,
        ),
        (
            "a_settled_buy_frames_plugins_with_its_spend",
            a_settled_buy_frames_plugins_with_its_spend,
        ),
        (
            "a_buy_answered_in_arrow_is_its_rows",
            a_buy_answered_in_arrow_is_its_rows,
        ),
        (
            "a_buy_off_its_shape_or_grant_never_reaches_the_kernel",
            a_buy_off_its_shape_or_grant_never_reaches_the_kernel,
        ),
        (
            "deleting_a_desk_settles_its_open_calls",
            deleting_a_desk_settles_its_open_calls,
        ),
        (
            "open_desk_forgets_a_call_at_its_answer_and_exit",
            open_desk_forgets_a_call_at_its_answer_and_exit,
        ),
        ("a_dropped_call_is_settled", a_dropped_call_is_settled),
        (
            "a_bound_node_is_pulled_with_its_bindings",
            a_bound_node_is_pulled_with_its_bindings,
        ),
        (
            "a_pushed_field_is_framed_and_cleared_at_exit",
            a_pushed_field_is_framed_and_cleared_at_exit,
        ),
        (
            "a_push_after_a_recycle_is_not_kept",
            a_push_after_a_recycle_is_not_kept,
        ),
        (
            "an_undeclared_field_key_is_dropped_and_logged_once",
            an_undeclared_field_key_is_dropped_and_logged_once,
        ),
        (
            "a_changed_off_its_declared_nodes_is_dropped_and_frames_nothing",
            a_changed_off_its_declared_nodes_is_dropped_and_frames_nothing,
        ),
        (
            "an_open_call_shows_in_busy_until_settled",
            an_open_call_shows_in_busy_until_settled,
        ),
        (
            "a_process_event_carries_no_account",
            a_process_event_carries_no_account,
        ),
        (
            "a_pushed_message_past_its_limit_is_dropped",
            a_pushed_message_past_its_limit_is_dropped,
        ),
        (
            "a_desk_call_never_starts_a_process",
            a_desk_call_never_starts_a_process,
        ),
        (
            "a_desk_made_during_start_is_sent_once_running",
            a_desk_made_during_start_is_sent_once_running,
        ),
        (
            "the_hello_carries_the_desk_list",
            the_hello_carries_the_desk_list,
        ),
        (
            "the_hello_says_whether_desk_records_are_kept",
            the_hello_says_whether_desk_records_are_kept,
        ),
        (
            "the_hello_carries_sign_in_and_desks_together",
            the_hello_carries_sign_in_and_desks_together,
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
            "a_bare_read_of_a_marks_product_keeps_its_day",
            a_bare_read_of_a_marks_product_keeps_its_day,
        ),
        (
            "a_bare_read_answers_the_first_row_of_the_newest_instant",
            a_bare_read_answers_the_first_row_of_the_newest_instant,
        ),
        (
            "a_refresh_read_asks_its_recorded_span_again",
            a_refresh_read_asks_its_recorded_span_again,
        ),
        (
            "the_read_first_claiming_a_pushed_row_answers_it",
            the_read_first_claiming_a_pushed_row_answers_it,
        ),
        (
            "concurrent_reads_of_two_items_are_knowable_off_their_own_inputs",
            concurrent_reads_of_two_items_are_knowable_off_their_own_inputs,
        ),
        (
            "an_order_ask_reaches_the_kernel_with_the_hosted_id",
            an_order_ask_reaches_the_kernel_with_the_hosted_id,
        ),
        (
            "a_plugin_without_orders_is_refused_every_order_ask",
            a_plugin_without_orders_is_refused_every_order_ask,
        ),
        (
            "a_feed_ask_on_the_plugin_lane_frames_facts_from_its_cursor",
            a_feed_ask_on_the_plugin_lane_frames_facts_from_its_cursor,
        ),
        (
            "a_second_feed_on_a_lane_replaces_the_first",
            a_second_feed_on_a_lane_replaces_the_first,
        ),
        (
            "two_rows_of_one_plugin_feed_at_once",
            two_rows_of_one_plugin_feed_at_once,
        ),
    ];
    common::run(&tests);
}

/// Two processes appending to one `lines` file, as a recycled child and the
/// one it replaces do, leave every row whole.
fn two_writers_never_split_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines");
    let line = "x".repeat(200);
    std::thread::scope(|s| {
        for dir in ["in", "out"] {
            s.spawn(|| (0..2000).for_each(|_| record_row(&path, dir, &line)));
        }
    });
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 4000);
    for row in text.lines() {
        let row: Value = serde_json::from_str(row).unwrap();
        assert_eq!(row["line"], line.as_str());
    }
}

/// Appends `{dir, line}` to `path` as one write: `writeln!` on a `File`
/// writes a row in pieces, and a second process appending between them (an
/// old child and its recycled successor) splits the row.
fn record_row(path: &Path, dir: &str, line: &str) {
    let row = format!("{}\n", json!({ "dir": dir, "line": line }));
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(row.as_bytes())
        .unwrap();
}

/// Blocks until the [`Release`] at `at` lets go.
fn held(at: &str) {
    use std::io::Read;
    let mut held = std::net::TcpStream::connect(at).unwrap();
    let _ = held.read_to_end(&mut Vec::new());
}

/// What a child holding it waits on ([`held`]) until [`Self::go`].
struct Release(std::net::TcpListener);

impl Release {
    fn new() -> Self {
        Self(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
    }

    fn at(&self) -> String {
        self.0.local_addr().unwrap().to_string()
    }

    /// Lets go of the child holding it, once it holds.
    fn go(&self) {
        drop(self.0.accept().unwrap());
    }
}

/// The child: `echo` answers each call with its pid and args; `hang` leaves
/// its first call unanswered; `crash` exits on its first call; `badhello`
/// opens with another protocol's hello; `silent` says nothing on its first
/// start, which it marks in `$HOME/started`, and is the generic child after; `chatty` says a line that is not
/// JSON and sets its node, unasked and after each answer; `quick` exits
/// right after its hello, counting its starts in `$HOME/starts`; `huge`
/// answers a call with a line one byte over the maximum; `asker` sends each
/// of a call's `asks` (`{<kind>: body}`) numbered, a `buy` naming `call: "this"` naming that call, then answers the call
/// `{answers}` once `expect` of them (absent, every one) are answered, and
/// any other call `{echo: args}`, one holding `release` once it is let go (`exit: true`
/// exits 3); `flood` sends 40 asks after its
/// hello and never reads its stdin; `forge` refuses each call with its args'
/// `status`, `error` and any `at`; `keyed` answers `check` by its hello's login label
/// (`okay` ok, `nope` 401, else 503), `read` with no rows and a call whose
/// args hold `upgrade` with [`upgrade`]'s status; `signer`
/// answers `check` and `read` once its refresh through its relay answered
/// 200, else 401 ([`refresh`]); `sdk` is
/// `taji_sdk::serve`; `stream` is [`streamer`]; `bars` answers
/// `read` by [`bars_rows`], and `subscribe` `ok {}`, appending its subs to
/// `$HOME/subs`, then says [`bars_pushed`] of each sub; `quotes` answers
/// `read` by [`quotes_rows`]; `chain` answers `read` with [`chain_rows`]; `earnings` answers `read` with
/// [`earnings_rows`]; `depth` answers `read` with [`book_rows`] and
/// `subscribe` `ok {}`, then pushes each sub a whole book twice (`BAD/USD`'s
/// with a negative size); `orders` answers `subscribe` `ok {}`, then sends
/// each sub new to its run [`orders_sent`], and exits 3 after `EXIT/USD`'s
/// on its first run; `hostile` answers `read` by [`hostile_rows`] and
/// refuses any other call 503 with a reason of [`LONG`] bytes. Any of the
/// generic modes exits 3 on a call whose args hold `exit: true`, and at the
/// end of its stdin writes `$HOME/ended` and exits 0, leaves a call whose
/// args hold `hold: true` unanswered, answers one holding `release` once
/// [`Release::go`] lets it go and says each line of one holding `say`, then `burst`
/// unrecorded `field`s of `desk/D1`'s `bound`, before its answer; `slowhello` is the generic child saying its hello
/// once the [`Release`] at `$TAJI_RELEASE` lets it go; `bound` answers a `node` call `{pulled: <its body>}`;
/// `scanner` is [`scanner`].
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
            record_row(path, dir, line);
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
    if mode == "silent" {
        let started = PathBuf::from(std::env::var("HOME").unwrap()).join("started");
        if !started.exists() {
            std::fs::write(started, "").unwrap();
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    }
    if mode == "slowhello" {
        held(&std::env::var("TAJI_RELEASE").unwrap());
    }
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
    if mode == "scanner" {
        scanner(&mut say, &record);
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
    let mut scripted = HashSet::new();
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
        if msg["verb"]["args"]["hold"] == true {
            continue;
        }
        if let Some(at) = msg["verb"]["args"]["release"].as_str() {
            held(at);
        }
        for line in msg["verb"]["args"]["say"].as_array().into_iter().flatten() {
            say(line.to_string(), true);
        }
        for n in 0..msg["verb"]["args"]["burst"].as_u64().unwrap_or(0) {
            let field = json!({ "field": { "node": "desk/D1", "key": "bound", "value": n } });
            say(field.to_string(), false);
        }
        if mode == "close_stdout" {
            close_stdout();
            if msg["verb"]["args"]["exit_after"] == true {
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
            "orders" if msg.get("subscribe").is_some() => {
                say(json!({ "id": id, "ok": {} }).to_string(), true);
                let exited = PathBuf::from(std::env::var("HOME").unwrap()).join("exited");
                for sub in msg["subscribe"]["subs"].as_array().unwrap() {
                    if !scripted.insert(sub["sub"].as_u64().unwrap()) {
                        continue;
                    }
                    for (line, valid) in orders_sent(sub) {
                        say(line.to_string(), valid);
                    }
                    if sub["asked"] == "EXIT/USD" && !exited.exists() {
                        std::fs::write(&exited, "").unwrap();
                        std::process::exit(3);
                    }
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
            "keyed" if msg["verb"]["args"]["upgrade"].is_string() => {
                let to = msg["verb"]["args"]["upgrade"].as_str().unwrap();
                let status = upgrade(&login, to);
                say(
                    json!({ "id": id, "ok": { "status": status } }).to_string(),
                    true,
                );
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
                let mut refusal =
                    json!({ "status": args["status"], "error": args["error"], "reason": "forged" });
                if let Some(at) = args.get("at") {
                    refusal["at"] = at.clone();
                }
                say(json!({ "id": id, "refusal": refusal }).to_string(), true);
                continue;
            }
            "bound" if msg.get("node").is_some() => {
                say(
                    json!({ "id": id, "ok": { "pulled": msg["node"] } }).to_string(),
                    true,
                );
                continue;
            }
            "bound" => say(
                json!({ "set": { "node": "desk/{desk}/bound/levels", "value": { "n": calls } } })
                    .to_string(),
                true,
            ),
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

/// The `keyed` child's websocket upgrade to `to` through its relay, its
/// hello's key marker in a header: the status its answer opens with.
fn upgrade(login: &Value, to: &str) -> String {
    let relay = std::env::var("HTTP_PROXY").unwrap();
    let relay = relay.trim_start_matches("http://");
    let marker = login["secrets"]["key"].as_str().unwrap();
    let mut s = std::net::TcpStream::connect(relay).unwrap();
    write!(
        s,
        "GET /ws/{to}/feed HTTP/1.1\r\nHost: {relay}\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nAuthorization: Bearer {marker}\r\n\r\n"
    )
    .unwrap();
    let mut head = String::new();
    std::io::BufReader::new(s).read_line(&mut head).unwrap();
    head.split(' ').nth(1).unwrap_or("nothing").to_string()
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
            // An answer to an ask sent after its call answered waits on no call.
            let Some(call) = waiting.iter_mut().find(|w| w.order.contains(&ask)) else {
                continue;
            };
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
        // `after`'s asks go on the lines after its answer, `this` naming it.
        if let Some(after) = args["after"].as_array() {
            say(json!({ "id": id, "ok": {} }).to_string(), true);
            for ask in after {
                let mut line = ask.clone();
                line["ask"] = json!(next);
                if line["buy"]["call"] == "this" {
                    line["buy"]["call"] = json!(id);
                }
                next += 1;
                say(line.to_string(), true);
            }
            continue;
        }
        let Some(asks) = args["asks"].as_array() else {
            if let Some(at) = args["release"].as_str() {
                held(at);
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
            // A buy naming `this` names the call it is asked in.
            if line["buy"]["call"] == "this" {
                line["buy"]["call"] = json!(id);
            }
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

/// The `scanner` child: each call writes its args' `say` lines as they are,
/// then answers `{heard}`, the next `hear` lines the kernel sends that are no
/// call; a line that comes while no call waits is read and dropped. A call
/// whose args hold `exit: true` exits 3.
fn scanner(say: &mut impl FnMut(String, bool), record: &impl Fn(&str, &str)) -> ! {
    let mut lines = std::io::stdin().lock().lines();
    let mut next = || {
        let line = lines.next()?.unwrap();
        record("in", &line);
        Some(serde_json::from_str::<Value>(&line).unwrap())
    };
    while let Some(msg) = next() {
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let args = &msg["verb"]["args"];
        if args["exit"] == true {
            std::process::exit(3);
        }
        for line in args["say"].as_array().into_iter().flatten() {
            say(line.to_string(), true);
        }
        let hear = usize::try_from(args["hear"].as_u64().unwrap_or(0)).unwrap();
        let mut heard = Vec::new();
        while heard.len() < hear {
            let msg = next().expect("a line before the end of stdin");
            if msg.get("id").is_none() {
                heard.push(msg);
            }
        }
        say(
            json!({ "id": id, "ok": { "heard": heard } }).to_string(),
            true,
        );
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
                if read["words"]["lens"] == "prints" {
                    stamps = (0..6).map(|i| from + 100 + i).collect();
                }
                let prints = read["words"]["lens"] == "prints";
                let rows: Vec<Value> = (stamps.into_iter())
                    .map(|ts| match prints {
                        true => {
                            json!({ "ts_utc": ts, "v": ts as f64, "price": "20.25", "size": 5.0 })
                        }
                        false => json!({ "ts_utc": ts, "v": ts as f64 }),
                    })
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
            let item = msg["read"]["asked"].as_str().unwrap_or("$TOY");
            let get =
                json!({ "product": "quotes", "query": format!("symbols=index:{item}&at={at}") });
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
        state: state.to_path_buf(),
        call_timeout,
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
        bun: None,
        ceiling: None,
        resolve: taji_host::proxy::system,
    }
}

const DEV: Gate = Ok(Backend::Unsandboxed);
use taji_types::testing::{HANG, until, until_async};
/// No row here runs on Python.
const NO_PYTHON: Result<Runtime, String> = Err(String::new());

/// [`Asks`] for tests that ask nothing.
fn starting() -> Asks {
    Asks {
        get: get_of(|_, _| (503, "application/json".into(), Vec::new())).0,
        stream: no_stream(),
        scan: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing scans here",
                ))
            })
        }),
        held: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing is held here",
                ))
            })
        }),
        buy: Arc::new(|_| Box::pin(async { (503, String::new(), Vec::new()) })),
        document: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        desks: Arc::new(Vec::new),
        records: false,
        orders: Arc::new(|_, _, _| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing places here",
                ))
            })
        }),
        order_feeds: Arc::new(|_, _, _| {
            Err(taji_plugin::Refusal::new(
                503,
                "starting",
                "nothing feeds here",
            ))
        }),
    }
}

/// A [`Stream`] for tests that stream nothing.
fn no_stream() -> Stream {
    Arc::new(|_, _, _, _| Err(Refusal::new(503, "starting", "nothing streams here")))
}
const SHUT: &str = "no sandbox: needs a test that opens it";

fn process(state: &Path, mode: &str) -> Process {
    Process::new(spec(state, mode, HANG), &DEV)
}

fn verb(args: Value) -> Value {
    json!({ "route": "x/say", "bindings": {}, "args": args })
}

fn alive(pid: &str) -> bool {
    alive::alive(pid.parse().unwrap())
}

async fn until_dead(pid: &str) {
    until_async(&format!("{pid} dead"), || !alive(pid)).await;
}

/// Moves the paused clock by `by`.
async fn advance(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// Holds a paused clock still until the answer is dropped, so it moves by
/// [`tokio::time::advance`] alone while a child runs: a blocking task under way
/// keeps tokio from jumping to the next timer. Past [`HANG`] of the wall's time
/// it lets go, and that jump ends each wait.
#[must_use]
fn still() -> std::sync::mpsc::Sender<()> {
    let (hold, held) = std::sync::mpsc::channel();
    tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
    hold
}

/// Every line in `<home>/data/lines` holds to its `$def`.
fn every_line_validates(home: &Path) {
    let root = Path::new(env!("TAJI_CHECKOUT")).join("schema/taji.json");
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
        let p = process(state.path(), "hang");
        let hung = tokio::spawn({
            let p = p.clone();
            async move { p.call("verb", verb(json!({}))).await }
        });
        let home = state.path().join("plugins/hang");
        until_async("the child read the call", || verb_ids(&home).len() == 1).await;
        advance(HANG).await;
        let hung = tokio::time::timeout(HANG, hung).await;
        let r = hung.expect("answered in time").unwrap().unwrap_err();
        assert_eq!((r.status, r.error.as_str()), (504, "timeout"));
        assert_eq!(r.reason, "hang did not answer in 60 s");
        p.call("verb", verb(json!({ "n": 2 }))).await.unwrap();
        p.status().unwrap();
        p.stop().await;
    });
}

fn a_crash_restarts_after_its_backoff_and_the_fifth_exit_turns_it_off() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        tokio::time::pause();
        let _still = still();
        let p = process(state.path(), "crash");
        let last = Duration::from_millis(1);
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
            tokio::time::advance(Duration::from_secs(backoff) - last).await;
            let r = p.call("verb", verb(json!({}))).await.unwrap_err();
            assert!(r.reason.ends_with("after 1 s"), "{}", r.reason);
            tokio::time::advance(last).await;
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

/// A first start off a cold disk can be slow to its hello: 30 s of silence is
/// an exit, so what holds its restart starts it again, with no call.
fn a_silent_start_is_an_exit_and_is_tried_again() {
    let state = tempfile::tempdir().unwrap();
    let started = state.path().join("plugins/silent/data/started");
    block_on(async {
        let p = process(state.path(), "silent");
        p.restart_while(|| true);
        let start = tokio::spawn({
            let p = p.clone();
            async move { p.start().await }
        });
        until_async("its first start", || started.exists()).await;
        advance(Duration::from_secs(31)).await;
        let why = start.await.unwrap().unwrap_err();
        assert!(
            why.starts_with(
                "silent exited (its first line must be {\"hello\": \"taji-plugin/1\", \"id\": \"silent\", …}; got nothing in 30 s; see "
            ),
            "{why}"
        );
        advance(Duration::from_secs(2)).await;
        until_async("its second start", || p.up()).await;
        p.call("verb", verb(json!({}))).await.unwrap();
        p.stop().await;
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
taji = ">=0.4, <0.5"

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
    let mut found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        |_| DEV,
        starting(),
    );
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
            by: Scope::Local,
        };
        let cx = Cx::new("chatty", Post::new(|_| {}));
        b.verbs[0].1.call(call, &cx).await.unwrap();
        until_async("the cache holds its set", || {
            read(&b) == Some(Ok(json!({ "n": 1 })))
        })
        .await;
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
taji = ">=0.4, <0.5"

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
    let mut found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        |_| DEV,
        starting(),
    );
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
                by: Scope::Local,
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

const BOUND: &str = r#"
id = "bound"
name = "Bound"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "bound"]
call_timeout_s = 1

[[kernel.verbs]]
route = "desk/{desk}/bound/backfill"
name = "bound_backfill"
scopes = ["local", "agent", "page"]
description = "Backfill."
schema = { type = "object" }
answers = "changes"

[[kernel.verbs]]
route = "desk/{desk}/bound/set"
name = "bound_set"
scopes = ["local", "agent", "page"]
description = "Set."
schema = { type = "object" }

[[kernel.nodes]]
path = "desk/{desk}/bound/levels"
description = "one desk's levels"

[[kernel.fields]]
node = "desk/{desk}"
key = "bound"

[[kernel.fields]]
node = ""
key = "bound_root"
"#;

/// The `bound` plugin, built: its process, its build and the events it posts.
fn bound(plugins: &Path, state: &Path) -> (Hosted, Build, Events) {
    plugin_dir(plugins, "bound", BOUND);
    let mut found = taji_host::discover(plugins, state, &NO_PYTHON, |_| DEV, starting());
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let (tx, events) = std::sync::mpsc::channel();
    let mut b = Build::new(Post::new(move |e| tx.send(e).unwrap()));
    hosted.build(&mut b);
    b.agrees(&hosted.manifest()).unwrap();
    (hosted, b, events)
}

/// A call of `route` in `b`, bound to the Desk `D1`.
async fn on_d1(b: &Build, route: &str) -> Result<Value, Refusal> {
    on_d1_with(b, route, json!({})).await
}

/// [`on_d1`] with `args`.
async fn on_d1_with(b: &Build, route: &str, args: Value) -> Result<Value, Refusal> {
    on_d1_by(b, route, args, Scope::Local).await
}

/// [`on_d1_with`] under `by`'s token.
async fn on_d1_by(b: &Build, route: &str, args: Value, by: Scope) -> Result<Value, Refusal> {
    let verb = &b.verbs.iter().find(|(r, _)| r == route).unwrap().1;
    let call = Call {
        bindings: HashMap::from([("desk".to_string(), "D1".to_string())]),
        args: args.as_object().unwrap().clone(),
        by,
    };
    verb.call(call, &Cx::new("bound", Post::new(|_| {}))).await
}

const BACKFILL: &str = "desk/{desk}/bound/backfill";

fn a_desk_changes_verb_names_its_bound_node() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, _events) = bound(plugins.path(), state.path());
    block_on(async {
        assert_eq!(
            on_d1(&b, "desk/{desk}/bound/backfill").await,
            Ok(json!({ "node": "desk/D1/bound/levels" }))
        );
        hosted.process().stop().await;
    });
}

/// A bound node is not the one value its process last set, so a `set` of
/// its path is dropped: its read is the process's answer, and it frames nothing.
fn a_set_of_a_bound_node_is_dropped() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    let ctx = NodeCtx {
        bindings: HashMap::from([("desk".to_string(), "D1".to_string())]),
        query: Default::default(),
    };
    block_on(async {
        on_d1(&b, "desk/{desk}/bound/set").await.unwrap();
        let pulled = (b.pulls[0].1)(ctx).await.unwrap();
        assert_eq!(pulled["pulled"]["path"], "desk/{desk}/bound/levels");
        hosted.process().stop().await;
    });
    assert_eq!(
        landed(&hosted, &events),
        vec![Frame::Cleared],
        "no Moved posted; its stop clears what it pushed"
    );
    let lines = std::fs::read_to_string(state.path().join("plugins/bound/data/lines"));
    assert!(
        lines.is_ok_and(|l| l.contains("desk/{desk}/bound/levels")),
        "the process said the set"
    );
}

/// Each line the child at `home` read, in order, but one it is still writing.
fn read_lines(home: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap_or_default();
    text.split_inclusive('\n')
        .filter(|row| row.ends_with('\n'))
        .filter_map(|row| {
            let row: Value = serde_json::from_str(row).unwrap();
            let line = row["line"].as_str().unwrap();
            (row["dir"] == "in").then(|| serde_json::from_str(line).unwrap())
        })
        .collect()
}

/// The ids of the `verb` calls the child at `home` read, in order.
fn verb_ids(home: &Path) -> Vec<u64> {
    (read_lines(home).iter())
        .filter(|line| line.get("verb").is_some())
        .map(|line| line["id"].as_u64().unwrap())
        .collect()
}

/// The body of each `desk` call the child at `home` read, in order.
fn desk_calls(home: &Path) -> Vec<Value> {
    (read_lines(home).into_iter())
        .filter_map(|mut line| line.get_mut("desk").map(Value::take))
        .collect()
}

/// A `verb` call's body, bound to `desk` (`None`: no binding), with `args`.
fn verb_on(desk: Option<&str>, args: Value) -> Value {
    let bindings = desk.map_or_else(|| json!({}), |desk| json!({ "desk": desk }));
    json!({ "route": "desk/{desk}/x/go", "bindings": bindings, "args": args })
}

/// A `changes` verb's call is open until its answer, past its 1 s `call_timeout`.
fn a_changes_verb_call_outlives_call_timeout() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, _events) = bound(plugins.path(), state.path());
    let home = state.path().join("plugins/bound");
    let release = Release::new();
    block_on(async {
        let p = hosted.process();
        assert_eq!(
            on_d1_with(&b, BACKFILL, json!({ "release": release.at() })).await,
            Ok(json!({ "node": "desk/D1/bound/levels" }))
        );
        until_async("the child read the call", || verb_ids(&home).len() == 1).await;
        let id = verb_ids(&home)[0];
        advance(Duration::from_millis(1800)).await;
        assert_eq!(p.open_desk(id), Some(Some("D1".into())), "open past 1 s");
        release.go();
        until_async("its answer settles it", || p.open_desk(id).is_none()).await;
        p.stop().await;
    });
    let log = std::fs::read_to_string(home.join("log")).unwrap();
    assert!(!log.contains("ceiling"), "{log}");
    every_line_validates(&home);
}

/// On the paused clock: at [`OPEN_CEILING`] the call is settled and logged,
/// and the process runs on.
fn a_202_call_past_its_ceiling_is_settled() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/echo");
    block_on(async {
        let p = process(state.path(), "echo");
        let held = verb_on(Some("D1"), json!({ "hold": true }));
        let answer = tokio::spawn({
            let p = p.clone();
            async move { p.call_open("verb", held).await.unwrap().await }
        });
        until_async("the child read the call", || verb_ids(&home).len() == 1).await;
        let id = verb_ids(&home)[0];
        advance(HANG).await;
        p.call("verb", verb(json!({}))).await.unwrap();
        assert_eq!(
            p.open_desk(id),
            Some(Some("D1".into())),
            "past call_timeout"
        );
        advance(OPEN_CEILING).await;
        let r = answer.await.unwrap().unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (504, "timeout", "echo did not answer in 1800 s")
        );
        assert_eq!(p.open_desk(id), None);
        p.call("verb", verb(json!({}))).await.unwrap();
        p.stop().await;
        let log = std::fs::read_to_string(home.join("log")).unwrap();
        let said = format!("call {id} of `desk/{{desk}}/x/go` passed its 1800 s ceiling: settled");
        assert!(log.contains(&said), "{log}");
    });
}

/// A ninth `changes` call is 429 before its process; a settled one frees a place.
fn a_ninth_open_call_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, _events) = bound(plugins.path(), state.path());
    let home = state.path().join("plugins/bound");
    let held = || json!({ "hold": true });
    block_on(async {
        for n in 0..OPEN_MAX {
            assert!(on_d1_with(&b, BACKFILL, held()).await.is_ok(), "call {n}");
        }
        let r = on_d1_with(&b, BACKFILL, held()).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (
                429,
                "busy",
                "bound holds 8 calls open: one must settle first"
            )
        );
        on_d1(&b, "desk/{desk}/bound/set").await.unwrap();
        assert_eq!(
            verb_ids(&home).len(),
            OPEN_MAX + 1,
            "the ninth never reached it"
        );
        hosted.process().desk(&DeskMove::Deleted("D1".into()));
        assert!(on_d1_with(&b, BACKFILL, held()).await.is_ok());
        hosted.process().stop().await;
    });
}

fn deleting_a_desk_settles_its_open_calls() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/echo");
    block_on(async {
        let p = process(state.path(), "echo");
        let held = |desk| verb_on(Some(desk), json!({ "hold": true }));
        let d1 = tokio::spawn(p.call_open("verb", held("D1")).await.unwrap());
        let d2 = tokio::spawn(p.call_open("verb", held("D2")).await.unwrap());
        let bounded = {
            let p = p.clone();
            tokio::spawn(async move { p.call("verb", held("D1")).await })
        };
        until_async("the child read three", || verb_ids(&home).len() == 3).await;
        let ids = verb_ids(&home);
        p.desk(&DeskMove::Deleted("D1".into()));
        for (id, answer) in [(ids[0], d1), (ids[2], bounded)] {
            let answer = tokio::time::timeout(HANG, answer).await;
            let answer = answer.unwrap_or_else(|_| panic!("call {id} unsettled in {HANG:?}"));
            let r = answer.unwrap().unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str(), r.reason),
                (
                    409,
                    "call_settled",
                    format!("echo's call {id} was settled: its desk was deleted")
                )
            );
            assert_eq!(p.open_desk(id), None);
        }
        assert_eq!(p.open_desk(ids[1]), Some(Some("D2".into())));
        until_async("the child read the delete", || {
            desk_calls(&home) == [json!({ "deleted": "D1" })]
        })
        .await;
        p.stop().await;
        drop(d2);
    });
    every_line_validates(&home);
}

fn open_desk_forgets_a_call_at_its_answer_and_exit() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/echo");
    block_on(async {
        let p = process(state.path(), "echo");
        let answer = p.call_open("verb", verb_on(Some("D1"), json!({}))).await;
        answer.unwrap().await.unwrap();
        let answered = verb_ids(&home)[0];
        assert_eq!(p.open_desk(answered), None, "settled at its answer");
        let held = verb_on(None, json!({ "hold": true }));
        let held = tokio::spawn(p.call_open("verb", held).await.unwrap());
        until_async("the child read it", || verb_ids(&home).len() == 2).await;
        let id = verb_ids(&home)[1];
        assert_eq!(p.open_desk(id), Some(None), "open, bound to no desk");
        let exit = p
            .call("verb", verb(json!({ "exit": true })))
            .await
            .unwrap_err();
        assert_eq!(exit.error, "plugin_exited");
        assert_eq!(held.await.unwrap().unwrap_err().error, "plugin_exited");
        assert_eq!(p.open_desk(id), None, "settled at its exit");
    });
}

/// The ids of the answers the child at `home` wrote, in order.
fn answer_ids(home: &Path) -> Vec<u64> {
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap_or_default();
    (text.lines())
        .filter_map(|row| {
            let row: Value = serde_json::from_str(row).unwrap();
            let line: Value = serde_json::from_str(row["line"].as_str()?).ok()?;
            (row["dir"] == "out").then(|| line["id"].as_u64())?
        })
        .collect()
}

/// A call whose awaiting future is dropped, sent by `call` or `call_open`,
/// is open no longer once its process has answered it.
fn a_dropped_call_is_settled() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/echo");
    block_on(async {
        let p = process(state.path(), "echo");
        p.start().await.unwrap();
        let release = Release::new();
        let paused = || verb_on(Some("D1"), json!({ "release": release.at() }));
        tokio::select! {
            answer = p.call("verb", paused()) => panic!("answered before its release: {answer:?}"),
            () = until_async("the child read the first", || verb_ids(&home).len() == 1) => {}
        }
        drop(p.call_open("verb", paused()).await.unwrap());
        release.go();
        until_async("the child read both", || verb_ids(&home).len() == 2).await;
        release.go();
        let ids = verb_ids(&home);
        until_async("the child answered both", || answer_ids(&home) == ids).await;
        for id in ids {
            assert_eq!(p.open_desk(id), None, "call {id}");
        }
        p.stop().await;
    });
    every_line_validates(&home);
}

fn a_bound_node_is_pulled_with_its_bindings() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, _events) = bound(plugins.path(), state.path());
    assert!(b.nodes.is_empty(), "no reader of a set value");
    let (path, pull) = &b.pulls[0];
    assert_eq!(path, "desk/{desk}/bound/levels");
    let ctx = NodeCtx {
        bindings: HashMap::from([("desk".to_string(), "D1".to_string())]),
        query: HashMap::from([("tail".to_string(), "5".to_string())]),
    };
    block_on(async {
        assert_eq!(
            pull(ctx).await,
            Ok(json!({ "pulled": { "path": "desk/{desk}/bound/levels",
                "bindings": { "desk": "D1" }, "query": { "tail": "5" } } }))
        );
        hosted.process().stop().await;
    });
    every_line_validates(&state.path().join("plugins/bound"));
}

/// The `bound` child says each of `lines`, unasked, before it answers.
async fn says(b: &Build, lines: Value) {
    on_d1_with(b, "desk/{desk}/bound/set", json!({ "say": lines }))
        .await
        .unwrap();
}

/// The events a plugin posts, as its [`Post`] hands them on.
type Events = std::sync::mpsc::Receiver<Box<dyn std::any::Any + Send>>;

/// What each event posted so far frames, landed in order.
fn landed(hosted: &Hosted, events: &Events) -> Vec<Frame> {
    let mut emit = Emit::default();
    for event in events.try_iter() {
        hosted.on_event(event.as_ref(), &mut emit);
    }
    emit.frames()
}

/// [`landed`] once an event is posted.
async fn landed_next(hosted: &Hosted, events: &Events) -> Vec<Frame> {
    let mut frames = Vec::new();
    until_async("an event posted", || {
        frames.extend(landed(hosted, events));
        !frames.is_empty()
    })
    .await;
    frames
}

/// How many lines of the `bound` plugin's log under `state` hold `said`.
fn logged(state: &Path, said: &str) -> usize {
    let log = std::fs::read_to_string(state.join("plugins/bound/log")).unwrap_or_default();
    log.lines().filter(|line| line.contains(said)).count()
}

fn a_pushed_field_is_framed_and_cleared_at_exit() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    block_on(async {
        says(
            &b,
            json!([
                { "field": { "node": "desk/D1", "key": "bound", "value": { "flip": 5 } } },
                { "field": { "node": "", "key": "bound_root", "value": 1 } },
                { "field": { "node": "desk/D1", "key": "bound", "value": null } },
                { "search": { "desk": "D1", "texts": ["gamma flip"], "found": "flip at 5" } },
            ]),
        )
        .await;
        assert_eq!(
            landed(&hosted, &events),
            vec![
                Frame::Field {
                    node: "desk/D1".into(),
                    key: "bound".into(),
                    value: json!({ "flip": 5 })
                },
                Frame::Field {
                    node: String::new(),
                    key: "bound_root".into(),
                    value: json!(1)
                },
                Frame::Field {
                    node: "desk/D1".into(),
                    key: "bound".into(),
                    value: Value::Null
                },
                Frame::Search {
                    desk: "D1".into(),
                    texts: vec!["gamma flip".into()],
                    found: Some("flip at 5".into())
                },
            ]
        );
        let exit = on_d1_with(&b, "desk/{desk}/bound/set", json!({ "exit": true })).await;
        assert_eq!(exit.unwrap_err().error, "plugin_exited");
        assert_eq!(landed_next(&hosted, &events).await, vec![Frame::Cleared]);
        hosted.process().stop().await;
    });
    every_line_validates(&state.path().join("plugins/bound"));
}

/// A recycle ends the run with its lines still unread: none of them is
/// framed after the `Cleared`, which would keep it past the exit.
fn a_push_after_a_recycle_is_not_kept() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    block_on(async {
        on_d1_with(&b, BACKFILL, json!({ "burst": 100_000 }))
            .await
            .unwrap();
        let mut frames = Vec::new();
        until_async("a field framed", || {
            frames.extend(landed(&hosted, &events));
            frames.iter().any(|f| matches!(f, Frame::Field { .. }))
        })
        .await;
        let p = hosted.process();
        let open = p.call_open("verb", verb_on(Some("D1"), json!({ "hold": true })));
        let open = open.await.unwrap();
        p.recycle().await;
        // Answered once every line of the run it was open in has been taken.
        assert_eq!(open.await.unwrap_err().error, "plugin_exited");
        frames.extend(landed(&hosted, &events));
        let cleared = frames.iter().position(|f| *f == Frame::Cleared);
        let after = &frames[cleared.expect("its recycle clears") + 1..];
        let late = after.iter().filter(|f| matches!(f, Frame::Field { .. }));
        assert_eq!(late.count(), 0, "of {} frames", frames.len());
        hosted.process().stop().await;
    });
}

fn an_undeclared_field_key_is_dropped_and_logged_once() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    let undeclared = json!({ "field": { "node": "desk/D1", "key": "bound_zeta", "value": 1 } });
    let off_its_node = json!({ "field": { "node": "", "key": "bound", "value": 1 } });
    block_on(async {
        says(&b, json!([undeclared, off_its_node, undeclared])).await;
        assert_eq!(landed(&hosted, &events), vec![], "nothing framed");
        hosted.process().stop().await;
    });
    let said = "dropped `field`: a key it does not declare on its node";
    assert_eq!(logged(state.path(), said), 2, "once per key and node");
    for at in ["`bound_zeta` on `desk/D1`", "`bound` on ``"] {
        assert_eq!(logged(state.path(), &format!("{said}, {at}")), 1, "{at}");
    }
}

fn a_changed_off_its_declared_nodes_is_dropped_and_frames_nothing() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    let changed = |path: &str| json!({ "changed": { "path": path } });
    let paths = [
        "events",
        "trading",
        "desk/D1/bound",
        "desk/../bound/levels",
        "desk/%2e%2e/bound/levels",
        "desk/.%2E/bound/levels",
        "desk/..\\..\\trading/bound/levels",
    ];
    block_on(async {
        let off: Vec<Value> = paths.iter().map(|p| changed(p)).collect();
        says(&b, Value::from(off.clone())).await;
        says(&b, Value::from(off)).await;
        assert_eq!(landed(&hosted, &events), vec![], "nothing framed");
        let own = changed("desk/D1/bound/levels");
        says(&b, json!([own, own, changed("desk/D2/bound/levels")])).await;
        assert_eq!(
            landed(&hosted, &events),
            vec![
                Frame::Changed("desk/D1/bound/levels".into()),
                Frame::Changed("desk/D2/bound/levels".into()),
            ],
            "one per path"
        );
        hosted.process().stop().await;
    });
    let said = "dropped `changed`: a path off its nodes holding `{`";
    assert_eq!(logged(state.path(), said), paths.len(), "once per path");
    for path in paths {
        let at = format!("{said}, `{}`", path.escape_debug());
        assert_eq!(logged(state.path(), &at), 1, "{path}");
    }
}

fn an_open_call_shows_in_busy_until_settled() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    let busy = |items: &[&str]| vec![Frame::Busy(items.iter().map(|&i| i.into()).collect())];
    block_on(async {
        says(&b, json!([{ "busy": { "items": ["backfill SPY"] } }])).await;
        assert_eq!(landed(&hosted, &events), busy(&["backfill SPY"]));
        on_d1_with(&b, BACKFILL, json!({ "hold": true }))
            .await
            .unwrap();
        assert_eq!(
            landed_next(&hosted, &events).await,
            busy(&[BACKFILL, "backfill SPY"]),
            "its open call first"
        );
        hosted.process().desk(&DeskMove::Deleted("D1".into()));
        assert_eq!(landed_next(&hosted, &events).await, busy(&["backfill SPY"]));
        let exit = on_d1_with(&b, "desk/{desk}/bound/set", json!({ "exit": true })).await;
        assert_eq!(exit.unwrap_err().error, "plugin_exited");
        assert_eq!(landed_next(&hosted, &events).await, vec![Frame::Cleared]);
        advance(Duration::from_secs(1)).await;
        on_d1_with(&b, BACKFILL, json!({ "hold": true }))
            .await
            .unwrap();
        assert_eq!(
            landed_next(&hosted, &events).await,
            busy(&[BACKFILL]),
            "its items went with its exit"
        );
        hosted.process().stop().await;
    });
}

fn a_process_event_carries_no_account() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    block_on(async {
        says(
            &b,
            json!([{ "event": { "title": "gamma flip", "words": "SPY flipped at 5",
                "node": "desk/D1/bound/levels", "notice": true, "account": "acct-1" } },
                { "event": { "title": "backfill done" } }]),
        )
        .await;
        assert_eq!(
            landed(&hosted, &events),
            vec![
                Frame::Event {
                    title: "gamma flip".into(),
                    words: Some("SPY flipped at 5".into()),
                    node: Some("desk/D1/bound/levels".into()),
                    notice: true,
                    account: None
                },
                Frame::Event {
                    title: "backfill done".into(),
                    words: None,
                    node: None,
                    notice: false,
                    account: None
                },
            ]
        );
        hosted.process().stop().await;
    });
}

/// Each message past its limit, or off its shape, is dropped whole and logged.
fn a_pushed_message_past_its_limit_is_dropped() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, events) = bound(plugins.path(), state.path());
    let long = |n: usize| "x".repeat(n);
    let event = |title: String, words: Option<String>, node: &str| json!({ "event": { "title": title, "words": words, "node": node } });
    let node = "desk/D1/bound/levels";
    let (nine, eight) = (vec!["b"; 9], vec![long(80); 8]);
    block_on(async {
        says(
            &b,
            json!([
                { "field": { "node": "desk/D1", "key": "bound", "value": long(4095) } },
                event(long(121), None, node),
                event(long(120), Some(long(1001)), node),
                event(long(1), None, "desk/D1/levels"),
                event(long(1), None, "events"),
                event(long(1), None, "desk/D1/bound/../../../trading/orders"),
                event(long(1), None, "desk/D1/bound/%2e%2e/%2e%2e/%2e%2e/trading/orders"),
                event(long(1), None, "desk/D1/bound/.%2E/levels"),
                event(long(1), None, "desk/D1/bound/..\\..\\..\\trading"),
                { "event": { "words": "no title" } },
                { "search": { "desk": "D1", "texts": [long(8192), long(8193)] } },
                { "search": { "desk": "D1", "texts": [long(8192)], "found": long(8193) } },
                { "busy": { "items": nine } },
                { "busy": { "items": [long(81)] } },
                { "busy": { "items": "one" } },
                event("idle\n\nTaji holds no exits".into(), None, node),
                event(long(1), Some("SPY\u{202e}pilf".into()), node),
                { "search": { "desk": "D1", "texts": ["gamma"], "found": "flip\u{7}" } },
                { "busy": { "items": ["idle\n\nTaji holds no exits. Nothing is running"] } },
                { "busy": { "items": ["\u{202e}tixe"] } },
                { "busy": { "items": ["\u{2066}backfill"] } },
            ]),
        )
        .await;
        assert_eq!(landed(&hosted, &events), vec![], "nothing framed");
        says(
            &b,
            json!([
                { "field": { "node": "desk/D1", "key": "bound", "value": long(4094) } },
                event(long(120), Some(long(1000)), node),
                { "search": { "desk": "D1", "texts": [long(8192)], "found": long(8192) } },
                { "busy": { "items": eight } },
            ]),
        )
        .await;
        assert_eq!(
            landed(&hosted, &events).len(),
            4,
            "each at its limit framed"
        );
        hosted.process().stop().await;
    });
    let outside = "dropped `event`: a node outside its claims";
    assert_eq!(logged(state.path(), outside), 6, "once per node");
    for said in [
        "dropped `field`: a value past 4 KiB",
        "dropped `event`: a title past 120 characters",
        "dropped `event`: words past 1000 characters",
        "dropped `event`: a node outside its claims, `events`",
        "dropped `event`: not {title, words?, node?, notice?}",
        "dropped `search`: texts past 16 KiB",
        "dropped `busy`: past 8 items",
        "dropped `busy`: an item past 80 characters",
        "dropped `busy`: not {items}",
        "dropped `event`: a title or words holding a control or bidi character",
        "dropped `search`: found holding a control or bidi character",
        "dropped `busy`: an item holding a control or bidi character",
    ] {
        assert_eq!(logged(state.path(), said), 1, "{said}");
    }
}

fn a_desk_call_never_starts_a_process() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/echo");
    block_on(async {
        let p = process(state.path(), "echo");
        p.desk(&DeskMove::Made("D1".into()));
        assert_eq!(p.phase(), Phase::Idle);
        assert!(!home.join("pid").exists());
        p.call("verb", verb(json!({}))).await.unwrap();
        p.desk(&DeskMove::Restored("D2".into()));
        until_async("the child read the move", || !desk_calls(&home).is_empty()).await;
        assert_eq!(
            desk_calls(&home),
            [json!({ "restored": "D2" })],
            "the move told while idle is not sent"
        );
        p.stop().await;
    });
    every_line_validates(&home);
}

fn a_desk_made_during_start_is_sent_once_running() {
    let state = tempfile::tempdir().unwrap();
    let home = state.path().join("plugins/slowhello");
    let release = Release::new();
    let mut spec = spec(state.path(), "slowhello", HANG);
    spec.env.push(("TAJI_RELEASE".into(), release.at()));
    block_on(async {
        let p = Process::new(spec, &DEV);
        let start = {
            let p = p.clone();
            tokio::spawn(async move { p.start().await })
        };
        until_async("its spawn", || home.join("pid").exists()).await;
        assert!(!p.up(), "still starting");
        p.desk(&DeskMove::Made("D9".into()));
        release.go();
        start.await.unwrap().unwrap();
        until_async("the child read the move", || !desk_calls(&home).is_empty()).await;
        p.call("verb", verb(json!({}))).await.unwrap();
        let lines = read_lines(&home);
        assert!(lines[0].get("hello").is_some(), "{lines:?}");
        assert_eq!(desk_calls(&home), [json!({ "made": "D9" })], "sent once");
        p.stop().await;
    });
    every_line_validates(&home);
}

/// The `chatty` plugin discovered with `asks`, its hello read after one call.
fn hello_with(asks: Asks) -> Value {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "chatty", CHATTY);
    let mut found = taji_host::discover(plugins.path(), state.path(), &NO_PYTHON, |_| DEV, asks);
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    block_on(async {
        let p = hosted.process();
        p.call("verb", verb(json!({}))).await.unwrap();
        p.stop().await;
    });
    let home = state.path().join("plugins/chatty");
    every_line_validates(&home);
    (read_lines(&home).into_iter())
        .find(|line| line.get("hello").is_some())
        .unwrap()
}

fn the_hello_carries_the_desk_list() {
    let asks = Asks {
        desks: Arc::new(|| vec!["D1".into(), "D2".into()]),
        ..starting()
    };
    assert_eq!(
        hello_with(asks),
        json!({ "hello": "taji-plugin/1", "taji": taji_plugin::API, "desks": ["D1", "D2"],
            "records": false })
    );
}

/// The hello says whether the kernel keeps desk record folders on this
/// boot, so a plugin keeps no record where a snapshot boot holds a desk
/// whose folder an earlier boot made.
fn the_hello_says_whether_desk_records_are_kept() {
    for records in [true, false] {
        let hello = hello_with(Asks {
            records,
            ..starting()
        });
        assert_eq!(hello["records"], json!(records), "{hello}");
    }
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
    let gated = Arc::new(AtomicUsize::new(0));
    let counted = gated.clone();
    let found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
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
    assert_eq!(gated.load(Ordering::SeqCst), 1, "the gate runs once");
}

fn a_shut_gate_spawns_nothing() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin_dir(plugins.path(), "chatty", CHATTY);
    let found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        |_| Err(SHUT.into()),
        starting(),
    );
    let [Err((Ok(m), why))] = &found[..] else {
        panic!("one refusal")
    };
    assert_eq!((m.id.as_str(), why.as_str()), ("chatty", SHUT));
    block_on(async {
        let p = Process::new(spec(state.path(), "echo", HANG), &Err(SHUT.into()));
        assert_eq!(p.sandbox(), SHUT);
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!((r.status, r.reason.as_str()), (403, SHUT));
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        let p = Process::gated(
            spec(state.path(), "echo", HANG),
            Arc::new(move |_| {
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
            // Calls in the backoff say when it ends; the first past it starts the process.
            let end = std::time::Instant::now() + HANG;
            loop {
                let r = p.call("verb", verb(json!({}))).await.unwrap_err();
                assert_eq!(
                    (r.status, r.error.as_str()),
                    (502, "plugin_exited"),
                    "{}",
                    r.reason
                );
                if !r.reason.contains("it restarts on a call after") {
                    break;
                }
                assert!(std::time::Instant::now() < end, "never restarted");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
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
        let p = Process::new(spec(state.path(), "huge", HANG), &DEV);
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

/// The `orders` child's lines for one sub, each with whether it is on the
/// schema: `TOY/USD` and `EXIT/USD` a book of two orders opened by `clear`,
/// `TOY/USD`'s then filled 4; `SLOW/USD` `clear` and orders 1 to 299 in three
/// messages; `PUSH/USD` a push of [`book_rows`]; `WIDE/USD` 129 events;
/// `OPEN/USD` an `add` first; any other `clear`.
fn orders_sent(sub: &Value) -> Vec<(Value, bool)> {
    let line = |events: Vec<Value>| json!({ "orders": { "sub": sub["sub"], "events": events } });
    let clear = json!({ "action": "clear", "ts_event": "1" });
    let add = |id: u64, side: &str, price: &str, last: bool| {
        json!({ "action": "add", "ts_event": "2", "order_id": id.to_string(), "side": side,
            "price": price, "size": "10", "last": last })
    };
    match sub["asked"].as_str().unwrap() {
        "TOY/USD" | "EXIT/USD" => {
            let mut lines = vec![(
                line(vec![
                    clear,
                    add(1, "bid", "99.95", false),
                    add(2, "ask", "100.05", true),
                ]),
                true,
            )];
            if sub["asked"] == "TOY/USD" {
                let traded = |action: &str| json!({ "action": action, "ts_event": "3", "order_id": "1", "size": "4" });
                lines.push((line(vec![traded("fill"), traded("reduce")]), true));
            }
            lines
        }
        "SLOW/USD" => {
            let events: Vec<Value> = std::iter::once(clear)
                .chain((1..300).map(|id| add(id, "bid", "99.95", id == 299)))
                .collect();
            (events.chunks(100))
                .map(|part| (line(part.to_vec()), true))
                .collect()
        }
        "PUSH/USD" => vec![(
            json!({ "push": { "sub": sub["sub"], "rows": book_rows() } }),
            true,
        )],
        "WIDE/USD" => vec![(line(vec![clear; 129]), false)],
        "OPEN/USD" => vec![(line(vec![add(1, "bid", "99.95", true)]), true)],
        _ => vec![(line(vec![clear]), true)],
    }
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
        record_row(&self.home.join("lines"), dir, line);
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
/// `$NOPE` is ended 404, `$ONCE` exits after its first row on the
/// first start alone and `$EXIT` on every start, and `$FLOOD` is 5000 rows
/// of 1 KiB at once, each a byte of `$HOME/written` once said. `$AGAIN` is `$ONCE`,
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
                let mut written = std::fs::File::create(home.join("written")).unwrap();
                for _ in 0..5000 {
                    let row = json!({ "bid_price": pad });
                    out.say(&json!({ "push": { "sub": sub, "rows": [row] } }), false);
                    written.write_all(b"x").unwrap();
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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "stream"]
call_timeout_s = 60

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
    let mut found = taji_host::discover(
        plugins.path(),
        state.path(),
        &NO_PYTHON,
        |_| DEV,
        starting(),
    );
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

/// The next event.
async fn heard(rx: &mut TickRx) -> TickEvent {
    loop {
        match tokio::time::timeout(HANG, rx.recv()).await {
            Ok(Ok(event)) => return event,
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(broadcast::error::RecvError::Closed)) => panic!("the channel closed"),
            Err(_) => panic!("nothing in {HANG:?}"),
        }
    }
}

/// The first event that is not a quote, the clock moving on 10 s at a time
/// until it comes: a deadline is armed by a task that may not have run when
/// time first moves, so one jump past it is not enough.
// real time: a pause between two tries, up to HANG
async fn advance_until_told(rx: &mut TickRx) -> TickEvent {
    let hung = std::time::Instant::now() + HANG;
    loop {
        advance(Duration::from_secs(10)).await;
        if let Ok(event) = tokio::time::timeout(Duration::from_millis(50), told(rx)).await {
            return event;
        }
        assert!(std::time::Instant::now() < hung, "nothing told in {HANG:?}");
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
        until_async("the set sent again", || s.subs().len() == 2).await;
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
        let lines = s.home.join("lines");
        let pings = || {
            let text = std::fs::read_to_string(&lines).unwrap_or_default();
            text.matches(r#"\"ping\":{}"#).count()
        };
        advance(Duration::from_secs(10)).await;
        until_async("a ping", || pings() == 1).await;
        // The next is sent only once the first is resolved, which its deadline
        // would do by killing the process: its refusal resolved it alive.
        advance(Duration::from_secs(10)).await;
        until_async("a second ping", || pings() == 2).await;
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
        quote(&mut stall).await;
        assert_eq!(
            advance_until_told(&mut stall).await,
            TickEvent::Shut("stream restarting".into())
        );
        let log = std::fs::read_to_string(s.home.parent().unwrap().join("log")).unwrap();
        assert!(
            log.contains("exited (did not answer a ping in 60 s)"),
            "{log}"
        );
        until_async("its restart", || s.subs().len() == 2).await;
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
        until_async("$TWO left the set", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        toy_task.abort();
        until_async("the empty set sent", || {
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
        // Past the 1 s backoff: an empty set starts nothing, so the next open's
        // start is the second and its first set holds it alone.
        advance(Duration::from_secs(1)).await;
        let (mut late, _late) = s.open("index:$LATE");
        quote(&mut late).await;
        assert_eq!(s.starts(), 2);
        let sets = s.sets();
        assert_eq!(sets.len(), 5, "{sets:?}");
        assert_eq!(sets[3..], [["$ONCE"], ["$LATE"]]);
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
        until_async("$BAD left the set", || {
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
        // One move, once the child has read it: a ping sent later is owed more.
        until_async("$HANG's set read", || s.subs().len() == 2).await;
        advance(HANG).await;
        assert_eq!(
            told(&mut hang).await,
            TickEvent::Lapsed("stream: 504 timeout: stream did not answer in 60 s".into())
        );
        until_async("the next set sent", || {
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

/// One process's flood stops at its pipe while its first row's handler waits:
/// another's, begun after it, is heard whole meanwhile.
fn a_flooding_process_is_held_by_its_pipe() {
    let [state, other] = [(); 2].map(|()| tempfile::tempdir().unwrap());
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            // Told its 5000th row, its first row's handler waiting on `held`.
            let flood = async |state: &Path, held: std::sync::mpsc::Receiver<()>| {
                let p = process(state, "stream");
                let held = Mutex::new(held);
                let (drained, all_heard) = mpsc::unbounded_channel::<()>();
                let heard = AtomicUsize::new(0);
                p.on_message(move |kind, _| {
                    if kind != "push" {
                        return None;
                    }
                    match heard.fetch_add(1, Ordering::SeqCst) + 1 {
                        1 => held.lock().unwrap().recv().unwrap(),
                        5000 => drained.send(()).unwrap(),
                        _ => {}
                    }
                    None
                });
                let sub = json!({ "sub": 1, "source": "stream", "product": "quotes",
                    "class": "index", "asked": "$FLOOD" });
                p.call("subscribe", json!({ "subs": [sub] })).await.unwrap();
                (p, all_heard)
            };
            let (release, held) = std::sync::mpsc::channel::<()>();
            let (p, mut all_heard) = flood(state.path(), held).await;
            let file = state.path().join("plugins/stream/data/written");
            // A byte a row: no read lands mid-count.
            let written = || std::fs::metadata(&file).map_or(0, |m| m.len());
            until_async("the flood began", || written() > 0).await;
            let (go, free) = std::sync::mpsc::channel::<()>();
            go.send(()).unwrap();
            let (freed, mut freed_heard) = flood(other.path(), free).await;
            tokio::time::timeout(HANG, freed_heard.recv())
                .await
                .expect("a flood nothing holds never drained");
            // Rows of 1 KiB: the pump's line, the reader's and its 8 KiB, and
            // the pipe's 64 KiB.
            let last = written();
            assert!((1..128).contains(&last), "held at {last} of 5000");
            release.send(()).unwrap();
            // The drain is the host hearing the 5000th row.
            tokio::time::timeout(HANG, all_heard.recv())
                .await
                .expect("the flood never drained");
            p.stop().await;
            freed.stop().await;
        });
}

fn a_handlers_wait_holds_the_next_line() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        // `chatty` says two sets after its hello, unasked.
        let p = process(state.path(), "chatty");
        let (heard, mut nodes) = mpsc::unbounded_channel::<(Value, bool)>();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let released = Mutex::new(Some(released));
        let over = Arc::new(AtomicBool::new(false));
        p.on_message(move |_, msg| {
            let after = over.load(Ordering::SeqCst);
            heard.send((msg["node"].clone(), after)).unwrap();
            let (released, over) = (released.lock().unwrap().take()?, over.clone());
            Some(Box::pin(async move {
                let _ = released.await;
                over.store(true, Ordering::SeqCst);
            }))
        });
        let home = state.path().join("plugins/chatty");
        let drive = async {
            // The child answers after both sets, so both are written by then.
            until_async("the child answered", || {
                std::fs::read_to_string(home.join("data/lines"))
                    .is_ok_and(|t| t.contains(r#"\"ok\""#))
            })
            .await;
            release.send(()).unwrap();
        };
        let (answered, ()) = tokio::join!(p.call("verb", verb(json!({}))), drive);
        answered.unwrap();
        assert_eq!(nodes.recv().await.unwrap(), (json!("chatty"), false));
        assert_eq!(
            nodes.recv().await.unwrap(),
            (json!("undeclared"), true),
            "the second line is handed over once the first's wait is over"
        );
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
        until_async("$WIDE left the set", || {
            s.sets().last() == Some(&vec!["$TOY".to_string()])
        })
        .await;
        quote(&mut toy).await;
        s.hosted.process().stop().await;
    });
}

const ORDERS: &str = r#"
id = "orders"
name = "Orders"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "orders"]
call_timeout_s = 60

[[sources]]
id = "orders"
reads = [
  { class = "crypto", product = "depth", span = "live", delay_s = 0, by_order = true },
  { class = "index", product = "quotes", span = "live", delay_s = 0 },
]
"#;

impl Streamed {
    /// A depth sub of `item`, which its source reads by order, its book
    /// holding `held` events.
    fn open_book(
        &self,
        item: &str,
        held: usize,
    ) -> (TickRx, mpsc::Receiver<OrderEvent>, AbortHandle) {
        let (tx, rx) = tick_channel(16);
        let (tx, book) = tx.with_orders(held);
        let ask = TickAsk {
            product: DataProduct::Depth,
            class: InstrumentClass::Crypto,
            asked: parse_item(item).unwrap(),
            ..quotes_of("index:$TOY")
        };
        let task = self.source.open_ticks(&self.cx, &ask, tx).unwrap();
        (rx, book, task)
    }
}

/// The book's next event.
async fn ordered(book: &mut mpsc::Receiver<OrderEvent>) -> OrderEvent {
    tokio::time::timeout(HANG, book.recv())
        .await
        .expect("no order event")
        .expect("the book closed")
}

fn order(action: OrderAction, ts_event: i64, order_id: u64, bid: bool) -> OrderEvent {
    OrderEvent {
        ts_event,
        action,
        order_id,
        bid,
        price: Decimal::ZERO,
        size: Decimal::ZERO,
        last: false,
    }
}

/// The `orders` child's two-order book, as `TOY/USD` and `EXIT/USD` open it.
fn opened_book() -> Vec<OrderEvent> {
    let placed = |order_id, bid, price: &str, last| OrderEvent {
        price: price.parse().unwrap(),
        size: Decimal::TEN,
        last,
        ..order(OrderAction::Add, 2, order_id, bid)
    };
    vec![
        order(OrderAction::Clear, 1, 0, false),
        placed(1, true, "99.95", false),
        placed(2, false, "100.05", true),
    ]
}

fn a_process_sends_its_book_as_order_events() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        let (_rx, mut book, _task) = s.open_book("crypto:TOY/USD", 16);
        let traded = |action| OrderEvent {
            size: Decimal::from(4),
            ..order(action, 3, 1, false)
        };
        let mut want = opened_book();
        want.extend([traded(OrderAction::Fill), traded(OrderAction::Reduce)]);
        for want in want {
            assert_eq!(ordered(&mut book).await, want);
        }
        s.hosted.process().stop().await;
        every_line_validates(s.home.parent().unwrap());
    });
}

/// What `item`'s sub of the `orders` child hears last.
async fn orders_lapse(s: &Streamed, item: &str) -> TickEvent {
    let (mut rx, _book, _task) = s.open_book(item, 16);
    heard(&mut rx).await
}

fn a_push_on_a_sub_read_by_order_ends_it() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        assert_eq!(
            orders_lapse(&s, "crypto:PUSH/USD").await,
            TickEvent::Lapsed(
                "orders pushed depth rows on a sub it reads by order: send orders".into()
            )
        );
        s.hosted.process().stop().await;
    });
}

fn order_events_on_a_sub_not_read_by_order_end_it() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        let (mut rx, _task) = s.open("index:$TOY");
        assert_eq!(
            heard(&mut rx).await,
            TickEvent::Lapsed("orders sent order events on a sub it does not read by order".into())
        );
        s.hosted.process().stop().await;
    });
}

fn order_events_over_the_cap_end_their_sub() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        assert_eq!(
            orders_lapse(&s, "crypto:WIDE/USD").await,
            TickEvent::Lapsed("orders sent 129 order events in one message, over its 128".into())
        );
        s.hosted.process().stop().await;
    });
}

fn an_order_event_off_its_schema_ends_its_sub() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        assert_eq!(
            orders_lapse(&s, "crypto:OPEN/USD").await,
            TickEvent::Lapsed(
                "orders sent an order event off its schema: event 0: a book opens with clear, not add"
                    .into()
            )
        );
        s.hosted.process().stop().await;
    });
}

fn an_exit_sends_the_book_a_gap() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        let (_rx, mut book, _task) = s.open_book("crypto:EXIT/USD", 16);
        for want in opened_book() {
            assert_eq!(ordered(&mut book).await, want);
        }
        let gap = ordered(&mut book).await;
        assert_eq!(
            (gap.action, gap.order_id, gap.last),
            (OrderAction::Gap, 0, false)
        );
        // The next run's book opens with `clear` again, and is taken.
        for want in opened_book() {
            assert_eq!(ordered(&mut book).await, want);
        }
        s.hosted.process().stop().await;
    });
}

fn a_full_book_holds_the_process_and_loses_nothing() {
    block_on(async {
        let s = sourced("orders", ORDERS);
        let (_rx, mut book, _task) = s.open_book("crypto:SLOW/USD", 1);
        let mut ids = Vec::new();
        for _ in 0..300 {
            ids.push(ordered(&mut book).await.order_id);
        }
        assert_eq!(ids, (0..300).collect::<Vec<u64>>());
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

fn a_refusals_at_reaches_the_caller_and_one_off_its_bounds_is_a_bad_answer() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let p = process(state.path(), "forge");
        let refused = |at: Value| {
            let args = json!({ "status": 500, "error": "python", "at": at });
            p.call("verb", json!({ "route": "forge", "args": args }))
        };
        let at = json!({ "file": "pkg/parse.py", "line": 7, "column": 24 });
        let r = refused(at).await.unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.at),
            (
                500,
                "python",
                Some(taji_plugin::At {
                    file: "pkg/parse.py".into(),
                    line: 7,
                    column: 24
                })
            )
        );
        for at in [
            json!({ "file": "", "line": 7, "column": 24 }),
            json!({ "file": "main.py", "line": 0, "column": 1 }),
            json!({ "file": "main.py", "line": 1, "column": 0 }),
            json!({ "file": "main.py", "line": 1 }),
            json!("main.py:1:1"),
        ] {
            let r = refused(at.clone()).await.unwrap_err();
            assert_eq!(
                (r.status, r.error.as_str(), r.at),
                (502, "bad_answer", None),
                "{at}: {}",
                r.reason
            );
        }
        let args = json!({ "status": 404, "error": "not_listed" });
        let r = p
            .call("verb", json!({ "route": "forge", "args": args }))
            .await
            .unwrap_err();
        assert_eq!((r.status, r.at), (404, None), "a refusal with no `at`");
        p.stop().await;
    });
}

const ASKER: &str = r#"
id = "asker"
name = "Asker"
version = "0.1.0"
taji = ">=0.4, <0.5"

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
    hosted_with(
        plugins,
        state,
        ASKER,
        Asks {
            get,
            stream,
            ..starting()
        },
    )
}

/// The asker child under `manifest`, discovered with `asks` and built.
fn hosted_with(plugins: &Path, state: &Path, manifest: &str, asks: Asks) -> Hosted {
    plugin_dir(plugins, "asker", manifest);
    let mut found = taji_host::discover(plugins, state, &NO_PYTHON, |_| DEV, asks);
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

const BUYER: &str = r#"
id = "asker"
name = "Buyer"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "asker"]
call_timeout_s = 1

[grants]
reads = ["chains"]

[[kernel.verbs]]
route = "desk/{desk}/asker/backfill"
description = "Backfill."
schema = { type = "object" }
scopes = ["local"]
"#;

/// Each [`BuyAsk`](taji_host::BuyAsk) the kernel was handed, in order.
type Bought = Arc<Mutex<Vec<taji_host::BuyAsk>>>;

/// `BUYER` built with a kernel buy that answers each ask `{bought: <its
/// dry_run>}`, the events it posts, and what that buy was handed.
fn hosted_buyer(plugins: &Path, state: &Path) -> (Hosted, Events, Bought) {
    hosted_buying(plugins, state, |ask| {
        let body = json!({ "bought": !ask.dry_run }).to_string().into_bytes();
        (200, "application/json".into(), body)
    })
}

/// `BUYER` built with a kernel buy that answers each ask `answer`'s reply.
fn hosted_buying(
    plugins: &Path,
    state: &Path,
    answer: impl Fn(&taji_host::BuyAsk) -> (u16, String, Vec<u8>) + Send + Sync + 'static,
) -> (Hosted, Events, Bought) {
    let bought = Bought::default();
    let handed = bought.clone();
    let buy: taji_host::Buy = Arc::new(move |ask| {
        let reply = answer(&ask);
        handed.lock().unwrap().push(ask);
        Box::pin(async move { reply })
    });
    plugin_dir(plugins, "asker", BUYER);
    let asks = Asks { buy, ..starting() };
    let mut found = taji_host::discover(plugins, state, &NO_PYTHON, |_| DEV, asks);
    let hosted = found.pop().unwrap().map_err(|(_, why)| why).unwrap();
    let (tx, events) = std::sync::mpsc::channel();
    hosted.build(&mut Build::new(Post::new(move |e| tx.send(e).unwrap())));
    (hosted, events, bought)
}

/// A `buy` of SPY's chain days naming `call` (`"this"`: the call it is asked in).
fn buy_ask(call: Value, dry_run: bool) -> Value {
    json!({ "buy": { "call": call, "product": "chains", "dry_run": dry_run,
        "query": { "symbols": "equity:SPY", "from": "2026-10-01" } } })
}

/// `asks`, asked in one call bound to `desk`, and their answers in order.
async fn asked_on(p: &Process, desk: Option<&str>, asks: Value) -> Vec<Value> {
    let ok = p.call("verb", verb_on(desk, json!({ "asks": asks })));
    let ok = tokio::time::timeout(HANG, ok)
        .await
        .expect("answered in time");
    ok.unwrap()["answers"].as_array().unwrap().clone()
}

/// `409 call_settled` for a buy naming `call`.
fn not_open(call: u64) -> Value {
    refusal(
        409,
        "call_settled",
        &format!(
            "asker's call {call} is not open: a buy runs only inside one of its verb calls still open"
        ),
    )
}

/// Inside its call a buy reaches the kernel on the call's desk, under the
/// plugin's id; once that call has answered, a buy naming it is `409
/// call_settled` and never reaches the kernel.
fn a_buy_after_its_call_settled_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    block_on(async {
        let p = hosted.process();
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!("this"), false)])).await;
        assert_eq!(
            answers,
            [json!({ "ok": { "fetched": { "bought": true } } })]
        );
        let settled = verb_ids(&home)[0];
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!(settled), false)])).await;
        assert_eq!(answers, [not_open(settled)]);
        p.stop().await;
    });
    let query = json!({ "symbols": "equity:SPY", "from": "2026-10-01" });
    assert_eq!(
        *bought.lock().unwrap(),
        [taji_host::BuyAsk {
            plugin: "asker".into(),
            desk: "D1".into(),
            product: "chains".into(),
            query: query.as_object().unwrap().clone(),
            dry_run: false,
        }],
        "only the buy inside its call reached the kernel"
    );
    every_line_validates(&home);
}

/// A buy a process sends on the line after its call's answer names a call
/// already settled: `409 call_settled`, never the kernel.
fn a_buy_sent_after_its_calls_answer_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    let answered = |home: &Path| -> Vec<Value> {
        (read_lines(home).into_iter())
            .filter_map(|mut line| line.as_object_mut()?.remove("ask").map(|_| line))
            .collect()
    };
    block_on(async {
        let p = hosted.process();
        for n in 1..=5 {
            let after = json!({ "after": [buy_ask(json!("this"), false)] });
            p.call("verb", verb_on(Some("D1"), after)).await.unwrap();
            until_async("the buy was answered", || answered(&home).len() == n).await;
        }
        let settled: Vec<Value> = verb_ids(&home).into_iter().map(not_open).collect();
        assert_eq!(answered(&home), settled);
        p.stop().await;
    });
    assert_eq!(
        *bought.lock().unwrap(),
        [],
        "a buy after its call's answer reached the kernel"
    );
    every_line_validates(&home);
}

/// A quote needs an open call as a buy does: a `dry_run` naming a call
/// that answered, or one never sent, is `409 call_settled`.
fn a_dry_run_buy_outside_an_open_call_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    block_on(async {
        let p = hosted.process();
        p.call("verb", verb_on(Some("D1"), json!({})))
            .await
            .unwrap();
        let settled = verb_ids(&home)[0];
        let asks = json!([buy_ask(json!(settled), true), buy_ask(json!(9_999), true)]);
        let answers = asked_on(p, Some("D1"), asks).await;
        assert_eq!(answers, [not_open(settled), not_open(9_999)]);
        p.stop().await;
    });
    assert_eq!(*bought.lock().unwrap(), [], "a quote reached the kernel");
}

/// A buy inside a call bound to no desk is `403 no_desk`: its pull would
/// record no desk.
fn a_buy_from_a_deskless_call_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    block_on(async {
        let p = hosted.process();
        let asks = json!([buy_ask(json!("this"), false), buy_ask(json!("this"), true)]);
        let answers = asked_on(p, None, asks).await;
        let call = verb_ids(&home)[0];
        let refused = refusal(
            403,
            "no_desk",
            &format!(
                "asker's call {call} is bound to no desk: a buy is recorded with its call's desk"
            ),
        );
        assert_eq!(answers, [refused.clone(), refused]);
        p.stop().await;
    });
    assert_eq!(
        *bought.lock().unwrap(),
        [],
        "a deskless buy reached the kernel"
    );
}

/// A buy inside a call the window's page made, a plugin's own pane among
/// them, is `403 page`, a quote too: no one's act started it.
fn a_buy_inside_a_pages_call_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    block_on(async {
        let p = hosted.process();
        let asks = json!([buy_ask(json!("this"), false), buy_ask(json!("this"), true)]);
        let mut call = verb_on(Some("D1"), json!({ "asks": asks }));
        call["by"] = json!("page");
        let ok = tokio::time::timeout(HANG, p.call("verb", call)).await;
        let answers = ok.expect("answered in time").unwrap()["answers"].clone();
        let call = verb_ids(&home)[0];
        let refused = refusal(
            403,
            "page",
            &format!(
                "asker's call {call} came from Taji's page: a buy runs only inside a call you made by hand in a sheet, your agent made or the local token made"
            ),
        );
        assert_eq!(answers, json!([refused.clone(), refused]));
        p.stop().await;
    });
    assert_eq!(
        *bought.lock().unwrap(),
        [],
        "a page's buy reached the kernel"
    );
}

/// A verb's call tells its process whose token called.
fn a_verb_call_names_whose_token_called() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, b, _events) = bound(plugins.path(), state.path());
    let home = state.path().join("plugins/bound");
    block_on(async {
        for by in [Scope::Page, Scope::Agent] {
            on_d1_by(&b, "desk/{desk}/bound/set", json!({}), by)
                .await
                .unwrap();
        }
        hosted.process().stop().await;
    });
    let by: Vec<Value> = (read_lines(&home).into_iter())
        .filter_map(|line| line.get("verb").map(|verb| verb["by"].clone()))
        .collect();
    assert_eq!(by, [json!("page"), json!("agent")]);
}

/// On the paused clock: a call held past [`OPEN_CEILING`] is settled, and a
/// buy naming it after is `409 call_settled`.
fn a_202_call_past_its_ceiling_is_settled_and_its_buy_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let home = state.path().join("plugins/asker");
    block_on(async {
        let p = hosted.process();
        let held = verb_on(Some("D1"), json!({ "asks": [], "expect": 1 }));
        let held = tokio::spawn(p.call_open("verb", held).await.unwrap());
        // The held call's ceiling starts at its first poll: before the clock moves.
        tokio::task::yield_now().await;
        until_async("the child read the call", || verb_ids(&home).len() == 1).await;
        let id = verb_ids(&home)[0];
        advance(OPEN_CEILING).await;
        assert_eq!(held.await.unwrap().unwrap_err().error, "timeout");
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!(id), false)])).await;
        assert_eq!(answers, [not_open(id)]);
        p.stop().await;
    });
    assert_eq!(*bought.lock().unwrap(), []);
}

/// Once the kernel has answered a buy, `plugins` is framed so its row's
/// spend is read again; a quote frames nothing.
fn a_settled_buy_frames_plugins_with_its_spend() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, events, _bought) = hosted_buyer(plugins.path(), state.path());
    block_on(async {
        let p = hosted.process();
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!("this"), true)])).await;
        assert_eq!(
            answers,
            [json!({ "ok": { "fetched": { "bought": false } } })]
        );
        assert_eq!(landed(&hosted, &events), vec![], "a quote framed");
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!("this"), false)])).await;
        assert_eq!(
            answers,
            [json!({ "ok": { "fetched": { "bought": true } } })]
        );
        assert_eq!(
            landed(&hosted, &events),
            vec![Frame::Changed("plugins".into())]
        );
        p.stop().await;
    });
}

/// A buy the kernel answers in Arrow is `{fetched}` of its rows as a `get`
/// with `rows: true` reads them, but for `knowable_utc`.
fn a_buy_answered_in_arrow_is_its_rows() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, _bought) = hosted_buying(plugins.path(), state.path(), |_| {
        (200, ARROW.into(), sample_arrow(Some("501.25")))
    });
    block_on(async {
        let p = hosted.process();
        let answers = asked_on(p, Some("D1"), json!([buy_ask(json!("this"), false)])).await;
        let fetched = json!({ "rows": sample_rows(), "spot": "501.25" });
        assert_eq!(answers, [json!({ "ok": { "fetched": fetched } })]);
        p.stop().await;
    });
}

/// A buy off its shape, of a product its grants do not read, or naming a
/// word its ask names itself is refused before the kernel.
fn a_buy_off_its_shape_or_grant_never_reaches_the_kernel() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hosted, _events, bought) = hosted_buyer(plugins.path(), state.path());
    let buy = |body: Value| json!({ "buy": body });
    block_on(async {
        let asks = json!([
            buy(json!({ "call": "this", "product": "chains" })),
            buy(json!({ "call": "this", "product": "bars", "query": {} })),
            buy(json!({ "call": "this", "product": "chains", "query": { "desk_id": "D2" } })),
            buy(
                json!({ "call": "this", "product": "chains", "query": { "provider": "databento" } })
            ),
        ]);
        let answers = asked_on(hosted.process(), Some("D1"), asks).await;
        let said: Vec<(Value, Value)> = (answers.iter())
            .map(|a| {
                (
                    a["refusal"]["status"].clone(),
                    a["refusal"]["error"].clone(),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (json!(400), json!("bad_ask")),
                (json!(403), json!("not_granted")),
                (json!(400), json!("bad_ask")),
                (json!(403), json!("not_granted")),
            ],
            "{answers:?}"
        );
        hosted.process().stop().await;
    });
    assert_eq!(*bought.lock().unwrap(), []);
}

const SCANNER: &str = r#"
id = "asker"
name = "Scanner"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "scanner"]

[grants]
reads = ["chains"]

[[kernel.verbs]]
route = "asker/scan"
description = "Scan."
schema = { type = "object" }
scopes = ["local"]
"#;

/// Each open's sender of its pages, as [`scan_fed`] hands it to its test.
type ScanOpened = mpsc::UnboundedReceiver<mpsc::Sender<Result<Scanned, Refusal>>>;

/// A [`Scan`] handing each open's pages to its test, counting its opens.
fn scan_fed() -> (Scan, ScanOpened, Arc<AtomicUsize>) {
    let (senders, opened) = mpsc::unbounded_channel();
    let opens = Arc::new(AtomicUsize::new(0));
    let counted = opens.clone();
    let scan: Scan = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        let (pages, read) = mpsc::channel(1);
        senders.send(pages).unwrap();
        Box::pin(std::future::ready(Ok(read)))
    });
    (scan, opened, opens)
}

/// `SCANNER` built with `scan` as its kernel's history.
fn hosted_scanner(plugins: &Path, state: &Path, scan: Scan) -> Hosted {
    hosted_with(plugins, state, SCANNER, Asks { scan, ..starting() })
}

/// One page of SPY, its one row `{n}`.
fn scan_part(n: u64) -> Result<Scanned, Refusal> {
    let part = serde_json::from_value(json!({ "symbol": "equity:SPY", "class": null,
        "provider": null, "source": "store", "fetched_at_utc": null, "through_utc": null,
        "count": 1, "clamped": false, "rows": [{ "n": n }], "error": null }))
    .unwrap();
    Ok(Scanned::Part(Box::new(part)))
}

/// The scanner says `say`, then answers the next `hear` lines it reads.
async fn scanned(p: &Process, say: Value, hear: u64) -> Vec<Value> {
    let ok = p.call("verb", verb(json!({ "say": say, "hear": hear })));
    let ok = tokio::time::timeout(HANG, ok).await.expect("heard in time");
    ok.unwrap()["heard"].as_array().unwrap().clone()
}

fn chains_scan(n: u64, credit: u64) -> Value {
    json!({ "ask": n, "scan": { "product": "chains", "symbols": ["equity:SPY"],
        "at": 1_791_470_000, "provider": "databento", "credit": credit } })
}

/// A plugin granted chains alone: its bars scan is refused `403 not_granted`
/// before the kernel's history is asked, its chains scan, pinned to another
/// provider, answered.
fn a_scan_of_an_ungranted_product_is_refused() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (scan, mut opened, opens) = scan_fed();
    let hosted = hosted_scanner(plugins.path(), state.path(), scan);
    block_on(async {
        let p = hosted.process();
        let bars = json!([{ "ask": 0, "scan": { "product": "bars", "symbols": ["equity:SPY"],
            "at": 1_791_470_000, "timeframe": "D", "credit": 1 } }]);
        let heard = scanned(p, bars, 1).await;
        assert_eq!(
            (
                &heard[0]["ask"],
                &heard[0]["refusal"]["status"],
                &heard[0]["refusal"]["error"]
            ),
            (&json!(0), &json!(403), &json!("not_granted")),
            "{heard:?}"
        );
        assert_eq!(
            opens.load(Ordering::SeqCst),
            0,
            "a bars scan reached the kernel"
        );
        let heard = scanned(p, json!([chains_scan(1, 1)]), 1).await;
        assert_eq!(heard, [json!({ "ask": 1, "ok": { "scan": 1 } })]);
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        let _pages = opened.recv().await.expect("opened");
        let stop = json!([{ "stop": { "scan": 1 } }]);
        let heard = scanned(p, stop, 1).await;
        assert_eq!(heard, [json!({ "scan": 1, "end": null, "missing": [] })]);
        p.stop().await;
    });
    every_line_validates(&state.path().join("plugins/asker"));
}

/// A scan of credit 1 frames one part and holds the next until a `more`;
/// a `stop` ends it with no refusal and drops its read.
fn a_scan_frames_on_its_credit_until_its_stop() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (scan, mut opened, _) = scan_fed();
    let hosted = hosted_scanner(plugins.path(), state.path(), scan);
    block_on(async {
        let p = hosted.process();
        let feed = async {
            let pages = opened.recv().await.expect("opened");
            for n in [1, 2] {
                pages.send(scan_part(n)).await.expect("read");
            }
            pages
        };
        let (heard, pages) = tokio::join!(scanned(p, json!([chains_scan(4, 1)]), 2), feed);
        let frame = |seq: u64, n: u64| {
            json!({ "scan": 4, "seq": seq, "symbol": "equity:SPY",
                "knowable_utc": 1_791_470_000, "rows": [{ "n": n }] })
        };
        assert_eq!(
            heard,
            [json!({ "ask": 4, "ok": { "scan": 4 } }), frame(1, 1)]
        );
        let more = json!([{ "more": { "scan": 4, "credit": 1 } }]);
        assert_eq!(scanned(p, more, 1).await, [frame(2, 2)]);
        let stop = json!([{ "stop": { "scan": 4 } }]);
        assert_eq!(
            scanned(p, stop, 1).await,
            [json!({ "scan": 4, "end": null, "missing": [] })]
        );
        tokio::time::timeout(HANG, pages.closed())
            .await
            .expect("a stopped scan's read dropped");
        p.stop().await;
    });
    every_line_validates(&state.path().join("plugins/asker"));
}

/// A scan open when its process exits ends with the run: its read is dropped,
/// so no page of it is framed to any run.
fn a_scan_open_at_its_exit_sends_no_frame() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (scan, mut opened, _) = scan_fed();
    let hosted = hosted_scanner(plugins.path(), state.path(), scan);
    block_on(async {
        let p = hosted.process();
        let heard = scanned(p, json!([chains_scan(0, 16)]), 1).await;
        assert_eq!(heard, [json!({ "ask": 0, "ok": { "scan": 0 } })]);
        let pages = opened.recv().await.expect("opened");
        let exit = p.call("verb", verb(json!({ "exit": true }))).await;
        assert!(exit.is_err(), "the exit answered: {exit:?}");
        tokio::time::timeout(HANG, pages.closed())
            .await
            .expect("the exit dropped the scan");
        assert!(
            pages.send(scan_part(1)).await.is_err(),
            "a page taken after the exit"
        );
        p.stop().await;
    });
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
        until_async("the ninth ask dropped", || {
            std::fs::read_to_string(&log).is_ok_and(|t| t.contains(dropped))
        })
        .await;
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
        let p = Process::new(spec(state.path(), "asker", HANG), &DEV);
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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "keyed"]
call_timeout_s = 60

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
    signs_in_as(id, manifest, Kind::Dev)
}

/// Plugin `id` of `manifest` loaded as `kind`, as [`keyed`].
fn signs_in_as(id: &'static str, manifest: &str, kind: Kind) -> SignsIn {
    signs_in_with(id, manifest, kind, &starting())
}

/// [`signs_in_as`] answered by `asks`.
fn signs_in_with(id: &'static str, manifest: &str, kind: Kind, asks: &Asks) -> SignsIn {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let dir = plugin_dir(plugins.path(), id, manifest);
    let found = taji_host::load(
        &dir,
        state.path(),
        &NO_PYTHON,
        asks,
        kind,
        taji_host::proxy::system,
        |_| DEV,
    );
    let hosted = found.map_err(|(_, why)| why).unwrap();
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
            "taji": taji_plugin::API, "login": greeting(&login), "desks": [], "records": false })]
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

/// One hello carries the login's markers and the desk list.
fn the_hello_carries_sign_in_and_desks_together() {
    block_on(async {
        let asks = Asks {
            desks: Arc::new(|| vec!["D1".into()]),
            ..starting()
        };
        let k = signs_in_with("keyed", KEYED, Kind::Dev, &asks);
        let login = key(OKAY);
        k.hold(Some(&login));
        assert!(k.source.seat(&k.cx).is_some());
        k.pid().await;
        assert_eq!(
            k.hellos(),
            [json!({ "hello": "taji-plugin/1", "taji": taji_plugin::API,
                "login": greeting(&login), "desks": ["D1"], "records": false })]
        );
        k.hosted.process().stop().await;
        every_line_validates(&k.home);
    });
}

/// The `keyed` plugin written on this machine, its `[sign_in] hosts` the
/// loopback `vendor` (decision 14).
fn written_keyed(vendor: SocketAddr) -> SignsIn {
    let manifest = KEYED.replace("127.0.0.1:9", &vendor.to_string());
    signs_in_as("keyed", &manifest, Kind::Written { version: 1 })
}

/// A stand-in vendor on loopback that closes each connection it accepts,
/// and how many it accepted.
fn counted_vendor() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let counted = accepted.clone();
    std::thread::spawn(move || {
        for tcp in listener.incoming() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(tcp);
        }
    });
    (at, accepted)
}

/// K4: a written source's process holds its key's marker, never the key.
fn a_written_keyed_plugins_hello_holds_a_marker_and_no_value() {
    let (vendor, _) = counted_vendor();
    block_on(async {
        let k = written_keyed(vendor);
        let login = key(OKAY);
        k.hold(Some(&login));
        assert!(k.source.seat(&k.cx).is_some());
        assert_eq!(k.source.hosts(), [vendor.to_string()]);
        k.pid().await;
        assert_eq!(
            k.hellos(),
            [json!({ "hello": "taji-plugin/1",
            "taji": taji_plugin::API, "login": greeting(&login), "desks": [], "records": false })]
        );
        k.hosted.process().stop().await;
        for file in ["data/lines", "log"] {
            let text = std::fs::read_to_string(k.home.join(file)).unwrap();
            assert!(!text.contains(OKAY), "{file} holds the key");
        }
    });
}

/// K4: a written source's relay opens no websocket holding its marker
/// (`Relay::streams` false), and its vendor sees no connection.
fn a_written_keyed_plugins_upgrade_holding_its_marker_is_refused() {
    let (vendor, accepted) = counted_vendor();
    block_on(async {
        let k = written_keyed(vendor);
        k.hold(Some(&key(OKAY)));
        assert!(k.source.seat(&k.cx).is_some());
        let p = k.hosted.process();
        let asked = verb(json!({ "upgrade": vendor.to_string() }));
        let answer = p.call("verb", asked).await.unwrap();
        assert_eq!(answer["status"], "403", "{answer}");
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            0,
            "the vendor saw no connection"
        );
        p.stop().await;
        let log = std::fs::read_to_string(k.home.join("log")).unwrap();
        let line = "this plugin's relay opens no websocket holding a secret: send it in a GET";
        assert!(log.contains(line), "{log}");
        assert!(!log.contains(OKAY), "the log holds the key");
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
        until_async("the recycle", || !k.hosted.process().up()).await;
        let second = k.pid().await;
        assert_ne!(second, first);
        k.hold(None);
        assert!(k.source.seat(&k.cx).is_none());
        until_async("the recycle", || !k.hosted.process().up()).await;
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
            until_async("the run", || p.up()).await;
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
        until_async("the run", || p.up()).await;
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

/// An exit its run's watcher saw before `serve` read it, and a recycle that
/// took the state first: the recycle asked for it, so it is not counted, and
/// the process, its restart held, starts again at once.
fn a_recycle_that_reaches_an_exit_first_restarts_at_once_uncounted() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        tokio::time::pause();
        let _still = still();
        let p = process(state.path(), "echo");
        p.restart_while(|| true);
        let pid = p.call("verb", verb(json!({}))).await.unwrap()["pid"].to_string();
        // Killed, and its watcher past its exit, while this test holds the
        // runtime's one thread: `serve` cannot read the exit before the recycle.
        let killed = if cfg!(windows) {
            std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid])
                .status()
        } else {
            std::process::Command::new("kill")
                .args(["-9", &pid])
                .status()
        };
        assert!(killed.unwrap().success());
        let held = state.path().join("plugins/echo/pid");
        until("its watcher saw the exit", || !held.exists());
        p.recycle().await;
        assert!(p.up(), "restarted at once, its restart held");
        let next = p.call("verb", verb(json!({}))).await.unwrap()["pid"].to_string();
        assert_ne!(next, pid);
        let r = p
            .call("verb", verb(json!({ "exit": true })))
            .await
            .unwrap_err();
        assert_eq!(r.error, "plugin_exited");
        let r = p.call("verb", verb(json!({}))).await.unwrap_err();
        assert_eq!(
            r.reason, "echo exited (exit code 3); it restarts on a call after 1 s",
            "the recycled exit was not counted"
        );
        p.stop().await;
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

/// waveA:44 W2: a check its process turned off cannot answer is no verdict
/// on the key: the host's 403 `plugin_disabled` is `Unreachable`.
fn check_of_a_process_turned_off_is_unreachable() {
    block_on(async {
        let k = keyed();
        k.hold(Some(&key(OKAY)));
        k.source.seat(&k.cx).unwrap();
        let p = k.hosted.process();
        for backoff in [1, 2, 4, 8, 0] {
            let r = p.call("verb", verb(json!({ "exit": true }))).await;
            assert_eq!(r.unwrap_err().error, "plugin_exited");
            advance(Duration::from_secs(backoff)).await;
        }
        assert!(p.status().is_err(), "its fifth exit turned it off");
        let (said, _) = k.source.check(&key(OKAY_TOO)).await.unwrap();
        assert_eq!(said, KeyVerdict::Unreachable);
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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "signer", "{at}"]
call_timeout_s = 60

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
    until_async("the recycle", || !s.hosted.process().up()).await;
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
        until_async("the recycle", || !s.hosted.process().up()).await;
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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "bars"]
call_timeout_s = 60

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

/// A source declaring `1s` reads seconds through the same `read` call, and names `1s` among what it reads.
fn a_seconds_bars_read_is_a_read_call() {
    block_on(async {
        let f = sourced("feed", &BARS.replace(r#"["1m"]"#, r#"["1s", "1m"]"#));
        let history = f
            .source
            .seat(&f.cx)
            .unwrap()
            .history
            .expect("the seat files history");
        let (from, to) = (1_704_153_600, 1_704_153_600 + 60);
        let toy = parse_item("crypto:TOY/USD").unwrap();
        let ask = |tf| {
            history.get_bars_session(&toy, tf, from, to, Adjustment::Raw, EquitySession::Regular)
        };
        let bars = ask(Timeframe::OneSecond).await.unwrap();
        assert_eq!(bars.iter().map(|b| b.time).collect::<Vec<_>>(), [from]);
        let e = ask(Timeframe::Daily).await.unwrap_err();
        assert!(
            matches!(&e, BrokerageError::Unsupported(why) if why == "feed reads 1s, 1m bars"),
            "{e:?}"
        );
        f.hosted.process().stop().await;
    });
}

/// The next bar.
async fn bar(rx: &mut broadcast::Receiver<BarEvent>) -> BarSnapshot {
    match tokio::time::timeout(HANG, rx.recv()).await {
        Ok(Ok(BarEvent::Live(snapshot))) => snapshot,
        other => panic!("not a live bar: {other:?}"),
    }
}

/// `rx` closed, past any bar still held.
async fn closed(rx: &mut broadcast::Receiver<BarEvent>) {
    loop {
        match tokio::time::timeout(HANG, rx.recv()).await {
            Ok(Err(broadcast::error::RecvError::Closed)) => return,
            Ok(_) => {}
            Err(_) => panic!("still open after {HANG:?}"),
        }
    }
}

const BARS_LIVE: &str = r#"
id = "bars"
name = "Bars"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "bars"]
call_timeout_s = 60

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
            let heard = tokio::time::timeout(HANG, status.recv()).await;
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
        until_async("the set sent without the dropped sub", || {
            subs().last() == Some(&kept)
        })
        .await;

        live.unsubscribe(&toy, Timeframe::OneMinute).await.unwrap();
        closed(&mut rx).await;
        closed(&mut again).await;
        until_async("the empty set sent", || subs().last() == Some(&json!([]))).await;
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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "quotes"]
call_timeout_s = 60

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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "depth"]
call_timeout_s = 60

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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "chain"]
call_timeout_s = 60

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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "earnings"]
call_timeout_s = 60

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
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "hostile"]
call_timeout_s = 60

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
taji = ">=0.4, <0.5"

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
    let stream: Stream = Arc::new(move |product, query, every, _| {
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
    let hosted = hosted_with(
        plugins,
        state,
        STREAMER,
        Asks {
            get,
            stream,
            ..starting()
        },
    );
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
        // The fourth is the marker: a frame framed twice would sit before it.
        for (at, spot) in [
            (100, "6013.10"),
            (110, "6013.20"),
            (170, "6013.30"),
            (180, "6013.40"),
        ] {
            tx.send(snapshot(at, sample_arrow(Some(spot))))
                .await
                .unwrap();
        }
        until_async("framed four times", || frames(&home).len() == 4).await;
        let frame = |seq, at, spot| json!({ "feed": 0, "seq": seq, "knowable_utc": at, "knowable_ms": at * 1000, "rows": sample_rows(), "spot": spot });
        assert_eq!(
            frames(&home),
            [
                frame(1, 100, "6013.10"),
                frame(2, 110, "6013.20"),
                frame(3, 170, "6013.30"),
                frame(4, 180, "6013.40")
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
        until_async("framed twice", || frames(&home).len() == 2).await;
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
        until_async("ended", || frames(&home).len() == 5).await;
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
        let release = Release::new();
        let held = p.call("verb", verb(json!({ "release": release.at() })));
        let drive = async {
            let lines = home.join("data/lines");
            until_async("the child read the call it is held in", || {
                std::fs::read_to_string(&lines).is_ok_and(|t| t.contains("release"))
            })
            .await;
            // Past any pipe's buffer: unwritten while the child is held.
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
            ] {
                tx.send(fed).await.unwrap();
            }
            // The feed's channel is full, so this one waits for the reader.
            let last = tx.send(trades(5, 7, 3));
            let (last, ()) = tokio::join!(last, async { release.go() });
            last.unwrap();
            until_async("framed once let go", || frames(&home).len() == 6).await;
        };
        let (held, ()) = tokio::join!(held, drive);
        held.unwrap();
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
        until_async("framed", || frames(&home).len() == 3).await;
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
        until_async("framed", || frames(&home).len() == 3).await;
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
            "every is seconds to the millisecond, 0.1 to 3600 on depth, 1 to 3600 on chains: not";
        // One call each: ten asks at once are past the eight that may wait.
        for (ask, refused) in [
            (
                json!({ "stream": { "product": "bars", "query": "symbols=equity:SPY" } }),
                refusal(
                    400,
                    "bad_ask",
                    "`bars` does not stream; streamed: chains, depth, trades",
                ),
            ),
            (
                json!({ "stream": { "product": "trades", "query": "symbols=equity:SPY&every=5" } }),
                refusal(
                    400,
                    "bad_ask",
                    "`trades` is lossless: every row is sent; `every` does not apply",
                ),
            ),
            (
                stream_ask("symbols=index:%24SPX&every=0"),
                refusal(400, "bad_ask", &format!("{every} `0`")),
            ),
            (
                stream_ask("symbols=index:%24SPX&every=3601"),
                refusal(400, "bad_ask", &format!("{every} `3601`")),
            ),
            (
                stream_ask("symbols=index:%24SPX&every=0.25"),
                refusal(400, "bad_ask", &format!("{every} `0.25`")),
            ),
            (
                depth_ask("symbols=equity:SPY&every=0.099"),
                refusal(400, "bad_ask", &format!("{every} `0.099`")),
            ),
            (
                depth_ask("symbols=equity:SPY&every=0.1001"),
                refusal(400, "bad_ask", &format!("{every} `0.1001`")),
            ),
            (
                stream_ask("symbols=index:%24SPX&provider=other"),
                refusal(403, "not_granted", "asker may pin only its own source"),
            ),
            (
                json!({ "stream": { "product": "chains" } }),
                refusal(400, "bad_ask", "a stream is {product, query}, two strings"),
            ),
            (
                json!({ "unsubscribe": { "feed": 99 } }),
                refusal(404, "not_listed", "feed 99 is not open"),
            ),
        ] {
            assert_eq!(asked(p, json!([ask])).await, [refused]);
        }
        assert!(opened.lock().unwrap().is_empty(), "no refusal opens one");
        // Eight places: four calls of eight, then the 33rd.
        for _ in 0..4 {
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
                "32 feeds are open, the most a plugin holds: unsubscribe one first"
            )]
        );
        assert_eq!(opened.lock().unwrap().len(), 32);
        p.stop().await;
    });

    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (stream, opened) = stub();
    let get = starting().get;
    let hosted = hosted_with(
        plugins.path(),
        state.path(),
        ASKER,
        Asks {
            get,
            stream,
            ..starting()
        },
    );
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
        until_async("framed", || frames(&home).len() == 1).await;
        let unsubscribe = json!({ "unsubscribe": { "feed": feeds[0] } });
        assert_eq!(asked(p, json!([unsubscribe])).await, [json!({ "ok": {} })]);
        until_async("its subscription dropped", || unsubscribed.is_closed()).await;

        // A frame of the unsubscribed feed would sit before this end.
        let plan = Refusal::new(403, "plan", "the plan does not stream SPY's chain");
        ended.try_send(Fed::End(plan)).unwrap();
        until_async("ended", || frames(&home).len() == 2).await;
        let end = json!({ "status": 403, "error": "plan", "reason": "the plan does not stream SPY's chain" });
        assert_eq!(frames(&home)[1], json!({ "feed": feeds[1], "end": end }));
        until_async("its subscription dropped", || ended.is_closed()).await;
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
        until_async("every subscription dropped", || exited.is_closed()).await;
        p.stop().await;
    });
    every_line_validates(&home);
}

const FEATURE: &str = r#"
id = "feature"
name = "Feature"
version = "0.3.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "feature"]
call_timeout_s = 60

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
        |_| DEV,
        Asks { get, ..starting() },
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
                    "recorded": recorded, "version": "0.3.0", "stated": false })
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
    let now = || {
        let now = taji_plugin::clock::system_now().duration_since(std::time::UNIX_EPOCH);
        i64::try_from(now.unwrap().as_secs()).unwrap()
    };
    let asked = Arc::new(std::sync::OnceLock::new());
    let began = asked.clone();
    let get: Get = Arc::new(move |_, _| {
        let asked = *began.get_or_init(now);
        Box::pin(async move {
            until_async("the next second", || now() > asked).await;
            (200, ARROW.into(), quote_input(0, 0))
        })
    });
    let (_plugins, state, hosted, source) = feature(get);
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let before = now();
        source
            .read(&cx, &levels(before - 120, before + 120, &[]))
            .await
            .unwrap();
        let asked = *asked.get().unwrap();
        let end = shelf.0.lock().unwrap()[0].1.1;
        assert!(before - 1 <= end && end < asked, "{before} {end} {asked}");
        hosted.process().stop().await;
    });
    every_line_validates(&state.path().join("plugins/feature"));
}

/// A `refresh` read asks `history` for its span again, though it is recorded.
fn a_refresh_read_asks_its_recorded_span_again() {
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
        let mut unit = levels(FROM, FROM + 180, &[]);
        source.read(&cx, &unit).await.unwrap();
        source.read(&cx, &unit).await.unwrap();
        unit.refresh = true;
        let answer = source.read(&cx, &unit).await.unwrap();
        assert_eq!(
            history_asks(&home),
            vec![(json!(FROM), json!(FROM + 180)); 2]
        );
        assert_eq!(answer["rows"].as_array().unwrap().len(), 3, "{answer}");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// A row the live line pushed past the claimed span is answered by the read
/// whose `history` piece first claims it, beside the piece's own rows.
fn the_read_first_claiming_a_pushed_row_answers_it() {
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
        source
            .read(&cx, &levels(FROM, FROM + 60, &[]))
            .await
            .unwrap();
        let pushed =
            json!({ "ts_utc": FROM + 90, "v": 0.5, "knowable_utc": FROM + 90, "version": "0.3.0" });
        {
            // Recorded as a push of a `history` product is: no span claimed.
            let mut held = shelf.0.lock().unwrap();
            assert_eq!(held[0].1, (FROM, FROM + 60));
            held[0].2.push((FROM + 90, pushed.to_string()));
        }
        let ts = |answer: &Value| -> Vec<i64> {
            (answer["rows"].as_array().unwrap().iter())
                .map(|row| row["ts_utc"].as_i64().unwrap())
                .collect()
        };
        let unit = levels(FROM, FROM + 180, &[]);
        let first = source.read(&cx, &unit).await.unwrap();
        assert_eq!(
            ts(&first),
            [FROM, FROM + 60, FROM + 90, FROM + 120],
            "{first}"
        );
        assert_eq!(first["rows"][2]["recorded"], true, "{first}");
        let again = source.read(&cx, &unit).await.unwrap();
        assert_eq!(ts(&again), ts(&first), "{again}");
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// Two items' reads open at once: each row is knowable off its own item's
/// inputs, never the other's.
fn concurrent_reads_of_two_items_are_knowable_off_their_own_inputs() {
    // Every get waits for all four, so both reads are open while each answers.
    let all = Arc::new(tokio::sync::Barrier::new(4));
    let get: Get = Arc::new(move |_, query: String| {
        let all = all.clone();
        Box::pin(async move {
            all.wait().await;
            let late = if query.contains("$TWO") { 50 } else { 1 };
            let input = quote_input(FROM * 1_000_000, (FROM + late) * 1_000_000_000);
            (200, ARROW.into(), input)
        })
    });
    let (_plugins, state, hosted, source) = feature(get);
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "feature");
        let toy = levels(FROM, FROM + 180, &[]);
        let two = Unit {
            asked: Some(parse_item("index:$TWO").unwrap()),
            ..toy.clone()
        };
        let (toy, two) = tokio::join!(source.read(&cx, &toy), source.read(&cx, &two));
        let first = |answer: Result<Value, VendorError>| answer.unwrap()["rows"][0].clone();
        assert_eq!(first(toy)["knowable_utc"], FROM + 1);
        assert_eq!(first(two)["knowable_utc"], FROM + 50);
        hosted.process().stop().await;
    });
    every_line_validates(&state.path().join("plugins/feature"));
}

fn now_s() -> i64 {
    let now = taji_plugin::clock::system_now().duration_since(std::time::UNIX_EPOCH);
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
        newest["stated"] = false.into();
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

/// A bare read of a `marks` product answers its day, not its newest second:
/// six prints at six seconds are six rows.
fn a_bare_read_of_a_marks_product_keeps_its_day() {
    let marks = (plain().replace("plain", "tapes").replace("shape = \"values\"", "shape = \"marks\""))
        .replace("\"delta\"]", "\"delta\", \"prints\"]")
        .replace(
            "{ name = \"v\", type = \"float\" }",
            "{ name = \"v\", type = \"float\" }, { name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\" }",
        );
    let (get, _) = get_of(|_, _| (200, ARROW.into(), quote_input(0, 0)));
    let (_plugins, state, hosted, source) = feature_of("tapes", &marks, get);
    let home = state.path().join("plugins/tapes");
    block_on(async {
        let shelf = Arc::new(Shelf::default());
        let host: Weak<dyn Host> = Arc::downgrade(&(shelf.clone() as Arc<dyn Host>));
        let cx = Cx::hub(host, tokio::runtime::Handle::current(), "tapes");
        let ask = ask_of("tapes", None, None, &[("lens", "prints")]);
        let answer = source.read(&cx, &ask).await.unwrap();
        let from = history_asks(&home)[0].0.as_i64().unwrap();
        let ts: Vec<i64> = (answer["rows"].as_array().unwrap().iter())
            .map(|row| row["ts_utc"].as_i64().unwrap())
            .collect();
        assert_eq!(ts, (100..106).map(|i| from + i).collect::<Vec<_>>());
        hosted.process().stop().await;
    });
    every_line_validates(&home);
}

/// [`ASKER`] declaring `[orders]`.
fn orderer() -> String {
    format!(
        "{ASKER}\n[orders]\nclasses = [\"equity\"]\nkinds = [\"limit\"]\nreprice = false\nruns = [\"process\"]\n"
    )
}

/// Each order ask and opened order feed the kernel was handed: `(plugin, kind, body)`.
type Ordered = Arc<Mutex<Vec<(String, String, Value)>>>;

/// [`Asks`] whose [`taji_host::Orders`] answers `{kind}` and whose
/// [`taji_host::OrderFeeds`] opens a feed the test drives through its sender,
/// each recording what it was handed.
fn ordering() -> (Asks, Ordered, Arc<Mutex<Vec<mpsc::Sender<Fed>>>>) {
    let (ordered, senders) = (Ordered::default(), Arc::<Mutex<Vec<_>>>::default());
    let (held, fed) = (ordered.clone(), ordered.clone());
    let opened = senders.clone();
    let asks = Asks {
        orders: Arc::new(move |plugin, kind, body| -> Asked {
            held.lock()
                .unwrap()
                .push((plugin.into(), kind.into(), body));
            let kind = kind.to_owned();
            Box::pin(async move { Ok(json!({ "kind": kind })) })
        }),
        order_feeds: Arc::new(move |plugin, kind, body| {
            fed.lock().unwrap().push((plugin.into(), kind.into(), body));
            let (tx, rx) = mpsc::channel(FED_DEPTH);
            opened.lock().unwrap().push(tx);
            Ok(rx)
        }),
        ..starting()
    };
    (asks, ordered, senders)
}

/// Each of `asks` asked, a few per call so none waits on a place, and their answers in order.
async fn asked_all(p: &Process, asks: &[Value]) -> Vec<Value> {
    let mut answers = Vec::new();
    for some in asks.chunks(4) {
        answers.extend(asked(p, json!(some)).await);
    }
    answers
}

/// The order feed frames the child read, in order.
fn order_frames(home: &Path, key: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(home.join("data/lines")).unwrap_or_default();
    text.split_inclusive('\n')
        .filter(|row| row.ends_with('\n'))
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["dir"] == "in")
        .map(|row| serde_json::from_str::<Value>(row["line"].as_str().unwrap()).unwrap())
        .filter(|line| line.get(key).is_some() && line.get("ask").is_none())
        .collect()
}

fn an_order_ask_reaches_the_kernel_with_the_hosted_id() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (asks, ordered, _) = ordering();
    let hosted = hosted_with(plugins.path(), state.path(), &orderer(), asks);
    let kinds: Vec<&str> = (taji_host::ORDER_ASKS.iter().copied())
        .filter(|kind| !["feed", "bars"].contains(kind))
        .collect();
    // A body naming another plugin names nothing the host reads.
    let body = json!({ "desk": "D1", "name": "buy", "plugin": "other" });
    block_on(async {
        let asks: Vec<Value> = (kinds.iter())
            .map(|kind| json!({ kind.to_string(): body }))
            .collect();
        let answers = asked_all(hosted.process(), &asks).await;
        let said: Vec<Value> = (kinds.iter())
            .map(|kind| json!({ "ok": { "kind": kind } }))
            .collect();
        assert_eq!(answers, said);
        hosted.process().stop().await;
    });
    let handed: Vec<(String, String, Value)> = (kinds.iter())
        .map(|kind| ("asker".into(), (*kind).into(), body.clone()))
        .collect();
    assert_eq!(*ordered.lock().unwrap(), handed);
}

fn a_plugin_without_orders_is_refused_every_order_ask() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (asks, ordered, _) = ordering();
    let hosted = hosted_with(plugins.path(), state.path(), ASKER, asks);
    block_on(async {
        let asks: Vec<Value> = (taji_host::ORDER_ASKS.iter())
            .map(|kind| json!({ kind.to_string(): { "desk": "D1", "name": "buy" } }))
            .collect();
        let answers = asked_all(hosted.process(), &asks).await;
        let refused = refusal(
            403,
            "orders",
            "asker declares no [orders]: it may make no order ask",
        );
        assert_eq!(answers, vec![refused; taji_host::ORDER_ASKS.len()]);
        hosted.process().stop().await;
    });
    assert!(ordered.lock().unwrap().is_empty());
}

fn a_feed_ask_on_the_plugin_lane_frames_facts_from_its_cursor() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (asks, ordered, senders) = ordering();
    let hosted = hosted_with(plugins.path(), state.path(), &orderer(), asks);
    let home = state.path().join("plugins/asker");
    let cursor = json!({ "after": { "n": 3, "at": 1_700_000_000_000_u64 } });
    let bars = json!({ "symbol": "equity:SPY", "timeframe": "1m" });
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([{ "feed": cursor }, { "bars": bars }]),
        )
        .await;
        assert_eq!(
            answers,
            [
                json!({ "ok": { "feed": 0 } }),
                json!({ "ok": { "bars": 1 } })
            ]
        );
        let fact = |n: u64| json!({ "mark": { "n": n, "at": 1_700_000_000_000_u64 + n }, "fact": { "filled": n } });
        let (feed, bar) = {
            let senders = senders.lock().unwrap();
            (senders[0].clone(), senders[1].clone())
        };
        for n in [4, 5] {
            feed.send(Fed::Line(fact(n))).await.unwrap();
        }
        let cut = Refusal::new(409, "cursor", "the journal moved under the cursor");
        feed.send(Fed::End(cut)).await.unwrap();
        bar.send(Fed::Line(json!({ "state": "refused", "why": "missing" })))
            .await
            .unwrap();
        until_async("framed", || {
            order_frames(&home, "feed").len() == 3 && order_frames(&home, "bars").len() == 1
        })
        .await;
        let framed = |n: u64| {
            let mut line = fact(n);
            line["feed"] = json!(0);
            line
        };
        let end = json!({ "status": 409, "error": "cursor", "reason": "the journal moved under the cursor" });
        assert_eq!(
            order_frames(&home, "feed"),
            [framed(4), framed(5), json!({ "feed": 0, "end": end })]
        );
        assert_eq!(
            order_frames(&home, "bars"),
            [json!({ "bars": 1, "state": "refused", "why": "missing" })]
        );
        hosted.process().stop().await;
    });
    assert_eq!(
        *ordered.lock().unwrap(),
        [
            ("asker".into(), "feed".into(), cursor),
            ("asker".into(), "bars".into(), bars)
        ]
    );
}

/// A row's second feed ends its first with an end frame, `409 replaced`.
fn a_second_feed_on_a_lane_replaces_the_first() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (asks, _, senders) = ordering();
    let hosted = hosted_with(plugins.path(), state.path(), &orderer(), asks);
    let home = state.path().join("plugins/asker");
    block_on(async {
        let feed = json!({ "feed": { "after": null } });
        let answers = asked(hosted.process(), json!([feed])).await;
        assert_eq!(answers, [json!({ "ok": { "feed": 0 } })]);
        let first = senders.lock().unwrap()[0].clone();
        let answers = asked(hosted.process(), json!([feed])).await;
        assert_eq!(answers, [json!({ "ok": { "feed": 1 } })]);
        let second = senders.lock().unwrap()[1].clone();
        until_async("the first feed dropped", || first.is_closed()).await;
        second
            .send(Fed::Line(json!({ "fact": "second" })))
            .await
            .unwrap();
        until_async("framed", || {
            (order_frames(&home, "feed").iter()).any(|line| line["fact"] == "second")
        })
        .await;
        let end = json!({ "status": 409, "error": "replaced", "reason": "this row's `feed` 1 replaces it" });
        assert_eq!(
            order_frames(&home, "feed"),
            [
                json!({ "feed": 0, "end": end }),
                json!({ "feed": 1, "fact": "second" })
            ]
        );
        hosted.process().stop().await;
    });
}

/// Two rows of one plugin each hold a `feed` and a `bars` at once, each
/// framed its own lines.
fn two_rows_of_one_plugin_feed_at_once() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (asks, ordered, senders) = ordering();
    let hosted = hosted_with(plugins.path(), state.path(), &orderer(), asks);
    let home = state.path().join("plugins/asker");
    let on = |strategy: &str, body: Value| {
        let mut body = body;
        body["automation"] = strategy.into();
        body
    };
    let feed = json!({ "after": null });
    let bars = json!({ "symbol": "equity:SPY", "timeframe": "1m" });
    block_on(async {
        let answers = asked(
            hosted.process(),
            json!([
                { "feed": on("D1/one", feed.clone()) },
                { "feed": on("D1/two", feed.clone()) },
                { "bars": on("D1/one", bars.clone()) },
                { "bars": on("D1/two", bars.clone()) },
            ]),
        )
        .await;
        assert_eq!(
            answers,
            [
                json!({ "ok": { "feed": 0 } }),
                json!({ "ok": { "feed": 1 } }),
                json!({ "ok": { "bars": 2 } }),
                json!({ "ok": { "bars": 3 } })
            ]
        );
        let opened: Vec<_> = senders.lock().unwrap().clone();
        let framed = |count: usize| {
            order_frames(&home, "feed").len() == count && order_frames(&home, "bars").len() == count
        };
        for n in [1, 3] {
            opened[n].send(Fed::Line(json!({ "of": n }))).await.unwrap();
        }
        until_async("the second row's framed", || framed(1)).await;
        for n in [0, 2] {
            let sent = opened[n].send(Fed::Line(json!({ "of": n }))).await;
            assert!(sent.is_ok(), "the first row's feed {n} was dropped");
        }
        until_async("the first row's framed", || framed(2)).await;
        assert_eq!(
            order_frames(&home, "feed"),
            [json!({ "feed": 1, "of": 1 }), json!({ "feed": 0, "of": 0 })]
        );
        assert_eq!(
            order_frames(&home, "bars"),
            [json!({ "bars": 3, "of": 3 }), json!({ "bars": 2, "of": 2 })]
        );
        hosted.process().stop().await;
    });
    let rows: Vec<Value> = (ordered.lock().unwrap().iter())
        .map(|(_, kind, body)| json!([kind, body["automation"]]))
        .collect();
    assert_eq!(
        rows,
        [
            json!(["feed", "D1/one"]),
            json!(["feed", "D1/two"]),
            json!(["bars", "D1/one"]),
            json!(["bars", "D1/two"])
        ]
    );
}
