//! A written pane's transform (P1, D4): its sources, flat in `ui/`, bundled
//! by Taji's Bun from `ui/plugin.tsx` into one ES module with its v3 source
//! map, each of [`RUNTIME_IMPORTS`] left external, an own file inlined, an
//! own `./<name>.css` dropped (the frame links it), and any other bare import
//! taken from the version's npm environment with its CSS. One sandboxed Bun
//! reads its helper ([`HELPER`], passed by `-e`) and the sources on its
//! stdin, granted its binary and the environment alone, no write, no network,
//! in its [`Runs`] with its stdout unlogged. It refuses another `react/…` or
//! `react-dom/…` and a package the environment does not hold, each at its
//! line; the checkers place an own file's other refusals ([`crate::lint`]),
//! and [`PANE_IMPORTS`] is the list they are built from, [`RUNTIME_IMPORTS`]
//! the frame's import map's.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::lint::{Diagnostic, Step};
use crate::process::{clip, real};
use crate::registry::{Fed, Runs};
use crate::sandbox::{Gate, Policy};
use crate::supervise::Confine;

/// The bare imports a pane may name beside its own files.
pub const PANE_IMPORTS: [&str; 4] = [
    "react",
    "@taji/plugin",
    "@taji/plugin/chart",
    "@taji/plugin/kit",
];

/// What the frame runtime serves, each a module of its own: [`PANE_IMPORTS`],
/// `react/jsx-runtime` (JSX compiles to it) and `react-dom` (a package's
/// import, never a pane's own), so the frame holds one copy of each; the
/// bundle keeps each external.
pub const RUNTIME_IMPORTS: [&str; 6] = [
    "react",
    "react/jsx-runtime",
    "react-dom",
    "@taji/plugin",
    "@taji/plugin/chart",
    "@taji/plugin/kit",
];

/// The helper Bun runs: one file, importing nothing.
const HELPER: &str = include_str!("pane.js");

/// How long the helper may run before it is ended and the transform answers `Err`.
const WAIT: Duration = Duration::from_secs(60);

/// A pane's one module, its v3 map (each own source named `ui/<name>`, a
/// package's from its `node_modules/`), and its packages' CSS, empty for none.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Bundle {
    pub code: String,
    pub map: String,
    pub css: String,
}

/// What a transform answered: the bundle, `None` with any error, and each
/// error, Bun's (`transform`) or the sources' own layout (`files`, at line 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transformed {
    pub bundle: Option<Bundle>,
    pub errors: Vec<Diagnostic>,
}

/// `files`, each `.ts` and `.tsx` under a version's `ui/` by its path from
/// the version and its text, bundled by one Bun run started at `/`, which
/// every sandbox's root holds: bubblewrap cannot start a child in a directory
/// it does not bind, and the version's is not granted. On Windows it starts
/// in an empty directory of `runs`' that it may write: Bun lists its cwd, which
/// the container refuses under a read grant (oven-sh/bun#48581). `env` is the version's
/// npm environment, read by its real path. A source in a directory under
/// `ui/`, or two whose stems are one with case folded, is a `files` error,
/// and then nothing runs. Blocks its caller's thread, which must be no
/// runtime's.
///
/// # Errors
/// No Bun, `env` unresolved, the gate's `Err`, or Bun not started, past
/// [`WAIT`] or its ceiling, failed or answered other than its bundle.
pub fn transform(
    files: &[(String, String)],
    env: Option<&Path>,
    gate: &Gate,
    runs: &Runs,
) -> Result<Transformed, String> {
    helped(HELPER, files, env, gate, runs)
}

fn helped(
    helper: &str,
    files: &[(String, String)],
    env: Option<&Path>,
    gate: &Gate,
    runs: &Runs,
) -> Result<Transformed, String> {
    let errors = unflat(files);
    if !errors.is_empty() {
        return Ok(Transformed {
            bundle: None,
            errors,
        });
    }
    let backend = gate.clone()?;
    let bun = taji_bun::tool("bun")?;
    let bun = real(&bun).map_err(|e| format!("{}: {e}", bun.display()))?;
    let env =
        (env.map(|env| real(env).map_err(|e| format!("{}: {e}", env.display())))).transpose()?;
    let argv: Vec<String> = std::iter::once(bun.to_string_lossy().into_owned())
        .chain(taji_bun::GUARDS.map(String::from))
        .chain(["-e".into(), helper.into()])
        .collect();
    let scratch = (cfg!(windows).then(|| runs.scratch("pane"))).transpose()?;
    let cwd = (scratch.as_ref())
        .map(|s| real(s.path()).map_err(|e| format!("{}: {e}", s.path().display())))
        .transpose()?;
    let policy = Policy {
        read: std::iter::once(bun).chain(env.clone()).collect(),
        write: cwd.iter().cloned().collect(),
        env: Vec::new(),
        proxy: None,
    };
    let sources: BTreeMap<&str, &str> = (files.iter())
        .map(|(file, text)| (file.as_str(), text.as_str()))
        .collect();
    let fed = Fed {
        stdin: json!({ "files": sources, "env": env, "runtime": RUNTIME_IMPORTS })
            .to_string()
            .into_bytes(),
        logged: false,
    };
    let ran = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| format!("bun: its runtime: {e}"))?
        .block_on(runs.ran(
            argv,
            cwd.as_deref().unwrap_or(Path::new("/")),
            Confine::sandboxed(backend, policy),
            WAIT,
            || false,
            fed,
        ))?;
    if let Some(breach) = ran.breach {
        return Err(format!("bun: {breach}"));
    }
    if ran.cut() {
        return Err(format!("bun: no exit in {} s", WAIT.as_secs()));
    }
    if ran.status.code != Some(0) {
        return Err(format!(
            "bun {}: {}",
            ran.status.said,
            clip(ran.last.trim())
        ));
    }
    let said: Said = serde_json::from_slice(&ran.out)
        .map_err(|e| format!("bun: its answer: {e}: {}", clip(&ran.last)))?;
    Ok(Transformed {
        bundle: said.bundle,
        errors: (said.errors.into_iter())
            .map(|e| Diagnostic {
                file: e.file,
                line: e.line,
                column: e.column,
                rule: e.rule,
                message: e.message,
                step: Step::Pane,
            })
            .collect(),
    })
}

/// The helper's stdout.
#[derive(Deserialize)]
struct Said {
    bundle: Option<Bundle>,
    errors: Vec<Placed>,
}

#[derive(Deserialize)]
struct Placed {
    file: String,
    line: u32,
    column: u32,
    rule: String,
    message: String,
}

/// A `files` error, at line 0, for each source not flat in `ui/` and each
/// whose stem, case folded, an earlier one's already is: one `./<stem>` for
/// two files, and one file on a case-insensitive disk.
fn unflat(files: &[(String, String)]) -> Vec<Diagnostic> {
    let refused = |file: &str, message: String| Diagnostic {
        file: file.into(),
        line: 0,
        column: 0,
        rule: "files".into(),
        message,
        step: Step::Pane,
    };
    let mut seen: Vec<(String, &str)> = Vec::new();
    let mut found = Vec::new();
    for (file, _) in files {
        let Some(name) = file.strip_prefix("ui/").filter(|n| !n.contains('/')) else {
            found.push(refused(
                file,
                format!("{file}: a pane's sources sit flat in ui/, in no directory under it"),
            ));
            continue;
        };
        let stem = (name
            .strip_suffix(".tsx")
            .or_else(|| name.strip_suffix(".ts")))
        .unwrap_or(name);
        let folded = stem.to_lowercase();
        match seen.iter().find(|(s, _)| *s == folded) {
            Some((_, first)) => found.push(refused(
                file,
                format!("{file} and {first} are one import, ./{folded}: rename one"),
            )),
            None => seen.push((folded, file)),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<(String, String)> {
        (names.iter())
            .map(|n| ((*n).to_string(), "export const x = 1;\n".to_string()))
            .collect()
    }

    /// Each refused layout answers a `files` error at line 0 and starts no
    /// helper: its gate refuses, and its runs' folder is never made.
    fn refused(names: &[&str]) -> Vec<Diagnostic> {
        let dir = tempfile::tempdir().unwrap();
        let runs = Runs::new(
            std::sync::Arc::new(crate::supervise::Log::new(dir.path().join("log"))),
            dir.path().join("run"),
        );
        let gate: Gate = Err("no helper may start".into());
        let answered = transform(&files(names), None, &gate, &runs).unwrap();
        assert_eq!(answered.bundle, None);
        assert!(!dir.path().join("run").exists(), "no run was started");
        answered.errors
    }

    #[test]
    fn a_source_in_a_directory_under_ui_or_of_anothers_stem_is_a_files_error() {
        for (names, file, message) in [
            (
                &["ui/plugin.tsx", "ui/parts/row.tsx"][..],
                "ui/parts/row.tsx",
                "ui/parts/row.tsx: a pane's sources sit flat in ui/, in no directory under it",
            ),
            (
                &["ui/plugin.tsx", "ui/a.ts", "ui/a.tsx"],
                "ui/a.tsx",
                "ui/a.tsx and ui/a.ts are one import, ./a: rename one",
            ),
            (
                &["ui/plugin.tsx", "ui/Table.tsx", "ui/table.ts"],
                "ui/table.ts",
                "ui/table.ts and ui/Table.tsx are one import, ./table: rename one",
            ),
        ] {
            let error = Diagnostic {
                file: file.into(),
                line: 0,
                column: 0,
                rule: "files".into(),
                message: message.into(),
                step: Step::Pane,
            };
            assert_eq!(refused(names), [error], "{names:?}");
        }
    }

    #[test]
    fn the_helper_is_under_16_kib() {
        assert!(HELPER.len() < 16 * 1024, "{} bytes", HELPER.len());
    }
}

/// Each starts Bun under this host's sandbox.
#[cfg(test)]
mod heavy_transform {
    use std::path::PathBuf;
    use std::sync::Arc;
    #[cfg(not(windows))]
    use std::time::Instant;

    use super::*;
    use crate::sandbox::probe;
    use crate::supervise::Log;

    /// A version's directory holding `files`, and runs under `<home>/run`.
    struct Write {
        dir: tempfile::TempDir,
        home: tempfile::TempDir,
        runs: Runs,
        files: Vec<(String, String)>,
    }

    fn write(files: &[(&str, &str)]) -> Write {
        let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let files: Vec<(String, String)> = (files.iter())
            .map(|(f, t)| ((*f).to_string(), (*t).to_string()))
            .collect();
        std::fs::create_dir(dir.path().join("ui")).unwrap();
        for (file, text) in &files {
            std::fs::write(dir.path().join(file), text).unwrap();
        }
        let runs = Runs::new(
            Arc::new(Log::new(home.path().join("log"))),
            home.path().join("run"),
        );
        Write {
            dir,
            home,
            runs,
            files,
        }
    }

    impl Write {
        fn transformed(&self) -> Transformed {
            transform(&self.files, None, &probe(false), &self.runs).unwrap()
        }
    }

    fn bundle(t: &Transformed) -> &Bundle {
        t.bundle
            .as_ref()
            .unwrap_or_else(|| panic!("no bundle: {t:?}"))
    }

    /// Each error's file, line, column and message.
    fn placed(t: &Transformed) -> Vec<(&str, u32, u32, &str)> {
        assert!(t.bundle.is_none(), "{t:?}");
        (t.errors.iter())
            .inspect(|e| assert_eq!((e.rule.as_str(), e.step), ("transform", Step::Pane)))
            .map(|e| (e.file.as_str(), e.line, e.column, e.message.as_str()))
            .collect()
    }

    const PLUGIN: &str = "import { definePlugin } from \"@taji/plugin\";\n\
        import { Row } from \"./row\";\n\
        export default definePlugin({ id: \"p\", panes: [{ kind: \"k\", label: \"K\", Body: () => <div><Row n={1} /></div> }] });\n";
    const ROW: &str = "export function Row(p: { n: number }) {\n  return <span>{`row-marker-${p.n}`}</span>;\n}\n";

    #[test]
    fn a_panes_own_files_bundle_to_one_module_without_its_sheet_and_out_of_the_bun_log() {
        let w = write(&[("ui/plugin.tsx", PLUGIN), ("ui/row.tsx", ROW)]);
        let t = w.transformed();
        assert_eq!(t.errors, Vec::new());
        let b = bundle(&t);
        assert!(b.code.contains("row-marker-"), "{}", b.code);
        assert!(!b.code.contains("./row"), "{}", b.code);
        for external in ["react/jsx-runtime", "@taji/plugin"] {
            assert!(
                b.code.contains(&format!("from\"{external}\"")),
                "{}",
                b.code
            );
        }
        let map: serde_json::Value = serde_json::from_str(&b.map).unwrap();
        assert_eq!(map["version"], 3);
        let mut sources: Vec<&str> = (map["sources"].as_array().unwrap().iter())
            .filter_map(|s| s.as_str())
            .collect();
        sources.sort_unstable();
        assert_eq!(sources, ["ui/plugin.tsx", "ui/row.tsx"]);
        assert_eq!(b.css, "");
        let logged = w.home.path().join("run").join("bun.log");
        let said = std::fs::read_to_string(&logged).unwrap_or_default();
        assert!(!said.contains("row-marker-"), "its code is logged: {said}");
        assert!(!said.contains("\"mappings\""), "its map is logged: {said}");

        let pane = "import \"./look.css\";\nexport default 1;\n";
        let w = write(&[("ui/plugin.tsx", pane)]);
        let b = w.transformed().bundle.unwrap();
        assert_eq!(b.css, "", "the frame links its own sheet");
        assert!(!b.code.contains("look"), "{}", b.code);
    }

    #[test]
    fn a_transform_error_is_at_its_line_and_column() {
        for (case, files, at, message) in [
            (
                "react-dom/client",
                vec![(
                    "ui/plugin.tsx",
                    "const a = 1;\nimport { createRoot } from \"react-dom/client\";\nexport default [a, createRoot];\n",
                )],
                ("ui/plugin.tsx", 2, 28),
                Some("react-dom/client is not served to a pane"),
            ),
            (
                "a bare package with no environment",
                vec![
                    (
                        "ui/plugin.tsx",
                        "import { x } from \"./row\";\nexport default x;\n",
                    ),
                    (
                        "ui/row.ts",
                        "export const y = 1;\nimport pad from \"left-pad\";\nexport const x = pad;\n",
                    ),
                ],
                ("ui/row.ts", 2, 17),
                Some("left-pad is no package of this pane: declare it in package.json"),
            ),
            (
                "a syntax error",
                vec![("ui/plugin.tsx", "const a = 1;\nconst b = (;\n")],
                ("ui/plugin.tsx", 2, 12),
                None,
            ),
        ] {
            let t = write(&files).transformed();
            let [(file, line, column, said)] = placed(&t)[..] else {
                panic!("{case}: not one error: {t:?}");
            };
            assert_eq!((file, line, column), at, "{case}");
            if let Some(message) = message {
                assert_eq!(said, message, "{case}");
            }
        }
    }

    /// The spike of D4: a pane importing `d3-scale` (eight packages in Bun's
    /// isolated store) and `react-loading-skeleton` (importing `react`, with
    /// its sheet), from an environment laid off npm as a version's is, then
    /// bundled in the sandbox granted that environment. Prints both times.
    #[cfg(not(windows))]
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_bundles_its_packages_from_a_laid_environment() {
        let state = tempfile::tempdir().unwrap();
        let runs = Runs::new(
            Arc::new(Log::new(state.path().join("log"))),
            state.path().join("run"),
        );
        let dependencies = std::collections::BTreeMap::from([
            ("d3-scale".to_string(), "4.0.2".to_string()),
            ("react-loading-skeleton".to_string(), "3.5.0".to_string()),
        ]);
        let laying = Instant::now();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let lock = rt
            .block_on(crate::npm::resolve(
                &dependencies,
                state.path(),
                crate::proxy::system,
                probe(true).unwrap(),
                &runs,
            ))
            .unwrap_or_else(|fail| panic!("{fail}"));
        let lock_file = state.path().join("bun.lock");
        std::fs::write(&lock_file, lock).unwrap();
        let env = rt
            .block_on(crate::npm::environment(
                &lock_file,
                state.path(),
                crate::proxy::system,
                || probe(true),
                &runs,
            ))
            .unwrap_or_else(|fail| panic!("{fail}"));
        drop(rt);
        let laid = laying.elapsed();
        let pane = "import { definePlugin } from \"@taji/plugin\";\n\
            import { scaleLinear } from \"d3-scale\";\n\
            import Skeleton from \"react-loading-skeleton\";\n\
            import \"react-loading-skeleton/dist/skeleton.css\";\n\
            import { Row } from \"./row\";\n\
            const s = scaleLinear().domain([0, 1]).range([0, 100]);\n\
            export default definePlugin({ id: \"p\", panes: [{ kind: \"k\", label: \"K\", Body: () => <div><Skeleton /><Row n={s(0.5)} /></div> }] });\n";
        let w = write(&[("ui/plugin.tsx", pane), ("ui/row.tsx", ROW)]);
        let bundling = Instant::now();
        let t = transform(&w.files, Some(&env), &probe(false), &w.runs).unwrap();
        let bundled = bundling.elapsed();
        println!(
            "laid in {:.2} s, bundled in {:.2} s of {} s",
            laid.as_secs_f64(),
            bundled.as_secs_f64(),
            WAIT.as_secs()
        );
        assert_eq!(t.errors, Vec::new());
        let b = bundle(&t);
        assert!(b.code.contains("function linear"), "d3-scale is inlined");
        assert!(
            b.code.contains("react-loading-skeleton"),
            "the skeleton is inlined"
        );
        assert!(
            b.code.contains("from\"react\""),
            "a package's react stays external"
        );
        assert!(!b.code.contains("__SECRET_INTERNALS") && !b.code.contains("react.production"));
        assert!(b.css.contains(".react-loading-skeleton"), "{}", b.css);
        let map: serde_json::Value = serde_json::from_str(&b.map).unwrap();
        let sources: Vec<&str> = (map["sources"].as_array().unwrap().iter())
            .filter_map(|s| s.as_str())
            .collect();
        assert!(sources.contains(&"ui/row.tsx"), "{sources:?}");
        assert!(
            sources
                .iter()
                .any(|s| s.starts_with("node_modules/.bun/d3-scale@4.0.2/")),
            "{sources:?}"
        );
    }

    /// The helper, its reads of `paths` first: each answers `read` or Bun's
    /// error, as its errors, beside the bundle it built.
    fn reading(paths: &[PathBuf]) -> String {
        let paths = serde_json::to_string(&paths).unwrap();
        let tries = format!(
            "const tried = [];\nfor (const p of {paths}) {{\n  try {{ await Bun.file(p).text(); tried.push({{ file: p, message: \"read\" }}); }}\n  catch (e) {{ tried.push({{ file: p, message: String(e?.code ?? e) }}); }}\n}}\n"
        );
        let helper = HELPER.replacen(
            "JSON.stringify({ bundle, errors })",
            "JSON.stringify({ bundle, errors: tried.map((t) => ({ ...t, line: 0, column: 0, rule: \"read\" })) })",
            1,
        );
        assert_ne!(helper, HELPER);
        format!("{tries}{helper}")
    }

    /// On Windows the helper's child writes its cwd, the scratch the kernel removes after, and nothing else.
    #[cfg(windows)]
    #[test]
    fn the_child_writes_nowhere_but_its_scratch_which_is_removed() {
        let w = write(&[("ui/plugin.tsx", PLUGIN), ("ui/row.tsx", ROW)]);
        let bun = real(&taji_bun::tool("bun").unwrap()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let paths = [
            PathBuf::from("mine.txt"),
            bun.parent().unwrap().join("pane-probe.txt"),
            real(w.dir.path()).unwrap().join("ui/pane-probe.txt"),
            real(w.home.path()).unwrap().join("pane-probe.txt"),
            real(outside.path()).unwrap().join("pane-probe.txt"),
            std::env::temp_dir().join("pane-probe.txt"),
            PathBuf::from(std::env::var("USERPROFILE").unwrap()).join("pane-probe.txt"),
        ];
        let listed = serde_json::to_string(&paths).unwrap();
        let tries = format!(
            "const tried = [];\nfor (const p of {listed}) {{\n  try {{ await Bun.write(p, \"x\"); tried.push({{ file: p, message: \"wrote\" }}); }}\n  catch (e) {{ tried.push({{ file: p, message: String(e?.code ?? e) }}); }}\n}}\n"
        );
        let helper = HELPER.replacen(
            "JSON.stringify({ bundle, errors })",
            "JSON.stringify({ bundle, errors: tried.map((t) => ({ ...t, line: 0, column: 0, rule: \"write\" })) })",
            1,
        );
        let t = helped(
            &format!("{tries}{helper}"),
            &w.files,
            None,
            &probe(false),
            &w.runs,
        )
        .unwrap();
        assert!(
            bundle(&t).code.contains("row-marker-"),
            "Bun ran the helper"
        );
        let tried: Vec<(String, String)> = (t.errors.into_iter())
            .map(|e| (e.file, e.message))
            .collect();
        let wrote: Vec<&str> = (tried.iter())
            .filter(|(_, said)| said == "wrote")
            .map(|(file, _)| file.as_str())
            .collect();
        assert_eq!(wrote, ["mine.txt"], "{tried:?}");
        for path in &paths[1..] {
            assert!(!path.exists(), "{}", path.display());
        }
        let left: Vec<_> = std::fs::read_dir(w.home.path().join("run"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("pane-"))
            .collect();
        assert_eq!(left, Vec::<String>::new());
    }

    /// The helper, under the sandbox, its child first reading the Bun binary,
    /// the test's own binary, the write's `ui/plugin.tsx` by its path and
    /// `ui/row.tsx` from its cwd: only the first is read.
    #[test]
    fn the_child_reads_nothing_but_the_bun_binary() {
        let w = write(&[("ui/plugin.tsx", PLUGIN), ("ui/row.tsx", ROW)]);
        let bun = real(&taji_bun::tool("bun").unwrap()).unwrap();
        let paths = [
            bun.clone(),
            std::env::current_exe().unwrap(),
            real(&w.dir.path().join("ui/plugin.tsx")).unwrap(),
            PathBuf::from("ui/row.tsx"),
        ];
        let t = helped(&reading(&paths), &w.files, None, &probe(false), &w.runs).unwrap();
        assert!(
            bundle(&t).code.contains("row-marker-"),
            "Bun ran the helper"
        );
        let tried: Vec<(String, String)> = (t.errors.into_iter())
            .map(|e| (e.file, e.message))
            .collect();
        let read: Vec<&str> = (tried.iter())
            .filter(|(_, said)| said == "read")
            .map(|(file, _)| file.as_str())
            .collect();
        assert_eq!(tried.len(), paths.len(), "{tried:?}");
        assert_eq!(read, [bun.to_string_lossy()], "{tried:?}");
    }
}
