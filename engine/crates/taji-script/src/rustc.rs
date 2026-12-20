//! rustc, the compiler of a written indicator (M7i decisions 2 to 5): the author's `indicator.rs` under a
//! crate root Taji writes, built by bare `rustc` twice against the bundle (an rlib, then `shim.rs` as the
//! `cdylib`), with the environment cleared, one compile at a time in the process, and each rustc killed with
//! its process group past [`WALL`] or [`RESIDENT`]. A refusal is rustc's own error-level diagnostics.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::floor;

/// The crate root around the author's file, so rustc names `indicator.rs` and its lines and columns as written.
pub const ROOT: &str = "#![no_std]\n#![forbid(unsafe_code)]\nextern crate alloc;\n#[path = \"indicator.rs\"]\nmod author;\npub use author::*;\n";
const AUTHOR: &str = "indicator.rs";
const MODULE: &str = "module.wasm";
/// How every compile of an indicator generates code, the native build's in `tests/native.rs` too, so an
/// overflow panics in both or in neither.
pub const COMMON: [&str; 6] = [
    "--edition",
    "2024",
    "-C",
    "opt-level=3",
    "-C",
    "overflow-checks=on",
];
/// The author's rlib's own arguments, natively too.
pub const RLIB: [&str; 6] = [
    "--crate-name",
    "indicator",
    "--crate-type",
    "rlib",
    "-F",
    "unsafe_code",
];
/// The kernel's two compiles' arguments beside [`COMMON`] but the ones naming a path, which
/// [`Toolchain::arguments`] adds.
const WASM: [&str; 3] = ["--target", "wasm32-unknown-unknown", "--error-format=json"];
/// The module's own arguments, before `indicator=<rlib>`: the 64 KiB stack, and the 4 MiB cap declared so
/// static data past it fails at link.
const CDYLIB: [&str; 9] = [
    "--crate-type",
    "cdylib",
    "-C",
    "strip=debuginfo",
    "-C",
    "link-arg=-zstack-size=65536",
    "-C",
    "link-arg=--max-memory=4194304",
    "--extern",
];
// A hang guard, not a speed bound.
const WALL: Duration = Duration::from_secs(60);
const RESIDENT: u64 = 1 << 30;
const POLL: Duration = Duration::from_millis(50);
/// What one compile answers at most: one source can make rustc print tens of MB.
const KEPT: usize = 20;
const RENDERED: usize = 1 << 20;
const NO_EXPORT: &str = "add `taji::export!(YourType);` after your `impl Indicator`";

thread_local! {
    // Per thread, since a compile runs on its caller's: a test counts its own compiles while others run.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}
/// Held across a whole compile, so two compilers never run near the limits at once.
static ONE: Mutex<()> = Mutex::new(());

/// How many times this thread has started rustc to compile.
pub fn rustc_runs() -> u64 {
    RUNS.get()
}

/// `line` and `column` are 1-based, `column` in characters; line 0 means no position.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct Diagnostic {
    /// The line of the fault, 1-based; 0 is no position.
    pub line: u32,
    /// The column of the fault, 1-based, in characters.
    pub column: u32,
    /// What the compiler found wrong.
    pub message: String,
}

/// `message` as the one diagnostic of a refusal with no position.
pub(crate) fn refused(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        line: 0,
        column: 0,
        message,
    }]
}

/// Why no compiler is at `looked`: every package ships one, so its install is incomplete.
fn absent(looked: &Path) -> String {
    format!(
        "no Rust compiler at {}: Taji's install is incomplete",
        looked.display()
    )
}

/// Whether this process has its compiler, else the sentence saying why not: never a fault of a source.
///
/// # Errors
/// No bundle beside the kernel.
pub fn compiler() -> Result<(), String> {
    Toolchain::find().map(|_| ())
}

/// The compiler bundle (M7i decision 4): `rustc`, the std-less sysroot it is pointed at, and under the
/// sysroot's `taji/` the SDK's rlibs and `shim.rs`.
pub(crate) struct Toolchain {
    rustc: PathBuf,
    sysroot: PathBuf,
    rlibs: PathBuf,
    shim: PathBuf,
}

impl Toolchain {
    /// `taji-rustc/` beside the kernel, as `build.rs` lays it beside every profile's binaries too.
    pub(crate) fn find() -> Result<Toolchain, String> {
        let bundled = format!("taji-rustc/bin/rustc{}", std::env::consts::EXE_SUFFIX);
        let Some(rustc) = taji_bun::beside(&bundled) else {
            let exe = taji_bun::exe();
            let looked = exe.parent().unwrap_or(&exe).join(&bundled);
            return Err(absent(&looked));
        };
        let sysroot = rustc.parent().and_then(Path::parent).unwrap().to_path_buf();
        Ok(Toolchain::at(rustc, sysroot))
    }

    fn at(rustc: PathBuf, sysroot: PathBuf) -> Toolchain {
        let rlibs = sysroot.join("taji");
        let shim = rlibs.join("shim.rs");
        Toolchain {
            rustc,
            sysroot,
            rlibs,
            shim,
        }
    }

    /// The sha256 of `rustc -V`, every file under the bundle's `taji/` by its name there, the crate root
    /// and `args` (M7i decision 17): a release changing any of them names every module afresh.
    fn id(&self, args: &[Vec<OsString>]) -> Result<[u8; 32], String> {
        taji_types::stage::heavy("a run of rustc");
        let version = Command::new(&self.rustc)
            .env_clear()
            .env("PATH", self.sysroot.join("bin"))
            .arg("-V")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| format!("cannot start {}: {e}", self.rustc.display()))?;
        if !version.status.success() {
            return Err(format!("{} -V: {}", self.rustc.display(), version.status));
        }
        let mut files = Vec::new();
        under(&self.rlibs, &mut files).map_err(|e| format!("{}: {e}", self.rlibs.display()))?;
        let files = (files.into_iter())
            .map(|file| {
                let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                Ok((
                    file.strip_prefix(&self.rlibs).unwrap_or(&file).into(),
                    bytes,
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(id_of(&version.stdout, files, args))
    }

    /// The bundle `dir`, a `taji-rustc/` whose `bin/rustc` runs on this host.
    pub(crate) fn of(dir: &Path) -> Toolchain {
        let rustc = dir.join(format!("bin/rustc{}", std::env::consts::EXE_SUFFIX));
        Toolchain::at(rustc, dir.to_path_buf())
    }

    /// This bundle's id as [`bundle_id`] reads the process's.
    pub(crate) fn bundle_id(&self) -> Result<[u8; 32], String> {
        self.id(&unlocated())
    }

    /// Each rustc's arguments for a build in `dir`, the rlib's then the module's: the only arguments rustc
    /// is given, so [`bundle_id`] hashes them with every path empty.
    fn arguments(&self, dir: &Path) -> [Vec<OsString>; 2] {
        let taji = joined("taji=", &self.rlibs.join("libtaji.rlib"));
        let rlib = dir.join("libindicator.rlib");
        let located = |own: &[&str]| {
            let mut args: Vec<OsString> = COMMON.iter().chain(&WASM).map(OsString::from).collect();
            args.extend([
                "--sysroot".into(),
                self.sysroot.clone().into(),
                "-L".into(),
                joined("dependency=", &self.rlibs),
                "--remap-path-prefix".into(),
                remap(dir, ""),
                "--remap-path-prefix".into(),
                remap(&self.sysroot, "taji/"),
            ]);
            args.extend(own.iter().map(OsString::from));
            args
        };
        let mut first = located(&RLIB);
        first.extend([
            "--extern".into(),
            taji.clone(),
            "lib.rs".into(),
            "-o".into(),
            rlib.clone().into(),
        ]);
        let mut second = located(&CDYLIB);
        second.extend([
            joined("indicator=", &rlib),
            "--extern".into(),
            taji,
            self.shim.clone().into(),
            "-o".into(),
            dir.join(MODULE).into(),
        ]);
        [first, second]
    }

    /// One rustc over `args` in `dir`, which holds the crate root and `indicator.rs`.
    fn run(&self, dir: &Path, limits: Limits, args: &[OsString]) -> Result<(), Vec<Diagnostic>> {
        let mut command = Command::new(&self.rustc);
        command
            .env_clear()
            .env("PATH", self.sysroot.join("bin"))
            .current_dir(dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command
            .spawn()
            .map_err(|e| refused(format!("cannot start {}: {e}", self.rustc.display())))?;
        RUNS.set(RUNS.get() + 1);
        let (status, found) =
            watch(child, limits.wall, limits.resident, diagnostics).map_err(refused)?;
        match (status.success(), found.is_empty()) {
            (true, _) => Ok(()),
            (false, true) => Err(refused(format!("the compiler failed ({status})"))),
            (false, false) => Err(found),
        }
    }
}

/// [`Toolchain::id`] of what it read, each `\` in a file's name or an argument read as `/`: a Windows kernel's
/// joined paths hold `\`, and it names a module as the host that staged its package does (`stage.sh`).
fn id_of(version: &[u8], files: Vec<(PathBuf, Vec<u8>)>, args: &[Vec<OsString>]) -> [u8; 32] {
    let slashed = |s: &OsStr| -> Vec<u8> {
        (s.as_encoded_bytes().iter())
            .map(|&b| if b == b'\\' { b'/' } else { b })
            .collect()
    };
    let mut files: Vec<_> = (files.into_iter())
        .map(|(name, bytes)| (slashed(name.as_os_str()), bytes))
        .collect();
    files.sort();
    let mut sha = Sha256::new();
    let mut field = |bytes: &[u8]| {
        sha.update((bytes.len() as u64).to_le_bytes());
        sha.update(bytes);
    };
    field(version);
    field(ROOT.as_bytes());
    for (name, bytes) in &files {
        field(name);
        field(bytes);
    }
    for list in args {
        field(&(list.len() as u64).to_le_bytes());
        for arg in list {
            field(&slashed(arg));
        }
    }
    sha.finalize().into()
}

/// Every file under `dir`, into `files`.
fn under(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            under(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

/// The process's bundle id ([`Toolchain::id`]), read until it is read once.
pub(crate) fn bundle_id() -> Result<[u8; 32], String> {
    static ID: OnceLock<[u8; 32]> = OnceLock::new();
    once(&ID, || Toolchain::find()?.bundle_id())
}

/// `cell`'s id, else `read`'s, kept only when it is one: a failure is answered, not kept.
fn once(
    cell: &OnceLock<[u8; 32]>,
    read: impl FnOnce() -> Result<[u8; 32], String>,
) -> Result<[u8; 32], String> {
    if let Some(id) = cell.get() {
        return Ok(*id);
    }
    let id = read()?;
    Ok(*cell.get_or_init(|| id))
}

/// Both rustc runs' arguments with every path empty: what a module depends on besides its source and the
/// bundle's files.
fn unlocated() -> [Vec<OsString>; 2] {
    Toolchain::at(PathBuf::new(), PathBuf::new()).arguments(Path::new(""))
}

/// `prefix` then `path`, as one argument.
fn joined(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path);
    arg
}

/// `--remap-path-prefix`'s `<path>/=<to>`.
fn remap(path: &Path, to: &str) -> OsString {
    let mut arg = path.as_os_str().to_owned();
    arg.push("/=");
    arg.push(to);
    arg
}

#[derive(Clone, Copy)]
struct Limits {
    wall: Duration,
    resident: u64,
}

const LIMITS: Limits = Limits {
    wall: WALL,
    resident: RESIDENT,
};

/// The module `source` builds to, or the floor's refusals, or rustc's errors. Blocking; one at a time.
pub(crate) fn compile(source: &str) -> Result<Vec<u8>, Vec<Diagnostic>> {
    compile_by(source, Toolchain::find)
}

/// [`compile`] by the bundle `toolchain` answers, asked only past the floor.
pub(crate) fn compile_by(
    source: &str,
    toolchain: impl FnOnce() -> Result<Toolchain, String>,
) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let found = floor::refused(source);
    if !found.is_empty() {
        return Err(found);
    }
    build(&toolchain().map_err(refused)?, source, LIMITS)
}

/// [`compile`] past the floor.
fn build(toolchain: &Toolchain, source: &str, limits: Limits) -> Result<Vec<u8>, Vec<Diagnostic>> {
    taji_types::stage::heavy("a script compile");
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let scratch = Scratch::new().map_err(refused)?;
    let dir = &scratch.0;
    let write = |name: &str, text: &str| {
        std::fs::write(dir.join(name), text).map_err(|e| refused(format!("{}: {e}", dir.display())))
    };
    write("lib.rs", ROOT)?;
    write(AUTHOR, source)?;
    let [rlib, module] = toolchain.arguments(dir);
    toolchain.run(dir, limits, &rlib)?;
    toolchain.run(dir, limits, &module).map_err(|found| {
        let unexported = found
            .iter()
            .any(|d| d.message.contains("cannot find type `__TajiIndicator`"));
        if unexported {
            refused(NO_EXPORT.into())
        } else {
            found
        }
    })?;
    let module = dir.join(MODULE);
    std::fs::read(&module).map_err(|e| refused(format!("{}: {e}", module.display())))
}

/// A compile's own directory, removed after: `build-<random>` beside the process's cache
/// (`<state>/indicators/`), else under the temp dir, made new and the user's alone.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        Scratch::under(&crate::lane::builds().unwrap_or_else(std::env::temp_dir))
    }

    fn under(root: &Path) -> Result<Scratch, String> {
        use std::hash::{BuildHasher, Hasher};
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let made = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let made = {
            let mut made = made;
            std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
            made
        };
        loop {
            // Seeded by the OS per call: a name no other user can make first.
            let random = std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish();
            let dir = root.join(format!("build-{random:016x}"));
            match made.create(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `child`'s exit status and what `drain` made of its stderr, read on its own thread meanwhile so a full
/// pipe cannot stall it; an error once it runs past `wall` or past `resident` bytes summed over it and its
/// descendants, sampled every [`POLL`], its process group then killed.
pub(crate) fn watch<T: Send + 'static>(
    mut child: Child,
    wall: Duration,
    resident: u64,
    drain: fn(ChildStderr) -> T,
) -> Result<(ExitStatus, T), String> {
    let start = Instant::now();
    let stderr = child.stderr.take().expect("stderr piped");
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(drain(stderr)));
    let pid = Pid::from_u32(child.id());
    let mut system = System::new().ok();
    let mut drained = None;
    loop {
        if drained.is_none() {
            match rx.recv_timeout(POLL) {
                Ok(t) => drained = Some(t),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    kill(&mut child);
                    return Err("the compiler's output could not be read".into());
                }
            }
        }
        // stderr closes as the compiler exits; its status follows at once.
        if let Some(t) = drained.take() {
            match child.wait() {
                Ok(status) => return Ok((status, t)),
                Err(e) => return Err(format!("the compiler: {e}")),
            }
        }
        if start.elapsed() > wall {
            kill(&mut child);
            return Err(format!("the compiler ran past {} s", wall.as_secs()));
        }
        if system
            .as_mut()
            .is_some_and(|s| resident_of(s, pid) > resident)
        {
            kill(&mut child);
            return Err(format!("the compiler ran past {} MiB", resident >> 20));
        }
    }
}

/// Resident bytes of `root` and every process descending from it.
fn resident_of(system: &mut System, root: Pid) -> u64 {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        // Linux lists each thread as a process holding the whole process's memory.
        ProcessRefreshKind::nothing().with_memory().without_tasks(),
    );
    let seen: Vec<_> = system
        .processes()
        .values()
        .map(|p| (p.pid(), p.parent(), p.start_time(), p.memory()))
        .collect();
    let tree = descendants(
        root,
        seen.iter().map(|&(pid, parent, at, _)| (pid, parent, at)),
    );
    seen.iter()
        .filter(|(pid, ..)| tree.contains(pid))
        .map(|&(.., memory)| memory)
        .sum()
}

/// `root` and its descendants among `(pid, parent, start time)`, found top-down so a parent cycle, which
/// Windows' reused pids make, is never walked; a child that started before its parent names a recycled pid
/// and is left out.
fn descendants(
    root: Pid,
    procs: impl IntoIterator<Item = (Pid, Option<Pid>, u64)>,
) -> HashSet<Pid> {
    let (mut started, mut children) = (HashMap::new(), HashMap::<Pid, Vec<Pid>>::new());
    for (pid, parent, at) in procs {
        started.insert(pid, at);
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut tree = HashSet::new();
    let mut next = vec![(root, 0)];
    while let Some((pid, after)) = next.pop() {
        let Some(&at) = started.get(&pid) else {
            continue;
        };
        if at < after || !tree.insert(pid) {
            continue;
        }
        next.extend(children.get(&pid).into_iter().flatten().map(|&c| (c, at)));
    }
    tree
}

fn kill(child: &mut Child) {
    #[cfg(unix)]
    let _ = rustix::process::kill_process_group(
        rustix::process::Pid::from_child(child),
        rustix::process::Signal::KILL,
    );
    #[cfg(not(unix))]
    let _ = child.kill();
    let _ = child.wait();
}

#[derive(serde::Deserialize)]
struct Message {
    message: String,
    level: String,
    spans: Vec<Span>,
    rendered: Option<String>,
}

#[derive(serde::Deserialize)]
struct Span {
    file_name: String,
    line_start: u32,
    column_start: u32,
    is_primary: bool,
    expansion: Option<Box<Expansion>>,
}

#[derive(serde::Deserialize)]
struct Expansion {
    span: Span,
}

/// The first [`KEPT`] error-level diagnostics of rustc's JSON, within [`RENDERED`] bytes of text, the
/// rest read and dropped; rustc's closing "aborting due to" count is not one.
fn diagnostics(stderr: ChildStderr) -> Vec<Diagnostic> {
    let mut reader = BufReader::new(stderr);
    let mut kept = Vec::new();
    let mut rendered = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut reader)
            .take(2 * RENDERED as u64)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return kept,
            Ok(_) if !line.ends_with(b"\n") => {
                // Longer than any answer holds: dropped whole.
                if reader.skip_until(b'\n').is_err() {
                    return kept;
                }
                continue;
            }
            Ok(_) => {}
        }
        if kept.len() == KEPT || rendered == RENDERED {
            continue;
        }
        let Ok(m) = serde_json::from_slice::<Message>(&line) else {
            continue;
        };
        if !m.level.starts_with("error")
            || (m.spans.is_empty() && m.message.starts_with("aborting due to"))
        {
            continue;
        }
        let (line, column) = m
            .spans
            .iter()
            .find(|s| s.is_primary)
            .and_then(authors)
            .unwrap_or((0, 0));
        let mut message = m.rendered.unwrap_or(m.message);
        if rendered + message.len() > RENDERED {
            let mut end = RENDERED - rendered;
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
            // The cut spends the budget even where it backs off to a character's start.
            rendered = RENDERED;
            if message.is_empty() {
                continue;
            }
        } else {
            rendered += message.len();
        }
        kept.push(Diagnostic {
            line,
            column,
            message,
        });
    }
}

/// The span's place in the author's file, through the macro calls it was expanded from.
fn authors(span: &Span) -> Option<(u32, u32)> {
    let mut span = span;
    loop {
        if span.file_name == AUTHOR {
            return Some((span.line_start, span.column_start));
        }
        span = &span.expansion.as_ref()?.span;
    }
}

#[cfg(test)]
mod heavy_tests {
    use super::*;
    use std::path::Path;

    /// Each compile directory is new, named by no pid, and the user's alone; one already there is never taken.
    #[test]
    fn a_compile_directory_is_made_new_and_private() {
        let root = std::env::temp_dir().join(format!("taji-rustc-under-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (
            Scratch::under(&root).unwrap(),
            Scratch::under(&root).unwrap(),
        );
        assert_ne!(a.0, b.0);
        for made in [&a.0, &b.0] {
            assert_eq!(made.parent(), Some(root.as_path()));
            let name = made.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with("build-") && name.len() == 22, "{name}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(made).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{name}");
            }
        }
        let kept = a.0.clone();
        drop((a, b));
        assert!(!kept.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    const RSI: &str = include_str!("../examples/rsi.rs");
    const SPIN: &str = "#![allow(long_running_const_eval)]\nconst fn spin() -> u64 {\n    let mut i = 1u64;\n    while i != 0 {\n        i = i.wrapping_add(1);\n    }\n    i\n}\npub const SPUN: u64 = spin();\n";

    fn toolchain() -> Toolchain {
        Toolchain::find().unwrap()
    }

    fn failed(source: &str) -> Vec<Diagnostic> {
        match compile(source) {
            Ok(_) => panic!("compiled:\n{source}"),
            Err(d) => d,
        }
    }

    /// `RSI` with `from` replaced by `to`, which must occur once.
    fn rsi_with(from: &str, to: &str) -> String {
        assert_eq!(RSI.matches(from).count(), 1, "{from}");
        RSI.replace(from, to)
    }

    #[test]
    fn rsi_compiles_to_a_module_that_imports_nothing_and_names_its_file() {
        let before = rustc_runs();
        let wasm = compile(RSI).unwrap_or_else(|d| panic!("{d:?}"));
        assert!(rustc_runs() >= before + 2, "rlib and cdylib each run rustc");
        let module = wasmtime::Module::new(&wasmtime::Engine::default(), &wasm).unwrap();
        assert_eq!(module.imports().len(), 0);
        assert!(module.exports().any(|e| e.name() == "__abi"));
        // A panic's location reads as rustc names the author's file, and no scratch path is left in the module.
        let has = |needle: &[u8]| wasm.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"indicator.rs"));
        let scratch = std::env::temp_dir();
        assert!(!has(scratch.to_str().unwrap().as_bytes()));
        // Nor the builder's home or cargo home, from the rlibs linked into every module.
        for var in ["HOME", "CARGO_HOME"] {
            if let Some(path) = std::env::var_os(var) {
                assert!(!has(path.to_str().unwrap().as_bytes()), "{var}");
            }
        }
    }

    #[test]
    fn a_type_error_answers_its_line_and_column_in_indicator_rs() {
        let source = rsi_with(
            "        let d = self.change.next(bar.close);",
            "        let d: f64 = \"close\";",
        );
        let d = failed(&source);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].line, d[0].column), (29, 22), "{d:?}");
        assert!(d[0].message.contains("E0308"), "{}", d[0].message);
        assert!(
            d[0].message.contains("indicator.rs:29:22"),
            "{}",
            d[0].message
        );
    }

    #[test]
    fn extern_crate_std_is_e0463_at_its_line() {
        let d = failed(&format!("extern crate std;\n{RSI}"));
        assert_eq!((d[0].line, d[0].column), (1, 1), "{d:?}");
        assert!(d[0].message.contains("E0463"), "{}", d[0].message);
    }

    #[test]
    fn allowing_unsafe_code_is_e0453_at_its_line() {
        let d = failed(&format!("#![allow(unsafe_code)]\n{RSI}"));
        assert_eq!(d[0].line, 1, "{d:?}");
        assert!(d[0].message.contains("E0453"), "{}", d[0].message);
    }

    #[test]
    fn a_compile_time_read_is_the_floors_refusal_before_rustc_runs() {
        for read in [
            "pub const HOST: &str = include_str!(\"/etc/hostname\");",
            "#[cfg_attr(all(), path = \"/etc/hostname\")] mod m;",
        ] {
            let source = format!("{RSI}{read}\n");
            let floor = crate::floor::refused(&source);
            assert_eq!(floor.len(), 1, "{read}");
            assert!(floor[0].message.contains("can read a file at compile time"));
            assert_eq!(failed(&source), floor, "{read}");
        }
    }

    #[test]
    fn a_const_loop_is_killed_at_the_wall_and_answers_its_sentence() {
        let limits = Limits {
            wall: Duration::from_secs(2),
            resident: RESIDENT,
        };
        let d = build(&toolchain(), SPIN, limits).err().unwrap();
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].message, "the compiler ran past 2 s");
    }

    #[test]
    fn a_compile_past_its_resident_figure_is_killed_and_answers_its_sentence() {
        let limits = Limits {
            wall: WALL,
            resident: 1 << 20,
        };
        let d = build(&toolchain(), SPIN, limits).err().unwrap();
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].message, "the compiler ran past 1 MiB");
    }

    #[test]
    fn rustc_sees_its_bundles_path_alone_and_no_cc() {
        // Cargo sets CARGO_MANIFEST_DIR in every test's environment; the floor is bypassed to read it back.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let source = "const PATH: &str = match option_env!(\"PATH\") {\n    Some(p) => p,\n    None => \"no PATH\",\n};\nconst PLANTED: &str = match option_env!(\"CARGO_MANIFEST_DIR\") {\n    Some(_) => \"planted\",\n    None => \"cleared\",\n};\nconst _: () = panic!(\"{}\", PATH);\nconst _: () = panic!(\"{}\", PLANTED);\n";
        let tc = toolchain();
        let d = build(&tc, source, LIMITS).err().unwrap();
        let bin = tc.sysroot.join("bin");
        assert_eq!(d.len(), 2, "{d:?}");
        let seen = d[0].message.split("evaluation panicked: ").nth(1).unwrap();
        let seen: Vec<_> = std::env::split_paths(seen.lines().next().unwrap()).collect();
        // rustc on Windows puts its host lib dir, inside the bundle, before the PATH it was given.
        assert_eq!(seen.last(), Some(&bin), "{}", d[0].message);
        assert!(
            seen.iter().all(|p| p.starts_with(&tc.sysroot)),
            "{}",
            d[0].message
        );
        assert_eq!(
            seen.len(),
            if cfg!(windows) { 2 } else { 1 },
            "{}",
            d[0].message
        );
        assert!(
            d[1].message.contains("evaluation panicked: cleared\n"),
            "{}",
            d[1].message
        );
        for cc in ["cc", "gcc", "clang", "ld"] {
            assert!(!bin.join(cc).exists(), "{cc}");
        }
    }

    #[test]
    fn an_8_mib_static_fails_at_link_with_one_diagnostic() {
        let source = rsi_with(
            "        out.set(self.rsi, rsi);",
            "        out.set(self.rsi, rsi + f64::from(BIG[bar.close as usize % BIG.len()]));",
        ) + "pub static BIG: [u8; 8 << 20] = [1; 8 << 20];\n";
        let d = failed(&source);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].line, 0);
        assert!(
            d[0].message.contains("maximum memory too small"),
            "{}",
            d[0].message
        );
    }

    #[test]
    fn an_indicator_struct_that_is_not_pub_compiles() {
        let source = rsi_with("pub struct Rsi {", "struct Rsi {");
        compile(&source).unwrap_or_else(|d| panic!("{d:?}"));
    }

    #[test]
    fn a_struct_without_derive_clone_answers_one_diagnostic_at_its_impl() {
        let d = failed(&rsi_with("#[derive(Clone)]\n", ""));
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].line, d[0].column), (10, 20), "{d:?}");
        assert!(
            d[0].message.contains("E0277") && d[0].message.contains("Rsi: Clone` is not satisfied"),
            "{}",
            d[0].message
        );
    }

    #[test]
    fn exporting_a_type_that_is_not_an_indicator_answers_one_diagnostic_at_the_export() {
        for (derive, line) in [("", 3), ("#[derive(Clone)]\n", 4)] {
            let source =
                format!("use taji::*;\n{derive}pub struct NotOne;\ntaji::export!(NotOne);\n");
            let d = failed(&source);
            assert_eq!(d.len(), 1, "{d:?}");
            assert_eq!((d[0].line, d[0].column), (line, 15), "{d:?}");
            assert!(
                d[0].message.contains("E0277")
                    && d[0]
                        .message
                        .contains("`NotOne: taji::Indicator` is not satisfied"),
                "{}",
                d[0].message
            );
            assert!(
                !d[0].message.contains("__TajiIndicator"),
                "{}",
                d[0].message
            );
        }
    }

    #[test]
    fn a_source_without_export_answers_where_to_add_it() {
        let d = failed(&rsi_with("taji::export!(Rsi);", ""));
        assert_eq!(
            d,
            vec![Diagnostic {
                line: 0,
                column: 0,
                message: "add `taji::export!(YourType);` after your `impl Indicator`".into(),
            }]
        );
    }

    #[test]
    fn four_thousand_errors_answer_twenty_within_a_mebibyte() {
        let source: String = (0..4096)
            .map(|i| format!("pub fn e{i}() -> u8 {{ \"not a u8\" }}\n"))
            .collect();
        let d = failed(&source);
        assert_eq!(d.len(), 20);
        assert!(d.iter().map(|d| d.message.len()).sum::<usize>() <= 1 << 20);
        assert_eq!((d[19].line, d[19].column), (20, 22), "{:?}", d[19]);
    }

    /// A stand-in rustc: a shell script, its body `body`.
    #[cfg(unix)]
    fn stand_in(name: &str, body: &str) -> Toolchain {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("taji-rustc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("rustc");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        Toolchain::at(script, toolchain().sysroot)
    }

    #[cfg(unix)]
    #[test]
    fn a_rustc_exiting_101_without_json_answers_the_compiler_failed() {
        let tc = stand_in("101", "echo 'thread main panicked' >&2\nexit 101");
        let d = build(&tc, RSI, LIMITS).err().unwrap();
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].message, "the compiler failed (exit status: 101)");
        assert_eq!(d[0].line, 0);
    }

    #[cfg(unix)]
    #[test]
    fn rendered_text_is_cut_at_a_mebibyte_on_a_character_and_an_over_long_line_is_dropped() {
        let error = |rendered: &str| {
            format!(
                "{{\"message\":\"m\",\"level\":\"error\",\"spans\":[],\"rendered\":\"{rendered}\"}}\n"
            )
        };
        // Valid JSON past its leading blanks, so a reader that split it would keep its tail.
        let long = " ".repeat(2 * RENDERED + 1) + &error("long");
        let wide = error(&"é".repeat(50_000));
        // Ten wide messages fill 1,000,000 bytes; the eleventh is cut at what is left. After a one-byte
        // message that is odd, inside an `é`, so the cut backs off one byte and spends the budget.
        for (lead, kept, total) in [("", 11, RENDERED), ("x", 12, RENDERED - 1)] {
            let dir =
                std::env::temp_dir().join(format!("taji-rustc-cap{lead}-{}", std::process::id()));
            let file = dir.join("stderr.json");
            let tc = stand_in(
                &format!("cap{lead}"),
                &format!("/bin/cat {} >&2\nexit 1", file.display()),
            );
            let mut stderr = long.clone();
            if !lead.is_empty() {
                stderr += &error(lead);
            }
            stderr += &wide.repeat(25);
            std::fs::write(&file, stderr).unwrap();
            let d = build(&tc, RSI, LIMITS).err().unwrap();
            assert!(d.iter().all(|d| d.message != "long"), "{lead:?}");
            assert!(d.iter().all(|d| !d.message.is_empty()), "{lead:?}");
            assert_eq!(d.len(), kept, "{lead:?}");
            assert_eq!(d.iter().map(|d| d.message.len()).sum::<usize>(), total);
            assert!(d[kept - 1].message.chars().all(|c| c == 'é'), "{lead:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn two_compiles_started_at_once_run_one_after_the_other() {
        use std::sync::{Arc, Barrier};
        let log = std::env::temp_dir().join(format!("taji-rustc-order-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let l = log.display();
        let tc = Arc::new(stand_in(
            "order",
            &format!("echo start >> {l}\n/bin/sleep 0.3\necho end >> {l}\nexit 101"),
        ));
        let barrier = Arc::new(Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let (tc, barrier) = (Arc::clone(&tc), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    barrier.wait();
                    build(&tc, RSI, LIMITS).err().unwrap()
                })
            })
            .collect();
        for t in threads {
            assert_eq!(
                t.join().unwrap()[0].message,
                "the compiler failed (exit status: 101)"
            );
        }
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "start\nend\nstart\nend\n"
        );
    }

    /// The cache names a module by the bundle id and its source, so one changed byte of `shim.rs`, or one
    /// changed argument, a path's remapped prefix included, names every module afresh; a copy of the same
    /// files does not.
    #[test]
    fn one_byte_of_the_shim_or_one_rustc_flag_changed_moves_the_bundle_id() {
        let real = toolchain();
        let id = real.id(&unlocated()).unwrap();
        assert_eq!(bundle_id().unwrap(), id);
        let copy = |name: &str, flip: bool| {
            let sysroot =
                std::env::temp_dir().join(format!("taji-rustc-id-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&sysroot);
            let rlibs = sysroot.join("taji");
            std::fs::create_dir_all(&rlibs).unwrap();
            for entry in std::fs::read_dir(&real.rlibs).unwrap() {
                let from = entry.unwrap().path();
                let mut bytes = std::fs::read(&from).unwrap();
                if flip && from == real.shim {
                    bytes[0] ^= 1;
                }
                std::fs::write(rlibs.join(from.file_name().unwrap()), bytes).unwrap();
            }
            let id = Toolchain::at(real.rustc.clone(), sysroot.clone()).id(&unlocated());
            std::fs::remove_dir_all(&sysroot).unwrap();
            id.unwrap()
        };
        assert_eq!(copy("same", false), id);
        assert_ne!(copy("shim", true), id);
        let changed = |from: &str, to: &str| {
            let mut args = unlocated();
            let arg = args[1].iter_mut().find(|a| *a == from).expect(from);
            *arg = to.into();
            real.id(&args).unwrap()
        };
        assert_ne!(
            changed("link-arg=-zstack-size=65536", "link-arg=-zstack-size=65537"),
            id
        );
        assert_ne!(changed("/=taji/", "/=sdk/"), id);
    }

    /// A bundle id that could not be read is read again next time, so a passing failure is no lasting one.
    #[test]
    fn a_bundle_id_that_failed_is_read_again() {
        let real = toolchain();
        let dead = Toolchain::at(real.sysroot.join("no-rustc"), real.sysroot.clone());
        let id = OnceLock::new();
        let failed = once(&id, || dead.id(&unlocated())).expect_err("no rustc there");
        assert!(failed.starts_with("cannot start"), "{failed}");
        assert_eq!(once(&id, || real.id(&unlocated())), real.id(&unlocated()));
    }

    /// A binary with no bundle beside it answers that the install is incomplete, in a debug build too: a copy
    /// of this test binary, alone in a directory, runs `find` itself.
    #[test]
    fn no_bundle_beside_the_binary_is_an_incomplete_install() {
        let exe = taji_bun::exe();
        if std::env::var_os("TAJI_SCRIPT_BARE_PROBE").is_some() {
            let bundled = format!("taji-rustc/bin/rustc{}", std::env::consts::EXE_SUFFIX);
            let looked = exe.parent().unwrap().join(&bundled);
            assert_eq!(Toolchain::find().err(), Some(absent(&looked)));
            assert_eq!(compiler(), Err(absent(&looked)));
            assert!(absent(&looked).starts_with("no Rust compiler at "));
            return;
        }
        let bare = std::env::temp_dir().join(format!("taji-rustc-bare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bare);
        std::fs::create_dir_all(&bare).unwrap();
        let copy = bare.join(exe.file_name().unwrap());
        std::fs::copy(&exe, &copy).unwrap();
        let out = Command::new(&copy)
            .env("TAJI_SCRIPT_BARE_PROBE", "1")
            .args([
                "--exact",
                "rustc::heavy_tests::no_bundle_beside_the_binary_is_an_incomplete_install",
                "--nocapture",
            ])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&bare).unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains(" 1 passed"),
            "{out:?}"
        );
    }

    /// No build has another way to its compiler: every profile's tests find the laid bundle as an install's is.
    #[test]
    fn the_laid_bundle_is_found_beside_the_binary() {
        let bundled = format!("taji-rustc/bin/rustc{}", std::env::consts::EXE_SUFFIX);
        assert!(taji_bun::beside(&bundled).is_some());
    }

    #[test]
    fn the_bundles_rustc_is_the_pinned_channel() {
        let toml =
            std::fs::read_to_string(Path::new(env!("TAJI_CHECKOUT")).join("rust-toolchain.toml"))
                .unwrap();
        let channel = toml
            .lines()
            .find_map(|l| l.strip_prefix("channel = \""))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap();
        let v = std::process::Command::new(toolchain().rustc)
            .env_clear()
            .arg("-V")
            .output()
            .unwrap();
        assert!(v.status.success());
        let v = String::from_utf8(v.stdout).unwrap();
        assert!(v.starts_with(&format!("rustc {channel} ")), "{v}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: u32) -> Pid {
        Pid::from_u32(n)
    }

    /// A parent cycle outside `root`'s tree ends the walk, and a recycled pid's child is not a descendant.
    #[test]
    fn descendants_ignore_parent_cycles_and_recycled_pids() {
        let procs = [
            (p(1), None, 10),
            (p(2), Some(p(1)), 20),
            (p(3), Some(p(2)), 30),
            (p(4), Some(p(2)), 5), // started before its parent: a recycled pid
            (p(7), Some(p(8)), 1), // a cycle not holding root
            (p(8), Some(p(7)), 1),
            (p(9), Some(p(8)), 1),
        ];
        assert_eq!(descendants(p(1), procs), HashSet::from([p(1), p(2), p(3)]));
    }

    /// A Windows kernel joins the bundle's paths with `\`, its arguments' `taji\shim.rs` among them: it computes the
    /// id this host does over the same bundle, so the modules a cross stage lays are the ones it looks up.
    #[test]
    fn a_windows_path_list_names_the_bundle_as_this_host() {
        let ours = unlocated();
        // `Path::join` under the empty sysroot; `remap`'s `/=` is a literal on every OS.
        let windows = ours.clone().map(|list| {
            (list.iter())
                .map(|a| match a.to_str().unwrap() {
                    remap if remap.starts_with("/=") => remap.into(),
                    joined => joined.replace('/', "\\").into(),
                })
                .collect::<Vec<OsString>>()
        });
        assert!(windows[1].contains(&r"taji\shim.rs".into()), "{windows:?}");
        let files = |sep: &str| {
            vec![
                (PathBuf::from("shim.rs"), b"shim".to_vec()),
                (
                    PathBuf::from(format!("sub{sep}libtaji.rlib")),
                    b"rlib".to_vec(),
                ),
            ]
        };
        let version = b"rustc 1.100.0 (0000000 2026-01-01)\n";
        let id = id_of(version, files("/"), &ours);
        assert_eq!(id_of(version, files("\\"), &windows), id);
        assert_ne!(id_of(b"rustc 1.101.0", files("/"), &ours), id);
    }
}
