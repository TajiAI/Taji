# Write, bind and check your first indicator

You will have an indicator called Pulse drawn under a chart, checked by the kernel, and see the kernel refuse a version that reads the clock. Your agent writes indicators like Pulse and makes these same calls over MCP; here you make them yourself on a headless kernel, so you see what it sees.

You need Taji built from source ([Build from source](../guide/install.md)), `jq`, the network (the keyless kernel reads Yahoo's delayed bars), and Taji's Python, which fetches those bars and decodes the answer:

```sh
bash engine/crates/taji/scripts/python.sh .python
cargo build -p taji-open
```

Every command runs from the repository root, in one shell. The installed app is no substitute here: it ships no Python `rows` decodes with. On the installed app, ask your agent for the indicator instead.

## 1. Boot a kernel

`boot` starts a headless kernel on throwaway state; `TAJI_WIRE=0` takes a free port. `get` and `v` call the wire, which authenticates every request by `x-taji-token`. The kernel opens a desk with a daily chart of `equity:SPY`, and `DESK` names that desk.

```sh
W=$(mktemp -d)
boot() {
  mkdir -p "$W/state" "$W/store" "$W/home"
  export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$W/state TAJI_STORE_DIR=$W/store TAJI_HOME=$W/home
  TAJI_HEADLESS=1 TAJI_WIRE=0 target/debug/taji > "$W/boot.log" 2>&1 &
  until [ -s "$W/state/wire-token" ] && curl -sf -o /dev/null -H "x-taji-token: $(cat "$W/state/wire-token")" "localhost:$(cat "$W/state/wire-port")/"; do sleep 1; done
  PORT=$(cat "$W/state/wire-port"); TOKEN=$(cat "$W/state/wire-token")
}
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/$1"; echo; }
v() { curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -X POST "localhost:$PORT/verb/$1" --data-binary "$2"; echo; }
boot
DESK=$(get "" | python3 -c 'import json,sys; print(json.load(sys.stdin)["active"])')
```

- A kernel runs on its own state, store and home under `$W`: nothing touches your own Taji.

## 2. Write the script

Pulse plots each bar's percent change from the bar before, and an exponential average of that change:

```rust file="examples/first-indicator/pulse.rs" title="pulse.rs"
use taji::*;

#[derive(Clone)]
pub struct Pulse {
    prev: f64,
    avg: ta::Ema,
    change_plot: Plot,
    avg_plot: Plot,
}

impl Indicator for Pulse {
    const NAME: &'static str = "Pulse";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 9);
        d.min(2);
        let change_plot = d.plot("change", Kind::Line);
        d.title(change_plot, "Change %");
        let avg_plot = d.plot("avg", Kind::Line);
        d.title(avg_plot, "Average");
        Pulse {
            prev: NA,
            avg: ta::Ema::new(length),
            change_plot,
            avg_plot,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let c = (bar.close / self.prev - 1.0) * 100.0;
        self.prev = bar.close;
        out.set(self.change_plot, c);
        out.set(self.avg_plot, self.avg.next(c));
    }
}

taji::export!(Pulse);
```

1. **`#[derive(Clone)] pub struct Pulse`** holds the state: the previous close, which the indicator keeps itself, an `Ema` primitive and the two plot handles.
2. **`NAME` and `PANE`** name Pulse and draw it in a pane under the chart, not over the price.
3. **`new`** declares `length`, a whole number of bars from 2 up, 9 by default, and the two plots, and returns the starting state.
4. **`next`** runs once per bar and writes one number per plot with `out.set`.
5. **`taji::export!(Pulse)`** names the type the kernel runs.

Copy it beside the kernel's state:

```sh
cp docs/indicators/examples/first-indicator/pulse.rs "$W/pulse.rs"
```

## 3. Have the kernel check it

`write` sends the source to `indicators/write`, and the kernel answers its check report:

```sh
write() { v desk/$DESK/indicators/write "$(jq -n --rawfile source "$1" '{name: "pulse", source: $source}')"; }
write "$W/pulse.rs" | jq .
```

- The kernel compiles the source to WebAssembly with the `rustc` Taji ships, runs it over a fixed fixture of 1,024 synthetic 15-minute bars (not your chart's), and stores it as `pulse@1`: `definition` names it.
- `report.fault` is `null`, and each of the four invariants, `determinism`, `prefix`, `ticks_then_close` and `declared`, holds (`ok: true`).
- `report.plots` summarizes `change` (na on the first bar, which has no previous close) and `avg` (na until it has seen nine changes).

## 4. Bind it to the chart

Pane 1 is the first chart. The answer's `node` ends in the binding's id:

```sh
v desk/$DESK/chart/1/add_indicator '{"pane_id":1,"definition":"pulse","params":{}}' | tee "$W/bound.json"
BINDING=$(jq -r '.node | split("/") | last' "$W/bound.json")
```

The window, were it open, now draws Pulse in its own pane under SPY:

![Pulse in its own pane under a daily SPY chart: the percent change and its 9-bar average](examples/first-indicator/shot.png)

- The definition `pulse` follows the seated version (the newest unless reverted, and the next write runs), and `params: {}` takes the defaults, so the legend reads `Pulse 9`.

## 5. Read its rows

`GET /get/indicators` answers Arrow IPC with no JSON form; the kernel serves the window the same rows. `rows.py` prints the newest ten as JSON, or, given `definition`, the version that drew them. Yahoo's bars load after boot, so `rows` asks again until some arrive:

```sh
cat > "$W/rows.py" <<'PY'
import json, sys, pyarrow as pa

t = pa.ipc.open_stream(sys.stdin.buffer).read_all()
if t.num_rows == 0:
    sys.exit(1)
if sys.argv[1:] == ["definition"]:
    print(t.schema.metadata[b"definition"].decode())
else:
    rows = t.slice(max(0, t.num_rows - 10)).to_pylist()
    print(json.dumps(rows, indent=2, default=lambda v: v.isoformat()))
PY
rows() {
  until curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/get/indicators?chart=desk/$DESK/chart/1&binding=$BINDING" | .python/python "$W/rows.py" "$@" 2>/dev/null; do sleep 1; done
}
rows
```

You see the newest ten rows; yours differ with the market:

```json file="examples/first-indicator/pulse.json"
[
  {
    "start_dt": "2026-11-20T00:00:00+00:00",
    "change": 0.6842692450725218,
    "avg": 0.4917499624483713
  },
  {
    "start_dt": "2026-11-23T00:00:00+00:00",
    "change": 1.0268153948437497,
    "avg": 0.598763048927447
  },
  {
    "start_dt": "2026-11-24T00:00:00+00:00",
    "change": 0.4094764551038299,
    "avg": 0.5609057301627236
  },
  {
    "start_dt": "2026-11-25T00:00:00+00:00",
    "change": 1.6093795514127596,
    "avg": 0.7706004944127308
  },
  {
    "start_dt": "2026-11-27T00:00:00+00:00",
    "change": -0.01433383501756591,
    "avg": 0.6136136285266715
  },
  {
    "start_dt": "2026-11-30T00:00:00+00:00",
    "change": 0.30105368790769305,
    "avg": 0.5511016404028758
  },
  {
    "start_dt": "2026-12-01T00:00:00+00:00",
    "change": 0.35017508754375815,
    "avg": 0.5109163298310523
  },
  {
    "start_dt": "2026-12-02T00:00:00+00:00",
    "change": 0.5483549351944284,
    "avg": 0.5184040509037275
  },
  {
    "start_dt": "2026-12-03T00:00:00+00:00",
    "change": 1.0128196047878735,
    "avg": 0.6172871616805568
  },
  {
    "start_dt": "2026-12-04T00:00:00+00:00",
    "change": -1.058757537512267,
    "avg": 0.282078221841992
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

- Each row is keyed by the bar's open time, `start_dt`, with one column per plot. The schema's metadata carries the definition, and `fault` too when the instance has one.

## 6. Cause a refusal

Make the previous close depend a little on the clock, and write it:

```sh
sed 's|self.prev = bar.close;|self.prev = bar.close * (1.0 + std::time::UNIX_EPOCH.elapsed().unwrap().subsec_nanos() as f64 * 1e-15);|' "$W/pulse.rs" > "$W/noisy.rs"
write "$W/noisy.rs" | jq -c '{error, reason, errors: [.errors[] | {line, column}]}'
```

- The kernel refuses with status 422: `error` is `compile`, `reason` says `the source does not compile`, and `errors` holds rustc's own message at line 32, column 40: ``cannot find module or crate `std` in this scope``. An indicator compiles without `std`, so it has no clock to read.
- Nothing was stored: `rows definition` still prints `pulse@1`.

## 7. Fix it

Write the unchanged source again, then list what the desk holds:

```sh
write "$W/pulse.rs" | jq -c '{definition}'
find "$W/state/desks" -path "*indicators*" -type f | sed "s|.*/indicators/|indicators/|"
```

- `definition` reads `pulse@1`: the source equals the latest version, so the kernel answers that version and stores nothing.
- The listing holds `pulse/1.rs` alone: only what passed. Its compiled module sits in the kernel's cache, `indicators/cache/` under the state directory, so a restart does not compile it again.

Stop the kernel and remove the throwaway state:

```sh
v ui/quit '{}'
wait
rm -rf "$W"
```

## If something goes wrong

- **`boot` never returns.** The kernel did not start: read `$W/boot.log`, and check that `target/debug/taji` exists: `cargo build -p taji-open` above builds it.
- **`rows` never returns.** The chart has no bars: the keyless kernel reads them from Yahoo, so it needs the network.
- **`write` prints `"error":"compile"` or `"error":"check"`.** The kernel refused the source and stored nothing: `errors` holds rustc's messages, each at its line and column, and `.report.fault` says where a run faulted. Fix the source and write it again.

## Next

- [The indicator SDK](sdk.md): what a script may contain and what it may not.
- [How an indicator executes](execution.md): why a tick never changes a closed bar, and what a fault does.
- [Inputs](inputs.md): `length` as a setting, and the bars and data a script reads.
- [Outputs](outputs.md): plots, colour, drawings and what the window draws.
