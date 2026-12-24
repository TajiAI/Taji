//! The checkers a written plugin's files are held to at its write: native
//! binaries from a checkers' environment the write lays, each run under the
//! sandbox with no network, reading the files it checks, the runtime and the
//! environments alone, on the supervisor core where its [`Runs`] keep it.
//! What each answers becomes [`Diagnostic`]s; an `Err` means a checker could
//! not run, and the write passes nothing unchecked. Each check blocks its
//! caller's thread, which must be no runtime's.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::npm;
use crate::pane::PANE_IMPORTS;
use crate::process::{Scratch, clip, real};
use crate::python::Runtime;
use crate::registry::{self, Runs};
use crate::sandbox::{Backend, Gate, Policy};
use crate::supervise::Confine;

/// How long one checker may run before it is ended and the check answers `Err`.
const WAIT: Duration = Duration::from_secs(60);

/// The Python both checkers hold the files to: Taji's own, whose builtins they then know.
const PYTHON: &str = "3.15";

/// The TypeScript checkers' `bun.lock`: `tsc` and Biome at the checkout's
/// pins, with every platform's binary package, of which a lay takes this machine's.
pub const TYPESCRIPT_CHECKERS: &str = include_str!("../checkers/bun.lock");

/// The SDK's declarations, `@taji/process` to `tsc`: beside the kernel in a package.
const DECLARATIONS: &str = "taji-process.d.ts";

/// What a pane may import beside `react` (P1), each to `tsc` its declarations,
/// compiled in and written into the lint root under its file name.
const PANE_DECLARATIONS: [(&str, &str, &str); 3] = [
    (
        "@taji/plugin",
        "taji-plugin.d.ts",
        include_str!("../../../../packages/plugin/pane/plugin.d.ts"),
    ),
    (
        "@taji/plugin/chart",
        "taji-plugin-chart.d.ts",
        include_str!("../../../../packages/plugin/pane/chart.d.ts"),
    ),
    (
        "@taji/plugin/kit",
        "taji-plugin-kit.d.ts",
        include_str!("../../../../packages/plugin/pane/kit.d.ts"),
    ),
];

/// One finding, at its place in the author's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its path inside the checked directory, `/`-separated.
    pub file: String,
    pub line: u32,
    pub column: u32,
    /// The checker's own name for it: ruff's code (`F401`), ty's rule (`import-not-found`).
    pub rule: String,
    pub message: String,
    /// The checker's kind, by which checker it came from.
    pub step: Step,
}

/// A checker's kind: a pane's transform ([`crate::pane`]), the linter (ruff, Biome) or the type checker (ty, `tsc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pane,
    Lint,
    Types,
}

impl Step {
    /// `pane`, `lint` or `types`, a write's report's step.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pane => "pane",
            Self::Lint => "lint",
            Self::Types => "types",
        }
    }
}

/// The `.py` files in `dir` held to `ruff check --isolated --select E9,F`,
/// then `ty check` against `rt`'s SDK and `env`, the version's environment
/// if it has one, in a project of its own whose first-party root is `dir`
/// (so no `.venv` or configuration of the author's is read), both on
/// [`PYTHON`], neither honouring `# noqa` or `# type: ignore`; each
/// `# ty: ignore` and `no_type_check`, which ty honours whatever it is
/// told, is itself a finding. `checkers` is
/// the environment of `taji_python::CHECKERS`, laid: this never lays it.
/// Each checker starts in `runs`.
///
/// # Errors
/// A checker absent from `checkers`, the gate's `Err`, ty's project not
/// made, or a checker that did not start, did not exit within [`WAIT`],
/// passed its ceiling or answered other than its findings.
pub fn python(
    rt: &Runtime,
    checkers: &Path,
    env: Option<&Path>,
    dir: &Path,
    gate: &Gate,
    runs: &Runs,
) -> Result<Vec<Diagnostic>, String> {
    let resolved = |p: &Path| real(p).map_err(|e| format!("{}: {e}", p.display()));
    let bin = |name: &str| {
        let path = (checkers.join("bin")).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if path.is_file() {
            resolved(&path)
        } else {
            Err(format!(
                "the Python checkers hold no {name}: {} is not a file",
                path.display()
            ))
        }
    };
    let (ruff, ty) = (bin("ruff")?, bin("ty")?);
    let backend = gate.clone()?;
    let (dir, checkers) = (resolved(dir)?, resolved(checkers)?);
    // Named, not found by each tool, which would skip a file an ignore file names.
    let files = sources(&dir, &dir, &["py"])?;
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut read = rt.reads()?;
    // `reads` names the home, then its SDK, resolved: ty searches what the grant holds.
    let sdk = text(&read[1]);
    // ty resolves a `--python` path, and else the `.venv` its project holds, to its drive-letter
    // name, which Windows' container refuses (microsoft/mxc#1464): it is given no interpreter and an
    // empty project of the kernel's own, its configuration named so no `pyproject.toml` above is read.
    let project = Scratch::beside(&dir, "ty")?;
    let config = project.path().join("ty.toml");
    // A JSON string is a TOML basic string.
    let root = format!("[environment]\nroot = [{}]\n", json!(text(&dir)));
    std::fs::write(&config, root).map_err(|e| format!("{}: {e}", config.display()))?;
    read.extend([dir.clone(), checkers.clone(), project.path().to_path_buf()]);
    let mut typed = vec![
        text(&ty),
        "check".into(),
        "--project".into(),
        text(project.path()),
        "--config-file".into(),
        text(&config),
        "--python-version".into(),
        PYTHON.into(),
        "--extra-search-path".into(),
        sdk,
        // A finding the author marked ignored is still the write's to refuse.
        "-c".into(),
        "analysis.respect-type-ignore-comments=false".into(),
    ];
    if let Some(env) = env {
        let env = resolved(env)?;
        typed.extend(["--extra-search-path".into(), text(&env)]);
        read.push(env);
    }
    typed.extend(
        ["--output-format", "concise", "--no-progress", "--"]
            .map(String::from)
            .into_iter()
            .chain(files.iter().cloned()),
    );
    let linted: Vec<String> = [
        text(&ruff),
        "check".into(),
        "--isolated".into(),
        "--no-cache".into(),
        "--ignore-noqa".into(),
        "--target-version".into(),
        format!("py{}", PYTHON.replace('.', "")),
        "--select".into(),
        "E9,F".into(),
        "--output-format".into(),
        "json".into(),
        // A file named like an option stays a file.
        "--".into(),
    ]
    .into_iter()
    .chain(files.iter().cloned())
    .collect();
    // ty reads a user-level `.config/ty/ty.toml` under `HOME`, on Windows `ty/ty.toml` under `APPDATA`, else
    // under the user's own roaming folder, which the container refuses; the kernel's own environment holds none.
    let mut env = vec![("HOME".into(), text(&checkers))];
    if cfg!(windows) {
        env.push(("APPDATA".into(), text(&checkers)));
    }
    let policy = Policy {
        read,
        write: Vec::new(),
        env,
        proxy: None,
    };
    let marked = marks(&dir, &files, python_marks)?;
    let mut found = ruff_said(&checked(&linted, &dir, &policy, backend, runs)?, &dir)?;
    found.extend(ty_said(
        &checked(&typed, &dir, &policy, backend, runs)?,
        &dir,
    )?);
    found.extend(marked);
    Ok(found)
}

/// The `.ts` and `.tsx` files in `dir`, one project, held to `tsc` under a
/// `tsconfig.json` the kernel writes (`types: []`, so `Bun`, `process` and
/// `node:*` are not known, `@taji/process` the SDK's declarations alone, and
/// [`PANE_IMPORTS`] React's types from `checkers` and the pane's declarations),
/// and to Biome's correctness group, which in `ui/` also refuses an import
/// outside [`PANE_IMPORTS`], the packages `dir`'s `package.json` declares
/// and the pane's own files and sheets ([`pane_pattern`]) at its line, the two at
/// once, each finding at error level; each `@ts-nocheck`, `@ts-ignore`,
/// `@ts-expect-error` and `biome-ignore`, which they honour, is itself a
/// finding. Both run in a lint directory of their own beside
/// `dir`, `lint-<pid>-<n>`, holding a copy of `dir`'s files and a
/// `node_modules` link to `env`, the version's environment if it has one;
/// it is removed after, and nothing is written into `dir`. `checkers` is the
/// environment of [`TYPESCRIPT_CHECKERS`], laid: this never lays it. Each
/// checker starts in `runs`.
///
/// # Errors
/// A checker absent from `checkers`, no declarations, the gate's `Err`, the lint
/// directory not made, or a checker that did not start, did not exit within
/// [`WAIT`], passed its ceiling or answered other than its findings.
pub fn typescript(
    checkers: &Path,
    env: Option<&Path>,
    dir: &Path,
    gate: &Gate,
    runs: &Runs,
) -> Result<Vec<Diagnostic>, String> {
    let resolved = |p: &Path| real(p).map_err(|e| format!("{}: {e}", p.display()));
    let platform = node_platform();
    let exe = std::env::consts::EXE_SUFFIX;
    // Where each package's own launcher finds its binary: in the platform package beside its real directory.
    let bin = |package: &Path, name: &str, beside: &dyn Fn(&Path) -> PathBuf| {
        let real = resolved(&checkers.join("node_modules").join(package))?;
        let path = beside(real.parent().unwrap_or(&real)).join(format!("{name}{exe}"));
        if path.is_file() {
            resolved(&path)
        } else {
            Err(format!(
                "the TypeScript checkers hold no {name}: {} is not a file",
                path.display()
            ))
        }
    };
    let tsc = bin(Path::new("typescript"), "tsc", &|at| {
        (at.join("@typescript"))
            .join(format!("typescript-{platform}"))
            .join("lib")
    })?;
    let biome = bin(&Path::new("@biomejs").join("biome"), "biome", &|at| {
        at.join(format!("cli-{platform}"))
    })?;
    let backend = gate.clone()?;
    let (dir, checkers) = (resolved(dir)?, resolved(checkers)?);
    // Named, not found by each tool: tsc's wildcards match no name starting with a dot.
    let files = sources(&dir, &dir, &["ts", "tsx"])?;
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let marked = marks(&dir, &files, typescript_marks)?;
    let declarations = declarations()?;
    let lint = Scratch::beside(&dir, "lint")?;
    let (root, plugin) = (lint.path(), lint.path().join("plugin"));
    copy(&dir, &plugin)?;
    let react = checkers.join("node_modules").join("@types").join("react");
    let mut read = vec![root.to_path_buf(), checkers];
    if let Some(env) = env {
        let env = resolved(env)?;
        npm::link(root, &env).map_err(|e| format!("{}: {e}", root.display()))?;
        read.push(env);
    }
    let write = |name: &str, bytes: &[u8]| {
        let at = root.join(name);
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))
    };
    let copied =
        std::fs::read(&declarations).map_err(|e| format!("{}: {e}", declarations.display()))?;
    write(DECLARATIONS, &copied)?;
    for (_, name, text) in PANE_DECLARATIONS {
        write(name, text.as_bytes())?;
    }
    let mut paths = serde_json::Map::new();
    paths.insert("@taji/process".into(), json!([format!("./{DECLARATIONS}")]));
    paths.extend(pane_paths(&react)?);
    let config = |value: Value| value.to_string().into_bytes();
    write(
        "tsconfig.json",
        &config(json!({
            "compilerOptions": {
                "strict": true,
                "noEmit": true,
                "target": "es2024",
                "lib": ["es2024", "dom", "dom.iterable"],
                "types": [],
                "jsx": "react-jsx",
                "module": "preserve",
                "moduleResolution": "bundler",
                "allowImportingTsExtensions": true,
                "noUnusedLocals": true,
                "noUnusedParameters": true,
                "skipLibCheck": true,
                // A sheet's side-effect import has no types; the lint and the transform refuse any other unresolved.
                "noUncheckedSideEffectImports": false,
                "paths": paths,
            },
            "files": files.iter().map(|f| format!("plugin/{f}")).collect::<Vec<_>>(),
        })),
    )?;
    write(
        "biome.json",
        &config(json!({
            "vcs": { "enabled": false },
            "formatter": { "enabled": false },
            "assist": { "enabled": false },
            "linter": {
                "enabled": true,
                "rules": { "preset": "none", "correctness": { "preset": "recommended" } },
            },
            // The lint root holds the version under `plugin/`.
            "overrides": [{
                "includes": ["plugin/ui/**"],
                "linter": { "rules": { "style": { "noRestrictedImports": {
                    "level": "error",
                    "options": { "patterns": [{
                        "group": pane_pattern(&declared(&dir)),
                        "message": format!(
                            "a pane imports {}, the packages its package.json declares and its own files in ui/ alone",
                            PANE_IMPORTS.join(", ")
                        ),
                    }] },
                } } } },
            }],
        })),
    )?;
    let at = |name: &str| text(&root.join(name));
    let typed = [
        text(&tsc),
        "-p".into(),
        at("tsconfig.json"),
        "--pretty".into(),
        "false".into(),
    ];
    let linted: Vec<String> = [
        text(&biome),
        "lint".into(),
        "--reporter=json".into(),
        format!("--config-path={}", at("biome.json")),
        "--diagnostic-level=error".into(),
        "--max-diagnostics=none".into(),
        "--colors=off".into(),
        "--".into(),
    ]
    .into_iter()
    .chain(files)
    .collect();
    let policy = Policy {
        read,
        write: Vec::new(),
        // Neither reads a user-level file the lint directory does not hold.
        env: vec![("HOME".into(), text(root))],
        proxy: None,
    };
    // Each from the copy, so each names a file by its path from `dir`; the two at once, as a write's budget needs.
    let (typed, linted) = std::thread::scope(|s| {
        let typed = s.spawn(|| checked(&typed, &plugin, &policy, backend, runs));
        let linted = checked(&linted, &plugin, &policy, backend, runs);
        (typed.join(), linted)
    });
    let typed = typed.map_err(|_| "tsc: its thread panicked".to_string())?;
    let mut found = tsc_said(&typed?, &plugin)?;
    found.extend(biome_said(&linted?, &plugin)?);
    found.extend(marked);
    Ok(found)
}

/// `tsc`'s `paths` for each of [`PANE_IMPORTS`] and the `react/jsx-runtime`
/// JSX compiles to: React's in `react`, the rest [`PANE_DECLARATIONS`].
///
/// # Errors
/// An import with no declarations.
fn pane_paths(react: &Path) -> Result<serde_json::Map<String, Value>, String> {
    let at = |file: &str| json!([text(&react.join(file))]);
    let mut paths = serde_json::Map::new();
    paths.insert("react/jsx-runtime".into(), at("jsx-runtime.d.ts"));
    for import in PANE_IMPORTS {
        let to = if import == "react" {
            at("index.d.ts")
        } else {
            let (_, name, _) = (PANE_DECLARATIONS.iter())
                .find(|(of, _, _)| *of == import)
                .ok_or_else(|| format!("a pane's {import} has no declarations"))?;
            json!([format!("./{name}")])
        };
        paths.insert(import.into(), to);
    }
    Ok(paths)
}

/// Biome's `noRestrictedImports` group for a pane: every import but
/// [`PANE_IMPORTS`], each `declared` package and its paths (`<name>/**`),
/// an own `.ts` or `.tsx` file in `ui/`, named with its extension or none,
/// and an own `.css` sheet there.
fn pane_pattern(declared: &[String]) -> Vec<String> {
    let packages = declared
        .iter()
        .flat_map(|d| [format!("!{d}"), format!("!{d}/**")]);
    std::iter::once("**".to_string())
        .chain(PANE_IMPORTS.map(|i| format!("!{i}")))
        .chain(packages)
        .chain(["!./*", "./*.*", "!./*.ts", "!./*.tsx", "!./*.css"].map(String::from))
        .collect()
}

/// The names `dir`'s `package.json` declares in `dependencies`; none for
/// no such file (the write held it to its rules).
fn declared(dir: &Path) -> Vec<String> {
    let package: Option<Value> = std::fs::read(dir.join("package.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    (package.as_ref())
        .and_then(|p| p["dependencies"].as_object())
        .map(|d| d.keys().cloned().collect())
        .unwrap_or_default()
}

/// A mark in a line, lower-cased: where it starts, its name, and the step whose checker it silences.
type Mark = (usize, &'static str, Step);

/// Each mark `of` finds in each of `files` under `dir`, a finding at its
/// place: a checker honours it whatever the kernel tells it, so it would
/// keep the write's own check from the code it marks.
fn marks(
    dir: &Path,
    files: &[String],
    of: fn(&str) -> Vec<Mark>,
) -> Result<Vec<Diagnostic>, String> {
    let mut found = Vec::new();
    for file in files {
        let path = dir.join(file);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (n, line) in (1..).zip(text.lines()) {
            for (at, rule, step) in of(&line.to_ascii_lowercase()) {
                let checker = match step {
                    Step::Pane => "transform",
                    Step::Lint => "linter",
                    Step::Types => "type checker",
                };
                found.push(Diagnostic {
                    file: file.clone(),
                    line: n,
                    column: u32::try_from(line[..at].chars().count() + 1).unwrap_or(u32::MAX),
                    rule: rule.into(),
                    message: format!(
                        "`{rule}` keeps the {checker} from the code it marks: remove it and change that code"
                    ),
                    step,
                });
            }
        }
    }
    Ok(found)
}

/// Where `needle` starts in `line`, each time.
fn each(line: &str, needle: &'static str, step: Step) -> impl Iterator<Item = Mark> {
    line.match_indices(needle)
        .map(move |(at, _)| (at, needle, step))
}

/// ty's own `# ty: ignore` (its spaces optional) and `no_type_check`, which
/// ty honours with `respect-type-ignore-comments` off; ruff's `noqa` is off by `--ignore-noqa`.
fn python_marks(line: &str) -> Vec<Mark> {
    let ignored = (line.match_indices('#')).filter_map(|(at, _)| {
        let rest = line[at + 1..].trim_start().strip_prefix("ty")?;
        let rest = rest.trim_start().strip_prefix(':')?;
        rest.trim_start()
            .starts_with("ignore")
            .then_some((at, "ty: ignore", Step::Types))
    });
    let mut found: Vec<Mark> = ignored
        .chain(each(line, "no_type_check", Step::Types))
        .collect();
    found.sort_unstable_by_key(|m| m.0);
    found
}

/// tsc's `@ts-nocheck`, `@ts-ignore` and `@ts-expect-error`, which it reads
/// in any case, and Biome's `biome-ignore` (`-all`, `-start` among them).
fn typescript_marks(line: &str) -> Vec<Mark> {
    let mut found: Vec<Mark> = ["@ts-nocheck", "@ts-ignore", "@ts-expect-error"]
        .into_iter()
        .flat_map(|needle| each(line, needle, Step::Types))
        .chain(each(line, "biome-ignore", Step::Lint))
        .collect();
    found.sort_unstable_by_key(|m| m.0);
    found
}

/// This machine as Node names it, `<process.platform>-<process.arch>`, as the
/// checkers' launchers pick their binary package.
fn node_platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => arch,
    };
    format!("{os}-{arch}")
}

/// [`DECLARATIONS`] beside the kernel, else, in a debug build, the checkout's.
fn declarations() -> Result<PathBuf, String> {
    taji_bun::beside(DECLARATIONS)
        .or_else(checkout_declarations)
        .ok_or_else(|| format!("no {DECLARATIONS} beside the kernel"))
}

#[cfg(debug_assertions)]
fn checkout_declarations() -> Option<PathBuf> {
    Some(Path::new(env!("TAJI_CHECKOUT")).join("packages/taji-ts/process.d.ts"))
}

#[cfg(not(debug_assertions))]
fn checkout_declarations() -> Option<PathBuf> {
    None
}

/// Each file under `from` copied to its place under `to`. A link, the kernel's
/// `node_modules` among them, is not followed, and a `node_modules` not copied.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let (path, kind) = (entry.path(), entry.file_type());
        let kind = kind.map_err(|e| format!("{}: {e}", path.display()))?;
        let into = to.join(entry.file_name());
        if kind.is_dir() && entry.file_name() != "node_modules" {
            copy(&path, &into)?;
        } else if kind.is_file() {
            std::fs::copy(&path, &into).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Each file under `at` named with one of `extensions`, by its path from `dir`, sorted.
fn sources(dir: &Path, at: &Path, extensions: &[&str]) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let entries = std::fs::read_dir(at).map_err(|e| format!("{}: {e}", at.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", at.display()))?;
        let (path, kind) = (entry.path(), entry.file_type());
        let kind = kind.map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_dir() {
            found.extend(sources(dir, &path, extensions)?);
        } else if kind.is_file()
            && (path.extension()).is_some_and(|e| extensions.iter().any(|x| e == *x))
        {
            found.push(named(dir, &path));
        }
    }
    found.sort();
    Ok(found)
}

/// `path` from `dir`, `/`-separated, as the author named it.
fn named(dir: &Path, path: &Path) -> String {
    let path = path.strip_prefix(dir).unwrap_or(path);
    let parts: Vec<_> = path.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What one checker said: its name, its exit, its stdout and its stderr's last lines.
struct Said {
    name: String,
    exit: String,
    out: String,
    err: String,
}

impl Said {
    /// Its stdout when it exited 0 (nothing found) or as `found` (findings).
    fn findings(&self, found: &[&str]) -> Result<&str, String> {
        if self.exit == "exit code 0" || found.contains(&self.exit.as_str()) {
            Ok(&self.out)
        } else {
            Err(self.failed())
        }
    }

    /// Its exit and its last line; a last line that is a cause (ty's
    /// `Cause: Access is denied`) with each cause before it and what failed,
    /// which name the path.
    fn failed(&self) -> String {
        let lines: Vec<&str> = (self.err.lines().chain(self.out.lines()))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let cause = |l: &&str| l.starts_with("Cause:");
        let from = match lines.last() {
            Some(last) if cause(last) => lines.iter().rposition(|l| !cause(l)).unwrap_or(0),
            _ => lines.len().saturating_sub(1),
        };
        let said: Vec<String> = lines[from..].iter().map(|l| clip(l)).collect();
        format!("{} {}: {}", self.name, self.exit, said.join(" "))
    }
}

/// `argv` run in `dir` under `policy` in `runs`, ended past [`WAIT`].
fn checked(
    argv: &[String],
    dir: &Path,
    policy: &Policy,
    backend: Backend,
    runs: &Runs,
) -> Result<Said, String> {
    let name = registry::stem(argv);
    let confine = Confine::sandboxed(backend, policy.clone());
    let ran = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| format!("{name}: its runtime: {e}"))?
        .block_on(runs.ran(
            argv.to_vec(),
            dir,
            confine,
            WAIT,
            || false,
            registry::Fed::CLOSED,
        ))?;
    if let Some(breach) = ran.breach {
        return Err(format!("{name}: {breach}"));
    }
    if ran.cut() {
        return Err(format!("{name}: no exit in {} s", WAIT.as_secs()));
    }
    Ok(Said {
        name,
        exit: ran.status.said,
        out: String::from_utf8_lossy(&ran.out).into_owned(),
        err: ran.last,
    })
}

/// ruff's `--output-format json`: `[{code, location: {row, column}, message, filename}]`.
fn ruff_said(said: &Said, dir: &Path) -> Result<Vec<Diagnostic>, String> {
    let rows: Vec<Value> = serde_json::from_str(said.findings(&["exit code 1"])?)
        .map_err(|e| format!("{}: its JSON: {e}", said.failed()))?;
    let found = (rows.iter())
        .map(|row| {
            let at = |k: &str| u32::try_from(row["location"][k].as_u64()?).ok();
            Some(Diagnostic {
                file: named(dir, Path::new(row["filename"].as_str()?)),
                line: at("row")?,
                column: at("column")?,
                rule: row["code"].as_str()?.into(),
                message: row["message"].as_str()?.into(),
                step: Step::Lint,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("{}: a row not read", said.failed()))?;
    held(said, found)
}

/// ty's `--output-format concise`: `<file>:<line>:<column>: error[<rule>] <message>`, a
/// line each. Its warnings fail no check, so they are not findings.
fn ty_said(said: &Said, dir: &Path) -> Result<Vec<Diagnostic>, String> {
    let found = (said.findings(&["exit code 1"])?.lines())
        .filter_map(|line| {
            let (place, rest) = line.split_once(": error[")?;
            let (rule, message) = rest.split_once("] ")?;
            // From the right: a Windows path holds a `:` of its own.
            let mut parts = place.rsplitn(3, ':');
            let (column, line, file) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Diagnostic {
                file: named(dir, Path::new(file)),
                line: line.parse().ok()?,
                column: column.parse().ok()?,
                rule: rule.into(),
                message: message.into(),
                step: Step::Types,
            })
        })
        .collect();
    held(said, found)
}

/// `tsc --pretty false`: `<file>(<line>,<column>): error TS<code>: <message>`, a
/// line each, a chained message's further lines indented. An error placed in
/// no file (`error TS5023: …`) is the kernel's configuration failing: `Err`.
/// One placed outside `dir`, in a package's own `.ts` source, is not the author's.
fn tsc_said(said: &Said, dir: &Path) -> Result<Vec<Diagnostic>, String> {
    let (mut found, mut placed) = (Vec::new(), false);
    // Its errors end it 1 or 2: with its output skipped, or not.
    for line in said.findings(&["exit code 1", "exit code 2"])?.lines() {
        if line.starts_with("error TS") {
            return Err(format!("{}: {}", said.name, clip(line)));
        }
        let Some((place, rest)) = line.split_once("): error ") else {
            continue;
        };
        let (Some((file, at)), Some((rule, message))) =
            (place.rsplit_once('('), rest.split_once(": "))
        else {
            continue;
        };
        let Some((line, column)) = at.split_once(',') else {
            continue;
        };
        let (Ok(line), Ok(column)) = (line.parse(), column.parse()) else {
            continue;
        };
        placed = true;
        let file = Path::new(file);
        if !file.components().all(|c| matches!(c, Component::Normal(_))) {
            continue;
        }
        found.push(Diagnostic {
            file: named(dir, &dir.join(file)),
            line,
            column,
            rule: rule.into(),
            message: message.into(),
            step: Step::Types,
        });
    }
    if placed { Ok(found) } else { held(said, found) }
}

/// Biome's `--reporter=json`: `{diagnostics: [{category, message, location: {path, start: {line, column}}}]}`.
fn biome_said(said: &Said, dir: &Path) -> Result<Vec<Diagnostic>, String> {
    let reported: Value = serde_json::from_str(said.findings(&["exit code 1"])?)
        .map_err(|e| format!("{}: its JSON: {e}", said.failed()))?;
    let rows = (reported["diagnostics"].as_array())
        .ok_or_else(|| format!("{}: no diagnostics", said.failed()))?;
    let found = (rows.iter())
        .map(|row| {
            let at = &row["location"];
            let place = |k: &str| u32::try_from(at["start"][k].as_u64()?).ok();
            Some(Diagnostic {
                file: named(dir, &dir.join(at["path"].as_str()?)),
                line: place("line")?,
                column: place("column")?,
                rule: row["category"].as_str()?.into(),
                message: row["message"].as_str()?.into(),
                step: Step::Lint,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("{}: a diagnostic not read", said.failed()))?;
    held(said, found)
}

/// `found`, unless the checker exited other than 0 and nothing was read from it.
fn held(said: &Said, found: Vec<Diagnostic>) -> Result<Vec<Diagnostic>, String> {
    if found.is_empty() && said.exit != "exit code 0" {
        return Err(said.failed());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A checker whose tree passes its ceiling is ended there: the check
    /// is `Err`, naming the checker and the ceiling's sentence.
    #[cfg(unix)]
    #[test]
    fn heavy_a_checker_past_its_ceiling_is_err_with_the_sentence() {
        use std::sync::Arc;

        use crate::Ceiling;
        use crate::supervise::Log;

        let dir = tempfile::tempdir().unwrap();
        let mut runs = Runs::new(
            Arc::new(Log::new(dir.path().join("log"))),
            dir.path().join("run"),
        );
        runs.ceiling = Ceiling {
            footprint: 1024,
            cpu: None,
        };
        let policy = Policy {
            read: Vec::new(),
            write: Vec::new(),
            env: Vec::new(),
            proxy: None,
        };
        let argv = ["/bin/sleep".to_string(), "600".into()];
        let said = checked(&argv, dir.path(), &policy, Backend::Unsandboxed, &runs);
        let said = said.err().unwrap_or_default();
        assert!(
            said.starts_with("sleep: ceiling: memory ") && said.ends_with(" past 1024 bytes"),
            "{said}"
        );
    }

    fn said(err: &str) -> Said {
        Said {
            name: "ty".into(),
            exit: "exit code 2".into(),
            out: String::new(),
            err: err.into(),
        }
    }

    #[test]
    fn a_failed_checker_reads_its_last_line_or_each_cause_and_what_failed() {
        for (case, err, failed) in [
            (
                "a last line",
                "warming up\nerror: no such option\n\n",
                "ty exit code 2: error: no such option",
            ),
            (
                "a last line that is a cause",
                "noise\nty failed\n  Cause: Failed to read `C:\\u\\ty.toml`\n  Cause: Access is denied. (os error 5)\n",
                "ty exit code 2: ty failed Cause: Failed to read `C:\\u\\ty.toml` Cause: Access is denied. (os error 5)",
            ),
        ] {
            assert_eq!(said(err).failed(), failed, "{case}");
        }
    }

    /// Each pane import maps to declarations `tsc` reads, so a pane's check
    /// runs whatever it imports.
    #[test]
    fn every_pane_import_has_its_declarations() {
        let paths = pane_paths(Path::new("react")).unwrap_or_else(|e| panic!("{e}"));
        let mut mapped: Vec<&str> = paths.keys().map(String::as_str).collect();
        mapped.sort_unstable();
        let mut want: Vec<&str> = PANE_IMPORTS
            .into_iter()
            .chain(["react/jsx-runtime"])
            .collect();
        want.sort_unstable();
        assert_eq!(mapped, want);
        assert_eq!(paths["@taji/plugin/kit"], json!(["./taji-plugin-kit.d.ts"]));
    }
}

/// Each runs `tsc` and Biome under this host's sandbox, from the TypeScript
/// checkers laid once on this machine as `taji`'s written tests lay them.
#[cfg(test)]
mod heavy_typescript {
    use std::path::PathBuf;
    use std::sync::{Arc, OnceLock};

    use super::*;
    use crate::sandbox::probe;
    use crate::supervise::Log;

    /// The checkers of [`TYPESCRIPT_CHECKERS`], laid under the temp dir in
    /// the folder, and behind the lock, `taji`'s written tests lay them in.
    fn checkers() -> &'static Path {
        static LAID: OnceLock<PathBuf> = OnceLock::new();
        LAID.get_or_init(|| {
            let root = std::env::temp_dir().join("taji-written-checkers");
            std::fs::create_dir_all(&root).unwrap();
            // One lay across test processes.
            let one = std::fs::File::create(root.join("lay.lock")).unwrap();
            one.lock().unwrap();
            let lock = root.join("checkers.lock");
            std::fs::write(&lock, TYPESCRIPT_CHECKERS).unwrap();
            let runs = Runs::new(Arc::new(Log::new(root.join("log"))), root.join("run"));
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(npm::environment(
                    &lock,
                    &root,
                    crate::proxy::system,
                    || Ok(Backend::Unsandboxed),
                    &runs,
                ))
                .unwrap_or_else(|fail| panic!("{fail}"))
        })
    }

    /// What the checkers find in a version holding `files`, beside `env`.
    fn found(files: &[(&str, &str)], env: Option<&Path>) -> Vec<Diagnostic> {
        let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let version = dir.path().join("v");
        for (file, text) in files {
            let at = version.join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        let runs = Runs::new(
            Arc::new(Log::new(home.path().join("log"))),
            home.path().join("run"),
        );
        typescript(checkers(), env, &version, &probe(false), &runs).unwrap()
    }

    /// `(file, line, rule)` of each finding.
    fn placed(found: &[Diagnostic]) -> Vec<(&str, u32, &str)> {
        let mut placed: Vec<_> = (found.iter())
            .map(|d| (d.file.as_str(), d.line, d.rule.as_str()))
            .collect();
        placed.sort_unstable();
        placed
    }

    const ROW: &str = "export function Row(p: { n: number }) {\n  return <span>{p.n}</span>;\n}\n";

    const REFUSED: &str = "lint/style/noRestrictedImports";

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_import_outside_the_allowlist_is_refused_at_its_place() {
        let refused = [
            "lodash",
            "@taji/kit",
            "@taji/plugin/window",
            "react-dom/client",
            "node:fs",
            "https://x",
            "../main",
            "/__pane__/ui/x",
            "./style.json",
            "react/jsx-runtime",
        ];
        let allowed = [
            "react",
            "@taji/plugin",
            "@taji/plugin/chart",
            "@taji/plugin/kit",
            "./row",
            "./row.tsx",
            "./style.css",
        ];
        let lines: Vec<String> = (refused.iter().chain(&allowed))
            .map(|s| format!("import \"{s}\";"))
            .collect();
        let pane = lines.join("\n") + "\n";
        let found = found(&[("ui/plugin.tsx", &pane), ("ui/row.tsx", ROW)], None);
        let mut at: Vec<(u32, u32)> = Vec::new();
        for d in found.iter().filter(|d| d.rule == REFUSED) {
            assert_eq!(d.file, "ui/plugin.tsx", "{d:?}");
            assert_eq!(
                d.message,
                "a pane imports react, @taji/plugin, @taji/plugin/chart, @taji/plugin/kit, the packages its package.json declares and its own files in ui/ alone"
            );
            assert_eq!(d.step, Step::Lint);
            at.push((d.line, d.column));
        }
        at.sort_unstable();
        // Each specifier's literal, after `import `.
        let expected: Vec<(u32, u32)> = (1..=u32::try_from(refused.len()).unwrap())
            .map(|line| (line, 8))
            .collect();
        assert_eq!(at, expected, "{found:?}");
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_fault_in_a_pane_is_a_finding_at_its_line_under_its_rule() {
        for (case, files, line, rule) in [
            (
                "a member the pane is not given",
                vec![(
                    "ui/plugin.tsx",
                    "export const a = 1;\nimport { verb } from \"@taji/plugin\";\nexport const b = verb;\n",
                )],
                2,
                "TS2305",
            ),
            (
                "a type error in JSX props",
                vec![
                    (
                        "ui/plugin.tsx",
                        "import { Row } from \"./row\";\n\nexport const a = <Row n=\"1\" />;\n",
                    ),
                    ("ui/row.tsx", ROW),
                ],
                3,
                "TS2322",
            ),
            (
                "a @ts-ignore",
                vec![(
                    "ui/plugin.tsx",
                    "export const a = 1;\n// @ts-ignore\nexport const b: number = \"x\";\n",
                )],
                2,
                "@ts-ignore",
            ),
        ] {
            let found = found(&files, None);
            assert_eq!(
                placed(&found),
                [("ui/plugin.tsx", line, rule)],
                "{case}: {found:?}"
            );
        }
        let pane = "export const a = 1;\nexport const b = require(\"x\");\n";
        let found = found(&[("ui/plugin.tsx", pane)], None);
        assert!(
            placed(&found).contains(&("ui/plugin.tsx", 2, "TS2591")),
            "a require: {found:?}"
        );
    }

    /// An environment holding `padder`, typed, as a lay leaves one.
    fn padder() -> tempfile::TempDir {
        let env = tempfile::tempdir().unwrap();
        let package = env.path().join("node_modules/padder");
        std::fs::create_dir_all(&package).unwrap();
        for (file, text) in [
            (
                "package.json",
                "{\"name\":\"padder\",\"version\":\"1.0.0\",\"types\":\"index.d.ts\",\"main\":\"index.js\"}",
            ),
            (
                "index.d.ts",
                "export declare function pad(s: string): string;\n",
            ),
            ("index.js", "export function pad(s) { return ` ${s}`; }\n"),
        ] {
            std::fs::write(package.join(file), text).unwrap();
        }
        env
    }

    /// A pane importing the package its `package.json` declares, a path in
    /// it and its own sheet has no finding; a package it does not declare is
    /// refused at its line.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_imports_its_declared_packages_and_its_own_sheets() {
        let env = padder();
        let pane = "import { pad } from \"padder\";\n\
            import { pad as again } from \"padder/index.js\";\n\
            import \"./look.css\";\n\
            \n\
            export const padded = pad(again(\"a\"));\n";
        let package = "{\"dependencies\": {\"padder\": \"^1.0.0\"}}";
        let files = [
            ("package.json", package),
            ("ui/plugin.tsx", pane),
            ("ui/look.css", ".a {}\n"),
        ];
        assert_eq!(found(&files, Some(env.path())), Vec::new());
        let undeclared = format!("{pane}import {{ x }} from \"padder2\";\nexport const y = x;\n");
        let found = found(
            &[files[0], ("ui/plugin.tsx", &undeclared)],
            Some(env.path()),
        );
        let refused: Vec<_> = (found.iter().filter(|d| d.rule == REFUSED))
            .map(|d| (d.file.as_str(), d.line))
            .collect();
        assert_eq!(refused, [("ui/plugin.tsx", 6)], "{found:?}");
    }

    /// A pane using React, its declarations, `Chart`'s and the kit's (a part,
    /// a Base UI part rendering a part, an icon), beside a backend importing
    /// a package of its environment, has no finding.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_backend_importing_its_dependency_passes_beside_a_pane() {
        let env = padder();
        let main = "import { pad } from \"padder\";\n\nexport const padded = pad(\"a\");\n";
        let pane = "import { useState } from \"react\";\n\
            import { definePlugin, type PaneProps, useQuotes } from \"@taji/plugin\";\n\
            import type { PlotTokens } from \"@taji/plugin/chart\";\n\
            import { Dialog, Float, Switch, X } from \"@taji/plugin/kit\";\n\
            import { Row } from \"./row.tsx\";\n\
            \n\
            export const tokens: PlotTokens | null = null;\n\
            \n\
            function Body(p: PaneProps) {\n\
            \x20 const [n, setN] = useState(0);\n\
            \x20 const [q] = useQuotes([\"SPY\"]);\n\
            \x20 return (\n\
            \x20   <Dialog.Root open={n > 0} onOpenChange={(open) => setN(open ? 1 : 0)}>\n\
            \x20     <button type=\"button\" onClick={() => setN(n + 1)}>{p.place} {q?.last ?? \"-\"} <Row n={n} /></button>\n\
            \x20     <Dialog.Portal>\n\
            \x20       <Dialog.Popup className=\"dlg\" render={(props) => <Float {...props} corner=\"--r-glass-dialog\" />}>\n\
            \x20         <Switch on={n > 1} label=\"More\" eid=\"p.more\" onValueChange={(on) => setN(on ? 2 : 1)} />\n\
            \x20         <Dialog.Close aria-label=\"Close\"><X size={16} /></Dialog.Close>\n\
            \x20       </Dialog.Popup>\n\
            \x20     </Dialog.Portal>\n\
            \x20   </Dialog.Root>\n\
            \x20 );\n\
            }\n\
            \n\
            export default definePlugin({ id: \"p\", panes: [{ kind: \"k\", label: \"K\", Body }] });\n";
        let found = found(
            &[
                ("main.ts", main),
                ("ui/plugin.tsx", pane),
                ("ui/row.tsx", ROW),
            ],
            Some(env.path()),
        );
        assert_eq!(found, Vec::new());
    }
}
