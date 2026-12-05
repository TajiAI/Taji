# EDGAR's leg of python_gate.sh (a), sourced: its lib tests that run Python.
(cd "$ROOT" && cargo test -p taji-edgar --lib -- --ignored > "$GATE/edgar.log" 2>&1)
check $? "EDGAR's Python lib tests: $(grep '^test result' "$GATE/edgar.log")"
