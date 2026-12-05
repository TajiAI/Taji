# Yahoo's leg of python_gate.sh (a), sourced: its lib tests that run Python.
(cd "$ROOT" && cargo test -p taji-yahoo --lib -- --ignored > "$GATE/yahoo.log" 2>&1)
check $? "Yahoo's Python lib tests: $(grep '^test result' "$GATE/yahoo.log")"
