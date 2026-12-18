# Sidecars and children

**A process plugin can run programs beside its own: sidecars, which its manifest declares and the kernel keeps running with its process, and children, each started by the kernel when its process asks, up to its manifest's `max` at once. The kernel starts every one of them in the OS sandbox, under the plugin's own grants, and a plugin may also run from the moment Taji starts.** What you build here is a process plugin with helpers; what it can reach stays what its manifest grants.

A sidecar suits a long-lived helper: a counter, a cache, a connection kept open for the plugin. A child suits one piece of work, such as a build or a scan, that the plugin hands off and waits for. Neither is a plugin of its own: each belongs to its plugin, reaches only what the plugin may, and ends with it.

```mermaid
flowchart LR
  kernel["Kernel"] -->|"stdio"| process["Plugin process"]
  kernel -->|"starts after its hello"| sidecar["Sidecar"]
  process -->|"child ask"| kernel
  kernel -->|"starts"| child["Child"]
  process ---|"socket"| sidecar
  process ---|"socket"| child
  sidecar -->|"CONNECT"| proxy["Proxies of their own"]
  child -.->|"net: parent"| proxy
  proxy --> hosts["The plugin's hosts"]
```

Read it from the left. The kernel starts the plugin's process and, once the process has said its hello, each of its sidecars. The process asks the kernel for a child, and the kernel starts it. All three run in the OS sandbox; the process reaches each helper over a Unix socket in the helper's own directory, and a helper reaches the network only through a proxy of its own, to the hosts its plugin's manifest grants, and a child only when it asks for it.

## What are sidecars and children?

Both are programs of the plugin's own package, started, logged, grouped and ended by the kernel's supervisor. They differ in who starts them and how long they live.

| | Sidecar | Child |
|---|---|---|
| Declared by | a `[[sidecars]]` row ([the manifest](manifest.md#sidecars)) | `[process.children]`, then a `child` ask from the process ([the protocol](protocol.md#child)) |
| Starts | after each hello of its process | when its process asks; at most `max` (1 to 8) run at once |
| Ends | with its process, asked: its stdin closed, 10 s, then its process group killed | on its own, past its ceiling, or with the run of its process that asked |
| After an exit it did not ask for | started again after 1, 2, 4, then 8 s; off after its fifth in 10 minutes, until Taji restarts or the plugin is loaded again | never started again; its process is told `ended` |
| Runs in | `<state dir>/plugins/<id>/data/sidecars/<name>/`, inside its plugin's `data` | its own directory, `<state dir>/plugins/<id>/children/<k>/`, outside `data`, which is also its `HOME` and `TMPDIR` |
| Reads and writes | reads its package (with `runtime = "bun"`, also Taji's Bun) and writes its plugin's `data` and `tmp`; not its process's other reads, such as its children's directories or its runtime | reads its package and its own directory, writes its own directory; more only as its ask names |
| Its variables | its process's `HOME`, `TMPDIR` and `TAJI_PLUGIN`, never `TAJI_RELAY` or `TAJI_SITE` | `HOME` and `TMPDIR` its own directory, `PATH` `/usr/bin:/bin`, `TAJI_PLUGIN` and the names its ask sets, never `TAJI_RELAY` or `TAJI_SITE` |
| Its network | a proxy of its own to its plugin's hosts | none, or with `net: "parent"` a proxy of its own to its plugin's hosts |
| Its memory | 4 GiB of physical footprint over its process tree | 4 GiB of physical footprint over its tree, and its plugin's children 8 GiB together, the newest ended first past it |
| Its priority | its process's | lowered (`nice` 10 on Linux and macOS) |
| Its log | `<state dir>/plugins/<id>/run/sidecar-<name>.log` | `<state dir>/plugins/<id>/run/child-<k>.log`, its stdout and stderr both |

Neither exit counts against the plugin's own process, so a helper that keeps failing never turns its plugin off, and a child's exit is never a sidecar's. There is no CPU limit on either.

A `[[sidecars]]` row's `run[0]` is a program inside the plugin's directory, as `[process] run[0]` is, and `runtime = "bun"` runs it as a script on Taji's own Bun, in the sandbox. A child's `argv[0]` is `code/<path>`, a program of the package, or `data/<path>`, one the plugin keeps in its `data`.

## Who confines each program?

What a helper may run as follows from who built its plugin, never from anything the plugin declares: no manifest key widens it.

| The plugin | Its sidecars | Its children |
|---|---|---|
| Compiled into the kernel | the build's own program beside the kernel's binary, started only through its `[[sidecars]]` row and `taji_plugin::launch`, outside the sandbox, as you | none: it speaks no protocol |
| A process plugin: shipped with Taji, installed from a registry, or in `TAJI_PLUGINS` | in the sandbox, under its plugin's policy and hosts; `run[0]` inside its package | in the sandbox, capped at its plugin's grants |
| Written by your agent | refused at the write, `409 manifest` | refused at the write, `409 manifest` |

A process plugin's own process runs in the sandbox whatever its source, and no process plugin's program runs outside it. One compiled-in plugin runs a helper outside it today: [Tailscale](../../plugins/tailscale/README.md)'s `tailscale` (its network needs UDP, which the proxy does not carry). It starts on an exact environment, its own `HOME` and `TMPDIR` under `<state dir>/plugins/<id>/run/sidecar-<name>/`, `PATH` `/usr/bin:/bin` and the kernel's proxy variables, and nothing else. It still runs as you, so it can do whatever a program of yours can; [Security](../architecture/security.md) names what that leaves open. The plugins list marks such a helper `confined: false`, and the window's card says it runs outside the sandbox.

## What does a plugin with helpers look like at work?

`sidecars` is a process plugin in Rust on `taji-sdk` with one verb, `sidecars/range`, a sidecar `tally`, and a child it asks for on each call. It runs from Taji's start, and it reads samplefeed's made-up SPY bars, so it needs no key, venue or network. A plugin's `get` of bars reads only what Taji holds, so the example reads them through the wire first (`GET /get/bars?symbols=equity:SPY&timeframe=1m&limit=390`). Its manifest:

```toml file="examples/sidecars/sidecars/taji-plugin.toml" title="taji-plugin.toml"
id = "sidecars"
name = "Sidecars"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["sidecars"]
start = "boot"

[process.children]
max = 2

[[sidecars]]
name = "tally"
run = ["sidecars", "tally"]

[grants]
reads = ["bars"]

[[kernel.verbs]]
route = "sidecars/range"
name = "sidecars_range"
description = "A symbol's range over its last 390 one-minute bars, found by a child the plugin starts in the sandbox: `{symbol, bars, high, low, child, kept}`, `kept` how many ranges of the symbol its sidecar has counted since it started."
schema = { type = "object", properties = { symbol = { type = "string" } }, required = ["symbol"] }
scopes = ["local", "agent"]
```

Its program is the plugin, the sidecar and the child at once, picked by its first argument:

```rust file="examples/sidecars/sidecars/src/main.rs" title="src/main.rs"
//! A process plugin with helpers: it runs from Taji's start (`start = "boot"`) beside
//! its sidecar `tally`, and `sidecars/range {symbol}` reads the symbol's last 390
//! one-minute bars, has a child find their range, and has `tally` count it. One
//! program is all three: `tally` or `range` as its first argument names the helper it
//! runs as. Each helper answers on a Unix socket in its working directory, so this
//! plugin is for Linux and macOS.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use taji_sdk::hub::Bars;
use taji_sdk::{Child, Decimal, Refusal, serve};

/// The socket a helper binds in its working directory: one byte, so its whole path,
/// by which the plugin connects, fits `sun_path`.
const SOCKET: &str = "s";
/// How long the plugin waits for a helper's socket and for its answer, `tally` for a
/// line, and a child for the plugin.
const WAIT: Duration = Duration::from_secs(10);

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("tally") => tally(),
        Some("range") => range(args),
        _ => plugin(),
    }
}

fn plugin() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("sidecars/range", |cx, call| {
            let Some(Value::String(symbol)) = call.args.get("symbol") else {
                return Err(Refusal::new(400, "bad_args", "`symbol` is a string"));
            };
            let bars = cx.get(
                &Bars::of(format!("equity:{symbol}"))
                    .word("timeframe", "1m")
                    .limit(390),
            )?;
            if bars.rows.is_empty() {
                return Err(Refusal::new(
                    404,
                    "no_bars",
                    format!("no 1m bars of {symbol}"),
                ));
            }
            let argv = ["code/sidecars".to_string(), "range".to_string()]
                .into_iter()
                .chain(bars.rows.iter().map(|b| format!("{},{}", b.high, b.low)));
            let child = cx.child(Child::new(argv))?;
            let found: Value = said(&reach(|| child.connect(SOCKET), None)?)?;
            let tally = tally_socket(std::env::var_os("HOME"))?;
            let kept: u64 = said(&reach(|| UnixStream::connect(&tally), Some(symbol))?)?;
            Ok(json!({
                "symbol": symbol,
                "bars": bars.rows.len(),
                "high": found["high"],
                "low": found["low"],
                "child": child.name(),
                "kept": kept,
            }))
        })
        .on_ended(|_, ended| {
            eprintln!(
                "child {} ended: status {:?}, {}",
                ended.child,
                ended.status,
                ended.why.as_deref().unwrap_or("its own end")
            );
        });
    });
}

/// Where `tally` binds its socket, by its path under the plugin's `HOME`.
fn tally_socket(home: Option<OsString>) -> Result<PathBuf, Refusal> {
    let home =
        home.ok_or_else(|| Refusal::new(502, "helper", "a helper's socket: HOME is not set"))?;
    Ok(PathBuf::from(home).join("sidecars/tally").join(SOCKET))
}

/// The line a helper answers on a connection `connect` makes once the helper has bound
/// its socket, after `line` where one is sent; refused once `WAIT` passes without its
/// socket, or without its answer.
fn reach(
    connect: impl Fn() -> io::Result<UnixStream>,
    line: Option<&str>,
) -> Result<String, Refusal> {
    let refused = |e: io::Error| Refusal::new(502, "helper", format!("a helper's socket: {e}"));
    let since = Instant::now();
    let stream = loop {
        match connect() {
            Ok(stream) => break stream,
            Err(e) if since.elapsed() > WAIT => return Err(refused(e)),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    bounded(&stream).map_err(refused)?;
    if let Some(line) = line {
        writeln!(&stream, "{line}").map_err(refused)?;
    }
    let mut answer = String::new();
    BufReader::new(&stream)
        .read_line(&mut answer)
        .map_err(refused)?;
    Ok(answer)
}

/// A helper's answer read as `T`.
fn said<T: std::str::FromStr>(answer: &str) -> Result<T, Refusal> {
    answer.trim().parse().map_err(|_| {
        Refusal::new(
            502,
            "helper",
            format!("a helper answered `{}`", answer.trim()),
        )
    })
}

/// The sidecar: it counts the ranges the plugin found, by symbol, until its stdin ends.
fn tally() {
    ends_with_stdin();
    // The socket an earlier run of this sidecar left.
    let _ = std::fs::remove_file(SOCKET);
    let listener =
        UnixListener::bind(SOCKET).unwrap_or_else(|e| quit(&format!("bind {SOCKET}: {e}")));
    eprintln!("tally: counting on {SOCKET}");
    count(listener);
}

/// Answers each connection to `listener` with how many of its line it has been sent,
/// each on a thread of its own: any program running as you can reach the socket, so one
/// that sends no line holds only its own thread, and that for `WAIT` at most.
fn count(listener: UnixListener) {
    let kept: Arc<Mutex<BTreeMap<String, u64>>> = Arc::default();
    for stream in listener.incoming().flatten() {
        let kept = Arc::clone(&kept);
        std::thread::spawn(move || {
            let mut symbol = String::new();
            if bounded(&stream).is_err() || BufReader::new(&stream).read_line(&mut symbol).is_err()
            {
                return;
            }
            let n = {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                let n = kept.entry(symbol.trim().to_string()).or_default();
                *n += 1;
                *n
            };
            let _ = writeln!(&stream, "{n}");
        });
    }
}

/// Bounds each read and write on `stream` by `WAIT`.
fn bounded(stream: &UnixStream) -> io::Result<()> {
    stream.set_read_timeout(Some(WAIT))?;
    stream.set_write_timeout(Some(WAIT))
}

/// The child: the highest high and lowest low of `bars`, each `<high>,<low>`, written
/// as one line to the first reader of its socket.
fn range(bars: impl Iterator<Item = String>) {
    ends_with_stdin();
    let (mut high, mut low) = (Decimal::MIN, Decimal::MAX);
    for bar in bars {
        let parsed = bar
            .split_once(',')
            .and_then(|(h, l)| Some((h.parse().ok()?, l.parse().ok()?)));
        let Some((h, l)) = parsed else {
            quit(&format!("`{bar}` is not <high>,<low>"));
        };
        (high, low) = (high.max(h), low.min(l));
    }
    let listener =
        UnixListener::bind(SOCKET).unwrap_or_else(|e| quit(&format!("bind {SOCKET}: {e}")));
    std::thread::spawn(|| {
        std::thread::sleep(WAIT * 2);
        quit("no reader came");
    });
    let (stream, _) = listener
        .accept()
        .unwrap_or_else(|e| quit(&format!("accept: {e}")));
    let found = json!({ "high": high.to_string(), "low": low.to_string() });
    if let Err(e) = writeln!(&stream, "{found}") {
        quit(&format!("write: {e}"));
    }
}

/// Exits once stdin ends: the kernel closes it to end a helper.
fn ends_with_stdin() {
    std::thread::spawn(|| {
        let _ = io::copy(&mut io::stdin(), &mut io::sink());
        std::process::exit(0);
    });
}

fn quit(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests;
```

1. **`start = "boot"`** starts the process as soon as the plugin is seated, with no call, and starts it again after each exit while it is seated ([What runs from boot?](#what-runs-from-boot)).
2. **`[process.children] max = 2`** lets the process ask for children, two at a time at most. It declares no `env`, so an ask may set no variable.
3. **`[[sidecars]] name = "tally"`** runs the same program as `sidecars tally` beside the process once it has said its hello. The plugin declares no `[grants] net`, so neither its sidecar nor its child reaches any host.
4. **`tally()`** binds the socket `s` in its working directory, `$HOME/sidecars/tally/`, and answers each connection with how many times it has been sent that line. It exits when its stdin ends, which is how the kernel asks a helper to stop.
5. **`cx.child(Child::new(argv))`** asks for a child that runs `code/sidecars range` with each bar's high and low as its arguments. The kernel answers with the child's name, `1`, and its directory once it runs.
6. **`range()`** finds the highest high and lowest low, binds `s` in its own directory and writes them as one line to its first reader. **`child.connect(SOCKET)`** connects to that socket by its path under the plugin's `HOME`.
7. **`reach(|| UnixStream::connect(&tally), Some(symbol))`** sends the symbol to `tally`, whose answer is `kept`.
8. **`on_ended`** is told the child's end, its exit status and, where a ceiling ended it, the ceiling's sentence; the example writes it to the plugin's log.

Staged in `TAJI_PLUGINS`, the plugin started with Taji, and `POST /verb/sidecars/range` with `{"symbol": "SPY"}` answered:

```json file="examples/sidecars/range.json"
{
  "bars": 390,
  "child": "1",
  "high": "141.92",
  "kept": 1,
  "low": "140.16",
  "symbol": "SPY"
}
```

*Captured 2026-12-04 on a keyless headless kernel, with the plugin staged in `TAJI_PLUGINS`, reading samplefeed's made-up minute bars.*

`bars` is the 390 one-minute bars the plugin read, `high` and `low` their range as its child found it, `child` the child's name, and `kept` how many ranges of SPY `tally` has counted since it started.

## How does a plugin reach its helpers?

Over a Unix socket each helper binds in its own working directory, by a short name:

- **A sidecar** runs in `$HOME/sidecars/<name>/`, inside the plugin's `data`, which both write. The process connects to `$HOME/sidecars/<name>/<socket>`.
- **A child** runs in the `dir` its ask answered, `../children/<k>`, relative to the plugin's `HOME`. Its process reads that directory but cannot write it, and no other sandboxed program can, so nothing the plugin leaves in `data` steers where a child starts. The process connects to `$HOME/<sockets>/<socket>`, `sockets` its ask's answer: off macOS the child's directory, `../children/<k>`; on macOS `../tmp/children/<k>`, where the kernel mirrors each socket the child binds and relays each connection, since Seatbelt denies the process's connect under its read-only grant of `children`, which stays read-only because a write grant would let the plugin redirect its child's grants. `taji-sdk`'s `ChildId::connect` does it by the socket's name. On macOS a socket is reached while the process that last bound or listened on it is alive in the child's process group (a holder whose binder exited calls `listen` again), and no file descriptor crosses the relay.

A socket's whole path must fit the system's limit, 107 bytes on Linux and 103 on macOS, so a child whose socket, named with one byte, would not fit is refused `500 spawn`, naming the length. Keep the name short; a state directory with a long path leaves less room.

Any program running as you can reach either socket. Carry no key, token or order authority over it.

## What runs from boot?

`[process] start = "boot"` starts the process at its seat, with no call, and again after each exit while it is seated, after the same 1, 2, 4, then 8 s; its fifth exit in 10 minutes turns it off until the next boot, as any process plugin's. The kernel pings it every 10 s, and an unanswered ping counts as an exit. Its sidecars start after each hello, as any process plugin's do.

Where the plugin comes from decides whether it waits for you:

| Source | At boot |
|---|---|
| `TAJI_PLUGINS` | starts, with no consent: it is the plugin you are building |
| Installed from a registry | starts once installed: the install's consent lines hold `Runs from the moment Taji starts, whether or not anything reads it.`, which the window's install page shows; an install by `wire-token` shows no page ([P6](../architecture/constraints.md#p6-installing-a-plugin-is-your-act-a-plugin-your-agent-writes-starts-named-and-you-stop-it)'s gap) |
| Shipped with Taji | waits until you consent by hand in Taji's window ([below](#how-do-you-consent-to-a-plugin-shipped-to-run-from-boot)) |
| Written by your agent | refused at the write, `409 manifest` |

A plugin that runs from boot reads, streams and keeps its state while nothing calls it, so the consent page names that line beside its others. A sidecar or a child reaches nothing its plugin cannot, so neither asks for consent of its own; each adds a line to the consent page all the same (`Runs <program> in the sandbox as its helper “<name>”, reaching only its own hosts.`, `Starts up to <max> programs of its own in the sandbox, each reaching at most its own hosts.`).

## How do you consent to a plugin shipped to run from boot?

A plugin shipped with Taji shows no install page, so one that runs from boot would otherwise start unseen. It boots waiting instead: its `GET /read/plugins` row reads `enabled: false`, `reason: "consent"` and `consent: {lines, digest}`, and nothing of it runs or serves.

1. The window's **Turn on** posts `POST /verb/plugins/enable` with `{id}`, which answers `409 consent` with the plugin's `lines` and their `digest`, as its row does. The window draws them on a consent page like an install's.
2. The page's **Turn on** posts `{id, digest}` with the digest of the lines you read. The kernel records your consent and starts the plugin, and every launch after starts it while its lines are the ones you consented to. A new Taji whose plugin changes a line makes it wait again.
3. `POST /verb/plugins/disable` forgets your consent and ends its process, its sidecars and its children, uncounted; its row reads `reason: "consent"` again.

Only the window's by-hand token consents: `wire-token`, a plain `sheet` token and the phone's door are refused `403 hand`, and the agent's token `403 scope`. Turning it off needs no hand, so a script holding `wire-token` can turn it off, and it then waits for your click. [Use plugins](../guide/plugins.md#turn-one-off-and-on-and-remove-one) shows the window's side. A compiled-in plugin is part of the kernel and asks for no consent; when its helpers start is [P6](../architecture/constraints.md#p6-installing-a-plugin-is-your-act-a-plugin-your-agent-writes-starts-named-and-you-stop-it)'s.

## Which plugin ids are reserved?

Every id the package's own `plugins/` directory holds, the four features included. In the app, a `TAJI_PLUGINS` copy of one is a refused row whose `reason` names the package's directory, whatever [`TAJI_BUNDLED`](../reference/configuration.md#taji_bundled) names, and so is a copy in another `TAJI_BUNDLED` directory and a plugin claiming one of its routes; installing or writing one is refused too. An id that only a `TAJI_BUNDLED` directory holds stays replaceable, so a kernel built from a checkout, which has no package beside it, still loads your `TAJI_PLUGINS` copy of a feature in its place.

## How do you see a helper at work?

- **The plugins list.** `GET /read/plugins` lists each row's `sidecars` as `{name, confined}`.
- **Health.** `GET /read/plugins/<id>/health` holds one row of `processes` per program: `main`, the plugin's own (none for a compiled-in plugin), `sidecar:<name>` each sidecar's, `child:<k>` for up to 16 children, each still running, then the newest that ended, and `strategy:<desk>/<name>` each strategy of its that Taji runs armed. Each row holds its newest faults (`exit`, `ceiling`, `start`, and `off`, whose sentence says what starts the helper again) and its log's newest 50 lines. A sidecar's or child's lines reach only the `local` and `sheet` tokens; the agent's and a page's read `null`, because a helper's log can hold a sign-in link.
- **On disk.** Each helper's log and pid file lie in `<state dir>/plugins/<id>/run/`. The log rotates at 10 MiB.

## What does the sandbox not bound?

- **CPU and disk.** No helper has a CPU limit, and no plugin a disk limit.
- **Memory outside its tree.** Each ceiling counts the physical footprint of the program's process tree: on macOS each process's own, on Linux its proportional share (`Pss`), on Windows its private bytes, so a file each process maps counts once at most. Memory held in a memfd or a file on a tmpfs, `/tmp` and `/dev/shm` included, is not counted.
- **A key.** A sidecar or a child gets no relay, so a plugin that signs in reaches its hosts from its helpers without its key.
- **A shut sandbox.** On a host whose sandbox does not hold, no process plugin starts, so none of its helpers. On Windows a child ask answers `503 sandbox` until its sandbox has been probed there.
- **Bun on Windows.** A process plugin's `runtime = "bun"` row does not start on Windows, whose sandbox runs no Bun ([oven-sh/bun#48581](https://github.com/oven-sh/bun/issues/48581)); its log says so. A native program does.

## See also

- [The manifest](manifest.md#process): `start`, `[process.children]` and `[[sidecars]]`, key by key.
- [The process protocol](protocol.md#child): the `child` ask, its refusals and the `ended` call.
- [Use plugins](../guide/plugins.md): the window's switch and consent page for a plugin shipped with Taji.
- [Security](../architecture/security.md): what the sandbox, the proxy and a helper outside the sandbox hold back.
