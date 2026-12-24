# Every test's clock: noon in New York on a Wednesday every market trades, flowing from now, so no test sees the real
# hour or day. A test about another moment pins its own. Nextest runs this as its setup script (`nextest.toml`); for
# `cargo test` and the gates, which have none, it prints the variable: `export "$(bash .config/test_clock.sh)"`.
clock="TAJI_CLOCK=${TAJI_CLOCK:-2026-12-16T17:00:00Z@$(date +%s)}"
# Under nextest an exported state, store or home (install.md's headless recipe exports all three) is emptied, which reads
# as unset: every test would share it.
if [ -n "${NEXTEST_ENV:-}" ]; then printf '%s\n' "$clock" TAJI_STATE_DIR= TAJI_STORE_DIR= TAJI_HOME= >> "$NEXTEST_ENV"; else echo "$clock"; fi
