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
