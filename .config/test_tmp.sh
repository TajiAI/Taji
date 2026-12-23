# Each nextest run's own temp directory, on macOS and Linux: tests leave directories behind (a killed kernel's, a store
# its process still holds at exit), and enough of them in the shared one make bun, which lists its parents, time out.
# A run's is removed by the first run a day later.
runs="${TMPDIR:-/tmp}"
runs="${runs%/}/taji-tests-$(id -u)"
mkdir -p "$runs"
find "$runs" -mindepth 1 -maxdepth 1 -mtime +0 -exec rm -rf {} +
echo "TMPDIR=$(mktemp -d "$runs/XXXXXX")" >> "$NEXTEST_ENV"
