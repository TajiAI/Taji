#!/usr/bin/env bash
# The vendor live legs: one explicit cargo invocation per vendor, a table of
# every CELL line they print, an exit code. Never `--workspace -- --ignored`:
# the `*_drill` and `*_probe` targets place paper orders off the operator's
# state dir.
#
#   vendor_live.sh            every leg; a vendor with no keys is SKIP and passes
#   vendor_live.sh alpaca ... only those vendors; a SKIP in a named vendor fails
#                             (`SKIP closed`, a session out of hours, and `SKIP
#                             plan`, a read off the key's plan, excepted)
#
# Exit 0: no FAIL cell and no refused SKIP. 1: a FAIL or a refused SKIP.
# 2: an unknown vendor, or no Python (`make setup`, or `TAJI_PYTHON`), on
# which the keyless vendors' workers run (without it they answer
# not_linked). This script never reads `.env`: each test reads its secrets per name through
# `taji_live::env::secret` (`TAJI_LIVE_ENV` names another file). Go-flags
# are read by the tests from the process environment alone, so this script
# sets none but the one that is off:
# Schwab has no paper account, so its order tests must stay SKIP.
#
# A sign-in token is held in a test's memory only, never written to a file.
# A leg marked "signs in" runs its vendor's sign-in once,
# the person at the browser and the leg's output on the terminal, only as
# `TAJI_LIVE_SIGNIN=1 vendor_live.sh <vendor>`. This script never sets
# `TAJI_LIVE_SIGNIN`; without it those legs are SKIP.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
cd "$ROOT" || exit 2
[ -n "${TAJI_PYTHON:-}" ] || [ -f .python/sdk/boot.py ] ||
  { echo "vendor_live: no Python in .python: run make setup" >&2; exit 2; }
export SCHWAB_LIVE_ORDERS=0

OUT=$(mktemp -d) || exit 2
trap 'rm -rf "$OUT"' EXIT
: > "$OUT/table"
RAN=" "
BAD=0

asked() { # <vendor>: named on the command line
  local v
  for v in ${ASKED[@]+"${ASKED[@]}"}; do [ "$v" = "$1" ] && return 0; done
  return 1
}

# leg <vendor> <package> <target> [exact test name...]; target `lib` is the package's unit tests
leg() {
  local vendor=$1 package=$2 target=$3
  shift 3
  [ "${#ASKED[@]}" = 0 ] || asked "$vendor" || return 0
  RAN="$RAN$vendor "
  local log="$OUT/$vendor.log" exact=()
  [ "$#" = 0 ] || exact=(--exact "$@")
  # A sign-in's URL reaches the person as it is printed.
  local shown=/dev/null
  [ "${TAJI_LIVE_SIGNIN:-}" != 1 ] || shown=/dev/stderr
  local select=(--test "$target")
  [ "$target" != lib ] || select=(--lib)
  CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0} cargo test -p "$package" "${select[@]}" \
    -- --ignored --test-threads=1 ${exact[@]+"${exact[@]}"} 2>&1 | tee "$log" > "$shown"
  local code=${PIPESTATUS[0]} cells="$OUT/$vendor.cells"
  awk -v vendor="$vendor" '
    /^CELL / {
      i = 0
      for (k = 3; k <= NF; k++) if ($k == "PASS" || $k == "SKIP" || $k == "REFUSED" || $k == "FAIL") { i = k; break }
      if (!i) next
      cell = ""
      for (k = 3; k < i; k++) cell = cell (cell == "" ? "" : "/") $k
      last = NF
      if ($NF ~ /^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]+Z$/) last = NF - 1
      reason = ""
      for (k = i + 1; k <= last; k++) reason = reason (reason == "" ? "" : " ") $k
      outcome = ($i == "REFUSED") ? "PASS" : $i
      printf "%s\t%s\t%s\t%s\n", vendor, (cell == "" ? "-" : cell), outcome, reason
    }' "$log" > "$cells"
  # A failed test prints no CELL: its name is in libtest's closing list.
  awk -v vendor="$vendor" '
    /^failures:$/ { n = 0; next }
    /^    [A-Za-z0-9_:]+$/ { names[++n] = $1; next }
    /^test result:/ { for (j = 1; j <= n; j++) printf "%s\t%s\tFAIL\t\n", vendor, names[j]; n = 0 }
  ' "$log" >> "$cells"
  if [ "$code" != 0 ] && ! grep -q "	FAIL	" "$cells"; then
    printf '%s\t%s\tFAIL\tcargo exit %s\n' "$vendor" "$target" "$code" >> "$cells"
  elif [ ! -s "$cells" ]; then
    printf '%s\t%s\tFAIL\tno cell printed\n' "$vendor" "$target" >> "$cells"
  fi
  cat "$cells" >> "$OUT/table"
  [ "$code" = 0 ] || { echo "vendor_live: $vendor: cargo test exited $code; the log's last 40 lines:" >&2; tail -n 40 "$log" >&2; }
}

ASKED=("$@")

leg alpaca taji-open vendor_live alpaca
# SIM orders only.
leg tradestation taji-open vendor_live tradestation
# Reads only. Keyless: run whenever the script runs.
leg yahoo taji-open vendor_live yahoo
leg edgar taji-open vendor_live edgar
leg cboe-daily taji-open vendor_live cboe
leg coinbase taji-coinbase live
leg kraken taji-kraken live
leg bitstamp taji-bitstamp live
leg ssga ssga live
# Keyed: SKIP without the key. Massive paces itself under Basic's 5 a minute.
leg massive taji-open vendor_live massive
leg fred taji-open vendor_live fred
leg fmp taji-fmp live
leg unusual-whales taji-unusual-whales live
# Schwab's read tests by name: `read_test!` in tests/schwab_live.rs
# (an order test is never listed). Signs in.
leg schwab taji-open schwab_live \
  data_equity_bars data_index_bars data_future_bars data_option_bars \
  data_equity_quotes data_index_quotes data_future_quotes data_option_quotes \
  data_chains data_screener data_search data_search_projections data_fundamentals \
  data_instrument data_equity_reference data_quotes_fields data_quote_one_symbol \
  data_price_history data_chain_strategies data_screener_sorts data_markets data_tier \
  live_account_activity account_numbers account_money account_positions \
  account_orders account_transactions account_configurations account_margin \
  account_transaction account_preferences account_routes

# IBKR's read tests by name, the paper Gateway at `IBKR_PORT` (SKIP without it): every test
# of plugins/ibkr/tests/live.rs ahead of its order words; `exercise_lapse_answers_a_frame`
# (an exercise request) and the order tests are never listed.
leg ibkr taji-ibkr live \
  the_paper_gateway_answers_the_slice_one_reads the_snapshot_carries_its_values \
  adjusted_last_answers_a_window_ending_now historical_prints_page_from_a_start \
  historical_quotes_page_from_a_start matching_symbols_answers_a_pattern \
  market_rule_answers_the_listings_ladder depth_exchanges_list \
  pnl_answers_a_frame_per_account_and_position \
  the_paper_gateway_lists_completed_rows_with_their_client_id \
  open_rows_echo_their_constraint_words realtime_bars_answer_a_bar_or_a_notice \
  market_data_streams_a_tick_or_a_notice tick_by_tick_streams_a_print_or_a_notice \
  market_depth_streams_a_row_or_a_notice a_what_if_answers_an_estimate_and_places_nothing \
  the_aapl_chain_lists_expirations_and_strikes \
  an_option_snapshot_carries_a_model_computation_or_says_so implied_volatility_answers_greeks \
  option_price_answers_a_price the_paper_gateway_answers_a_future \
  a_future_what_if_answers_an_estimate_and_places_nothing \
  the_paper_gateway_answers_a_future_option \
  future_option_realtime_bars_answer_a_bar_or_a_notice \
  future_option_live_chain_answers_a_frame_or_a_notice held_future_option_lookups \
  crypto_details_bars_and_snapshot crypto_what_if_measures_the_tifs \
  index_details_bars_and_snapshot native_tiers_on_tajis_grid \
  eur_usd_answers_midpoint_bars_with_no_volume matching_symbols_answers_crypto_and_index \
  statistics_answers_its_generic_ticks imbalance_answers_auction_ticks \
  status_answers_the_halted_tick corporate_actions_answers_ib_dividends \
  volatility_bars_answer_a_week histogram_answers_a_week news_answers_providers_and_headlines \
  earnings_answers_wsh_events screener_answers_a_scan executions_answer_with_commissions \
  positions_read_the_book
# Reads only. Signs in.
leg robinhood-agentic taji-open robinhood_agentic_live \
  equity_extended_1h_4h equity_24h_1h_4h equity_regular_hours_refuse
# Reads only: Chrome on a state dir a person signed in to Robinhood by hand
# (`TAJI_ROBINHOOD_WINDOW_STATE`), its helper built for the test; SKIP without it.
if [ -n "${TAJI_ROBINHOOD_WINDOW_STATE:-}" ] && { [ "${#ASKED[@]}" = 0 ] || asked robinhood-window; }; then
  cargo build -q -p taji-robinhood-window
fi
leg robinhood-window taji-robinhood lib window::live_tests::crypto_bars_1m
# Demo host, reads only: tests/tiers_live.rs and tests/chain_live.rs.
leg tradovate taji-tradovate tiers_live native_tiers_on_tajis_grid
leg tradovate taji-tradovate chain_live the_demo_chain_of_es_front_month_carries_its_contracts
# Billed: SKIP unless `DATABENTO_LIVE=1` is in the process environment; this
# script never sets it. One SPY daily bar, well under $0.01.
leg databento taji-databento live equity_bars_1d

STATUS=0
for v in "$@"; do
  case "$RAN" in
    *" $v "*) ;;
    *) echo "vendor_live: unknown vendor $v" >&2; STATUS=2 ;;
  esac
done

REFUSED=" "
printf '%-12s %-36s %s\n' VENDOR CELL RESULT
while IFS=$'\t' read -r vendor cell outcome reason; do
  shown=$outcome
  [ -n "$reason" ] && [ "$outcome" != PASS ] && shown="$outcome $reason"
  printf '%-12s %-36s %s\n' "$vendor" "$cell" "$shown"
  case "$outcome" in
    FAIL) [ "$STATUS" = 2 ] || STATUS=1 ;;
    SKIP)
      if [ "$reason" != closed ] && [ "$reason" != plan ] && asked "$vendor"; then
        case "$REFUSED" in
          *" $vendor "*) ;;
          *) REFUSED="$REFUSED$vendor " ;;
        esac
        [ "$STATUS" = 2 ] || STATUS=1
      fi ;;
  esac
done < "$OUT/table"
for v in $REFUSED; do echo "vendor_live: $v was asked for and SKIPs" >&2; done
exit "$STATUS"
