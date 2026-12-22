# Every nextest run's clock (`nextest.toml`'s setup script): noon in New York on a Wednesday every market trades, flowing
# from the run's start, so no test sees the real hour or day. A test about another moment pins its own.
echo "TAJI_CLOCK=${TAJI_CLOCK:-2026-12-16T17:00:00Z@$(date +%s)}" >> "$NEXTEST_ENV"
