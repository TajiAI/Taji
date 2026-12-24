//! `taji plugin dev <dir> [--headless]`: a throwaway kernel under
//! `<dir>/target/dev/` that plays the plugin's `fixtures/` live through the
//! `taji-replay` source, the keyless sources off from boot ([`KEYLESS`]), the plugin's layers and
//! scripts bound to one chart. `target/dev/dev.json`, written last, says where
//! the kernel is and what is bound, or why the run failed, and `rows.json` holds
//! the kernel's live rows of every product ([`rows`]); each line printed
//! starts `dev: `. It returns only on a failure: a signal ends it, the kernel
//! stopped first ([`crate::exit_trace::at_signal`]).

mod recording;
mod rows;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Map, Value, json};

use crate::plugin_check::{fixtures, manifest, program, target_dir};
use crate::subcommands::{QUIT_WAIT, UI_WAIT, call, call_raw, open, stop};
use recording::Recording;

/// How long the kernel has to answer once spawned.
const BOOT_WAIT: Duration = Duration::from_secs(30);
/// How long one read or verb may take.
const ASK_WAIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(250);
const WATCH: Duration = Duration::from_secs(5);
/// The settings that switch off every source a fresh state seats with no key,
/// laid before boot so none is read at startup; `docs_capture.sh` lays them too.
const KEYLESS: &str = include_str!("plugin_dev/keyless.json");

/// The inherited `TAJI_*` variables the kernel keeps: none names state.
const KEPT: &[&str] = &[
    "TAJI_CLOCK",
    "TAJI_PYTHON",
    "TAJI_UNSANDBOXED",
    "TAJI_WINDOW",
    "TAJI_UI_DIR",
];

/// The kernel this run started; `port` once it answered there.
struct Kernel {
    child: Child,
    state: PathBuf,
    port: Option<u16>,
}

type Held = Arc<Mutex<Option<Kernel>>>;

fn say(line: &str) {
    println!("dev: {line}");
}

/// Runs the plugin at `dir` until a signal ends the process; answers only a failure.
pub fn dev(dir: &Path, headless: bool) -> Result<(), String> {
    let dir = std::path::absolute(dir).map_err(|e| {
        let why = format!("{}: {e}", dir.display());
        say(&why);
        why
    })?;
    let dev = dir.join("target/dev");
    let held = Held::default();
    let hook = held.clone();
    crate::exit_trace::at_signal(move || halt(&hook));
    let mut log = None;
    let mut ready = None;
    let why = match run(&dir, &dev, headless, &held, &mut log, &mut ready) {
        Ok(()) => return Ok(()),
        Err(why) => why,
    };
    let line = format!("dev: {why}");
    println!("{line}");
    halt(&held);
    let current = std::fs::read_to_string(dev.join("dev.json"))
        .ok()
        .map(|text| serde_json::from_str(&text).unwrap_or_default());
    if !owns(current.as_ref(), ready) {
        return Err(why);
    }
    let failed = std::fs::create_dir_all(&dev)
        .map_err(|e| format!("{}: {e}", dev.display()))
        .and_then(|()| write_json(&dev.join("dev.json"), &json!({ "error": line, "log": log })));
    if let Err(e) = failed {
        say(&e);
    }
    Err(why)
}

/// Whether a failed run may write `dev.json` over `current`, the one there
/// now: its own ready one (`ready` its kernel's pid), or none where it never
/// got ready. A ready run's `dev.json` gone means a newer run took the dir.
fn owns(current: Option<&Value>, ready: Option<u32>) -> bool {
    match (current, ready) {
        (None, None) => true,
        (Some(current), Some(pid)) => current["pid"] == pid,
        _ => false,
    }
}

/// The run: read the plugin, stop a previous kernel, lay `dev`, boot, bind the chart, write `dev.json` (`ready` then its
/// kernel's pid), open the window, then watch the kernel, failing once a loop
/// has played and a source's declared fill no served row fills.
fn run(
    dir: &Path,
    dev: &Path,
    headless: bool,
    held: &Held,
    log: &mut Option<PathBuf>,
    ready: &mut Option<u32>,
) -> Result<(), String> {
    let manifest = manifest(dir, taji_host::Kind::Dev)?;
    let process = manifest
        .process
        .as_ref()
        .ok_or_else(|| {
            format!(
                "{} has no [process]: plugin dev plays fixtures to a backend; check draws a pane from fixtures/",
                manifest.id
            )
        })?;
    if process.python.is_some() {
        return Err("a [process] python plugin is not run yet".into());
    }
    if process.bun.is_some() {
        return Err("a [process] bun plugin is not run yet".into());
    }
    let recording = Recording::of(&fixtures(dir, &manifest)?)?;
    for product in &recording.unplayed {
        say(&format!("fixtures/{product}.jsonl is not replayed"));
    }
    let run0 = process.run.first().map_or("", String::as_str);
    let program = program(dir, run0, target_dir(dir)?.as_deref())?;

    stop_previous(dev);
    if dev.exists() {
        std::fs::remove_dir_all(dev).map_err(|e| format!("{}: {e}", dev.display()))?;
    }
    lay(dir, dev, &manifest, &program, &recording)?;

    let state = dev.join("state");
    let kernel_log = state.join("taji.log");
    *log = Some(kernel_log.clone());
    let (port, pid) = boot(dev, &kernel_log, held)?;
    let ask = |line: &str, body: &Value| -> Result<Value, String> {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let (status, answer) = call(port, &state, line, &body, ASK_WAIT)?;
        if status != 200 {
            return Err(format!("{line}: {status} {answer}"));
        }
        serde_json::from_str(&answer).map_err(|e| format!("{line}: {e}"))
    };

    let listed = ask("GET /read/plugins", &Value::Null)?;
    for id in [manifest.id.as_str(), "taji-replay"] {
        let row = (listed.as_array().into_iter().flatten()).find(|row| row["id"] == id);
        match row {
            Some(row) if row["enabled"] == true => {}
            Some(row) => {
                return Err(format!(
                    "{id} is not enabled: {}",
                    row["reason"].as_str().unwrap_or_default()
                ));
            }
            None => {
                return Err(format!(
                    "{id} is not among the kernel's plugins: see {}",
                    kernel_log.display()
                ));
            }
        }
    }

    let off: Vec<String> = (serde_json::from_str::<Map<String, Value>>(KEYLESS)
        .map_err(|e| format!("keyless.json: {e}"))?
        .keys())
    .filter_map(|key| key.strip_prefix("data."))
    .map(str::to_string)
    .collect();

    let (anchor, period) = recording.clock;
    let to = now().div_euclid(60) * 60;
    let item = &recording.item;
    let bars = format!(
        "GET /get/bars?symbols={}&timeframe=1m&from={}&to={to}",
        utf8_percent_encode(item, NON_ALPHANUMERIC),
        to - period
    );
    let (status, body) = call_raw(port, &state, &bars, "", ASK_WAIT)?;
    let answered = if status == 200 {
        taji_host::decode(&body)?.rows.len()
    } else {
        0
    };
    let recorded = recording.bars.len();
    if answered < recorded {
        say(&format!(
            "candles {answered} of {recorded}: the session of {item} holds the rest"
        ));
    }

    let desk = ask(
        "POST /verb/desks/new",
        &json!({ "name": format!("{} dev", manifest.id) }),
    )?["desk"]
        .as_str()
        .ok_or("desks/new answered no desk")?
        .to_string();
    let chart = format!("desk/{desk}/chart");
    let definitions: Vec<&str> = (manifest.ui.iter().flat_map(|ui| &ui.layers))
        .map(|layer| layer.id.as_str())
        .chain(manifest.indicators.iter().map(|i| i.name.as_str()))
        .collect();
    let mut verbs = vec![
        ("set_symbol", json!({ "symbol": item })),
        ("set_timeframe", json!({ "timeframe": "1m" })),
    ];
    for definition in &definitions {
        verbs.push((
            "add_indicator",
            json!({ "definition": definition, "params": {} }),
        ));
    }
    for (verb, body) in verbs {
        ask(&format!("POST /verb/{chart}/{verb}"), &body)?;
    }
    let bound = ask(&format!("GET /read/{chart}/indicators"), &Value::Null)?;
    let bindings: Map<String, Value> = (bound.as_array().into_iter().flatten())
        .filter_map(|row| Some((row["definition"]["id"].as_str()?, row["id"].clone())))
        .filter(|(definition, _)| definitions.contains(definition))
        .map(|(definition, id)| (definition.to_string(), id))
        .collect();

    let products: Vec<String> = (manifest.products.iter())
        .map(|product| format!("{}.{}", manifest.id, product.name))
        .collect();
    let replay =
        crate::plugin_check::manifest(&dev.join("plugins/taji-replay"), taji_host::Kind::Dev)?;
    let declared = rows::declared(&[&manifest, &replay]);
    // A declared fill is read pinned to its source: at now where the source
    // reads the product at `history`, else streamed.
    let mut read: Vec<(String, String)> = Vec::new();
    let mut streamed: Vec<rows::Stream> = (products.iter()).map(|p| (None, p.clone())).collect();
    for (source, product, _, history) in &declared {
        if *history {
            let pair = (source.clone(), product.clone());
            if !read.contains(&pair) {
                read.push(pair);
            }
        } else {
            let stream = (Some(source.clone()), product.clone());
            if !streamed.contains(&stream) {
                streamed.push(stream);
            }
        }
    }
    let filled = rows::Filled::default();
    rows::hold(port, &state, &streamed, item, filled.clone())?;
    let rows = || {
        for (source, product) in &read {
            let served = rows::read_now(port, &state, source, product, item);
            rows::fold(&filled, source, product, served);
        }
        let rows = rows::read(port, &state, &products, item, period, now());
        write_json(&dev.join("rows.json"), &json!(rows))
    };
    rows()?;

    let written = json!({
        "url": format!("http://127.0.0.1:{port}"),
        "token_file": state.join("wire-token"),
        "log": kernel_log,
        "pid": pid,
        "plugin": manifest.id,
        "item": item,
        "desk": desk,
        "chart": chart,
        "bindings": bindings,
        "off": off,
        "candles": { "recorded": recorded, "answered": answered },
        "live": { "anchor": anchor, "period": period, "fixtures": recording.live.keys().collect::<Vec<_>>() },
        "rows": dev.join("rows.json"),
    });
    write_json(&dev.join("dev.json"), &written)?;
    *ready = Some(pid);
    say(&format!("ready {}", dev.join("dev.json").display()));

    if !headless && let Err(why) = open(port, &state, &[], UI_WAIT, UI_WAIT) {
        say(&format!("no window: {why}"));
    }

    // Every line has played once a loop has passed, its rows a watch later.
    let looped = Instant::now() + Duration::from_secs(period.unsigned_abs()) + WATCH;
    loop {
        std::thread::sleep(WATCH);
        if exited(held) {
            return Err(format!("the kernel exited: see {}", kernel_log.display()));
        }
        rows()?;
        if Instant::now() >= looped {
            let filled = filled.lock().unwrap_or_else(PoisonError::into_inner);
            let unfilled = rows::unfilled(&declared, &filled);
            if !unfilled.is_empty() {
                return Err(format!(
                    "a loop has played and a declared fill is unserved: {}",
                    unfilled.join(", ")
                ));
            }
        }
    }
}

/// The port and token file a previous run's kernel answers on, read from
/// `dev`'s `state/` alone: an edited or copied `dev.json` could name the
/// person's own Taji.
fn previous(dev: &Path) -> Option<(u16, PathBuf)> {
    let state = dev.join("state");
    let port = std::fs::read_to_string(state.join("wire-port")).ok()?;
    Some((port.trim().parse().ok()?, state.join("wire-token")))
}

/// Step 1: the kernel a previous run left, proven this dir's by a 200 under
/// its `state/`'s port and token, stopped there, then its group killed if the
/// pid its `dev.json` names outlives [`QUIT_WAIT`]. Unproven, nothing is
/// stopped or killed: after a reboot that pid can be anyone's. A failed stop
/// is said and the run goes on.
fn stop_previous(dev: &Path) {
    let Some((port, token)) = previous(dev) else {
        return;
    };
    let ours = call(
        port,
        &dev.join("state"),
        "GET /read/ui/clients",
        "",
        QUIT_WAIT,
    )
    .is_ok_and(|(status, _)| status == 200);
    if !ours {
        return;
    }
    match stop(port, &token, QUIT_WAIT, QUIT_WAIT, false) {
        Ok(said) => say(&said),
        Err(why) => say(&format!("the previous kernel did not stop: {why}")),
    }
    #[cfg(unix)]
    {
        let written: Option<Value> = std::fs::read_to_string(dev.join("dev.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        // 0 and 1 as a group are this process's own and every process.
        let Some(pid) = written
            .and_then(|written| libc::pid_t::try_from(written["pid"].as_u64()?).ok())
            .filter(|pid| *pid > 1)
        else {
            return;
        };
        let deadline = Instant::now() + QUIT_WAIT;
        while alive(pid) && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        if alive(pid) {
            say(&format!("the previous kernel {pid} is killed"));
            kill_group(pid);
        }
    }
}

/// Whether `pid` names a process this user may signal.
#[cfg(unix)]
fn alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing; it only asks whether `pid` names a process.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// SIGKILL to the process group `pid` leads, as the kernel does
/// ([`boot`]), so its plugins go with it; an empty group answers an error.
#[cfg(unix)]
fn kill_group(pid: libc::pid_t) {
    // SAFETY: a signal to a process group; callers pass a pid above 1.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
}

/// Step 3: `state/` with [`KEYLESS`] as its `settings.json`, `store/`, `home/skills/`, the plugin under
/// `plugins/<id>/` (its program copied, so a rebuild never swaps a running
/// binary) and `plugins/taji-replay/`.
fn lay(
    dir: &Path,
    dev: &Path,
    manifest: &taji_plugin::Manifest,
    program: &Path,
    recording: &Recording,
) -> Result<(), String> {
    for made in ["state", "store", "home/skills"] {
        let made = dev.join(made);
        std::fs::create_dir_all(&made).map_err(|e| format!("{}: {e}", made.display()))?;
    }
    let settings = dev.join("state/settings.json");
    std::fs::write(&settings, KEYLESS).map_err(|e| format!("{}: {e}", settings.display()))?;
    let own = dev.join("plugins").join(&manifest.id);
    let mut copies = vec![(dir.join("taji-plugin.toml"), own.join("taji-plugin.toml"))];
    if let Some(name) = program.file_name() {
        copies.push((program.to_path_buf(), own.join(name)));
    }
    for name in ["ui", "indicators"]
        .into_iter()
        .chain(manifest.skill.iter().map(String::as_str))
    {
        let from = dir.join(name);
        if from.exists() {
            copies.push((from, own.join(name)));
        }
    }
    for (from, to) in copies {
        to.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| crate::paths::copy_tree(&from, &to))
            .map_err(|e| format!("{} to {}: {e}", from.display(), to.display()))?;
    }
    recording::lay(
        recording,
        manifest.taji.as_deref().unwrap_or_default(),
        &dev.join("plugins/taji-replay"),
    )
}

/// The kernel's command: every inherited `TAJI_*` (of `inherited`'s names)
/// dropped but [`KEPT`], then the laid directories and the switches that keep
/// it headless, on a free port and off the network.
fn kernel_command(
    exe: &Path,
    dev: &Path,
    inherited: impl IntoIterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(exe);
    for name in inherited {
        let text = name.to_string_lossy();
        if text.starts_with("TAJI_") && !KEPT.contains(&text.as_ref()) {
            command.env_remove(&name);
        }
    }
    command
        .env("TAJI_STATE_DIR", dev.join("state"))
        .env("TAJI_STORE_DIR", dev.join("store"))
        .env("TAJI_HOME", dev.join("home"))
        .env("TAJI_PLUGINS", dev.join("plugins"))
        .env("TAJI_WIRE", "0")
        .env("TAJI_HEADLESS", "1")
        .env("TAJI_LOGO_URL", "")
        .env("TAJI_NO_UPDATE_CHECK", "1")
        .env("TAJI_NO_REPORT", "1");
    command
}

/// Step 4: the kernel spawned in its own process group, held in `held`, its
/// output to `state/boot.err`, which a failure names beside `log` (a kernel
/// that dies before its logger starts writes only the first); its
/// port and pid once `ui/clients` answers 200.
fn boot(dev: &Path, log: &Path, held: &Held) -> Result<(u16, u32), String> {
    let exe = taji_bun::exe();
    let boot_err = dev.join("state/boot.err");
    let out =
        std::fs::File::create(&boot_err).map_err(|e| format!("{}: {e}", boot_err.display()))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("{}: {e}", boot_err.display()))?;
    let mut command = kernel_command(&exe, dev, std::env::vars_os().map(|(name, _)| name));
    command.stdin(Stdio::null()).stdout(out).stderr(err);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = crate::home::no_window(&mut command)
        .spawn()
        .map_err(|e| format!("cannot start the kernel: {e}"))?;
    let pid = child.id();
    let state = dev.join("state");
    *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(Kernel {
        child,
        state: state.clone(),
        port: None,
    });
    let deadline = Instant::now() + BOOT_WAIT;
    while Instant::now() < deadline {
        if exited(held) {
            return Err(format!(
                "the kernel exited: see {} and {}",
                boot_err.display(),
                log.display()
            ));
        }
        let port = std::fs::read_to_string(state.join("wire-port"))
            .ok()
            .and_then(|port| port.trim().parse::<u16>().ok());
        if let Some(port) = port
            && call(port, &state, "GET /read/ui/clients", "", POLL)
                .is_ok_and(|(status, _)| status == 200)
        {
            if let Some(kernel) = held.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                kernel.port = Some(port);
            }
            return Ok((port, pid));
        }
        std::thread::sleep(POLL);
    }
    Err(format!(
        "the kernel did not answer within {BOOT_WAIT:?}: see {} and {}",
        boot_err.display(),
        log.display()
    ))
}

/// Whether the held kernel has exited; `false` once a stop took it.
fn exited(held: &Held) -> bool {
    let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
    held.as_mut()
        .is_some_and(|kernel| matches!(kernel.child.try_wait(), Ok(Some(_))))
}

/// Stops the held kernel: through its wire where it answered there and its
/// token is still on disk, given [`QUIT_WAIT`] to exit, then killed with its
/// process group either way, and waited out.
fn halt(held: &Held) {
    let taken = held.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(mut kernel) = taken else {
        return;
    };
    let token = kernel.state.join("wire-token");
    let mut grace = Duration::ZERO;
    if let Some(port) = kernel.port
        && token.exists()
    {
        match stop(port, &token, QUIT_WAIT, QUIT_WAIT, false) {
            Ok(_) => grace = QUIT_WAIT,
            Err(why) => say(&format!("the kernel did not stop: {why}")),
        }
    }
    let deadline = Instant::now() + grace;
    while matches!(kernel.child.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(kernel.child.id()) {
        kill_group(pid);
    }
    #[cfg(not(unix))]
    // An exited child's kill fails, and the wait below answers either way.
    let _ = kernel.child.kill();
    if let Err(e) = kernel.child.wait() {
        say(&format!("the kernel's wait failed: {e}"));
    }
}

/// `value` at `path`, written to a temporary name first, so its presence means it is whole.
fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, format!("{value}\n"))
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn now() -> i64 {
    let since = taji_types::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_dev_the_kernel_drops_an_inherited_taji_state_variable_and_sets_its_own() {
        let dev = Path::new("/p/target/dev");
        let inherited = [
            "TAJI_SNAPSHOT_OUT",
            "TAJI_PYTHON",
            "TAJI_CLOCK",
            "TAJI_STATE_DIR",
            "HOME",
        ]
        .map(OsString::from);
        let command = kernel_command(Path::new("/bin/taji"), dev, inherited);
        let envs: std::collections::BTreeMap<String, Option<String>> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        let set = |value: &str| Some(Some(value.to_string()));
        assert_eq!(envs.get("TAJI_SNAPSHOT_OUT"), Some(&None), "{envs:?}");
        for kept in ["TAJI_PYTHON", "TAJI_CLOCK"] {
            assert_eq!(envs.get(kept), None, "kept as inherited: {envs:?}");
        }
        assert_eq!(envs.get("HOME"), None, "{envs:?}");
        let under = |leaf: &str| dev.join(leaf).to_string_lossy().into_owned();
        for (name, value) in [
            ("TAJI_STATE_DIR", under("state").as_str()),
            ("TAJI_STORE_DIR", under("store").as_str()),
            ("TAJI_HOME", under("home").as_str()),
            ("TAJI_PLUGINS", under("plugins").as_str()),
            ("TAJI_WIRE", "0"),
            ("TAJI_HEADLESS", "1"),
            ("TAJI_LOGO_URL", ""),
            ("TAJI_NO_UPDATE_CHECK", "1"),
            ("TAJI_NO_REPORT", "1"),
        ] {
            assert_eq!(envs.get(name).cloned(), set(value), "{name}");
        }
    }

    #[cfg(unix)]
    fn closed_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    #[cfg(unix)]
    #[test]
    fn plugin_dev_halt_ends_a_kernel_whose_token_is_gone() {
        let state = tempfile::tempdir().unwrap();
        let mut command = Command::new("sleep");
        command.arg("60");
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command.spawn().unwrap();
        let pid = child.id() as libc::pid_t;
        let held = Held::default();
        *held.lock().unwrap() = Some(Kernel {
            child,
            state: state.path().to_path_buf(),
            port: Some(closed_port()),
        });
        halt(&held);
        // SAFETY: signal 0 sends nothing; a reaped child is no process.
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "pid {pid} is not reaped");
    }

    #[test]
    fn plugin_dev_a_previous_run_is_reached_through_its_state_alone() {
        let dev = tempfile::tempdir().unwrap();
        let written = json!({
            "url": "http://127.0.0.1:7780",
            "token_file": "/elsewhere/wire-token",
            "pid": 1,
        });
        write_json(&dev.path().join("dev.json"), &written).unwrap();
        assert_eq!(previous(dev.path()), None);
        let state = dev.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("wire-port"), "7791\n").unwrap();
        assert_eq!(previous(dev.path()), Some((7791, state.join("wire-token"))));
    }

    #[cfg(unix)]
    #[test]
    fn plugin_dev_a_stale_dev_json_pid_with_no_listener_is_never_killed() {
        use std::io::Write as _;
        let dev = tempfile::tempdir().unwrap();
        // Exits by itself on the line written below: a kill sent by
        // `stop_previous` is already pending then and wins, so a clean exit
        // proves none was sent.
        let mut command = Command::new("sh");
        command.args(["-c", "read line"]).stdin(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().unwrap();
        write_json(&dev.path().join("dev.json"), &json!({ "pid": child.id() })).unwrap();
        stop_previous(dev.path());
        let _ = writeln!(child.stdin.take().unwrap());
        let status = child.wait().unwrap();
        assert!(
            status.success(),
            "an unproven pid's group was killed: {status}"
        );
    }

    #[test]
    fn plugin_dev_a_failure_writes_only_its_own_dev_json() {
        let ready = json!({ "pid": 42 });
        assert!(owns(None, None), "a run never ready, into its emptied dir");
        assert!(owns(Some(&ready), Some(42)), "its own ready dev.json");
        assert!(
            !owns(Some(&json!({ "pid": 43 })), Some(42)),
            "a newer run's"
        );
        assert!(
            !owns(None, Some(42)),
            "removed by a newer run, whose dir it is"
        );
        assert!(!owns(Some(&ready), None), "a previous run's, still running");
    }

    /// Refused before a previous run's `target/dev` is emptied.
    #[test]
    fn plugin_dev_refuses_a_dir_it_cannot_play_and_keeps_its_target_dev() {
        let refused = |files: &[(&str, &str)]| {
            let dir = tempfile::tempdir().unwrap();
            let keep = dir.path().join("target/dev/keep");
            std::fs::create_dir_all(keep.parent().unwrap()).unwrap();
            std::fs::write(&keep, "").unwrap();
            for (file, text) in files {
                let path = dir.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            let why = dev(dir.path(), true).unwrap_err();
            assert!(keep.exists(), "{why}");
            why
        };
        let why = refused(&[]);
        assert!(why.starts_with("FAIL manifest: "), "{why}");
        let bun = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.ts\"]\n\n[process.bun]\n";
        assert_eq!(
            refused(&[("taji-plugin.toml", bun), ("main.ts", "")]),
            "a [process] bun plugin is not run yet"
        );
        let sectors = Path::new(env!("TAJI_CHECKOUT")).join("plugins/taji-sectors");
        let [manifest, members] = ["taji-plugin.toml", "fixtures/constituents.jsonl"]
            .map(|file| std::fs::read_to_string(sectors.join(file)).unwrap());
        assert_eq!(
            refused(&[
                ("taji-plugin.toml", &manifest),
                ("fixtures/constituents.jsonl", &members)
            ]),
            "taji-sectors has no [process]: plugin dev plays fixtures to a backend; check draws a pane from fixtures/"
        );
    }

    #[test]
    fn plugin_dev_lays_the_keyless_sources_off_before_boot() {
        let gex = Path::new(env!("TAJI_CHECKOUT")).join("plugins/taji-gex");
        let manifest = manifest(&gex, taji_host::Kind::Dev).unwrap();
        let recording = Recording::of(&fixtures(&gex, &manifest).unwrap()).unwrap();
        let dev = tempfile::tempdir().unwrap();
        let program = gex.join("taji-plugin.toml");
        lay(&gex, dev.path(), &manifest, &program, &recording).unwrap();
        let settings = std::fs::read_to_string(dev.path().join("state/settings.json"));
        let settings: Value =
            serde_json::from_str(&settings.unwrap_or_default()).unwrap_or_default();
        for provider in [
            "yahoo",
            "edgar",
            "cboe-daily",
            "ssga",
            "coinbase",
            "kraken",
            "bitstamp",
        ] {
            assert_eq!(settings[format!("data.{provider}")], false, "{settings}");
        }
    }
}
