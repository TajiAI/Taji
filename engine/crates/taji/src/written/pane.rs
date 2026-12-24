//! A written plugin's pane (P1, D4): `[[ui.panes]]` drawn by TSX flat in
//! `ui/`, `ui/plugin.tsx` its entry, alone or beside a Python or TypeScript
//! backend, its packages in `package.json` either way. Its check bundles the
//! sources and their packages with Taji's Bun
//! ([`taji_host::pane`]) beside the checkers, and keeps the bundle, its map
//! and its packages' CSS in the version's [`DIR`], a kernel file, stored by
//! the version's rename, beside one sheet ([`SHEET`]): that CSS, then each
//! `ui/<name>.css`. A version written before D4 keeps a module per source
//! there, served as stored. A fault the window reports is placed by the
//! innermost frame of its stack in the seated version's modules whose map
//! names an own source ([`frame`], [`source_at`]).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use taji_host::lint::{Diagnostic, Step};
use taji_host::pane::Bundle;
use taji_host::registry::Runs;
use taji_host::sandbox::Gate;
use taji_plugin::Manifest;

use super::Files;

/// Where a version keeps its bundle, `plugin.js` and `plugin.js.map` (before
/// D4, a module and its map per source), and [`BUNDLE_CSS`].
pub(super) const DIR: &str = ".pane";
/// The version's sheets as one, in [`DIR`].
pub(crate) const SHEET: &str = "pane.css";
/// Its packages' CSS, in [`DIR`] where a package's was imported.
const BUNDLE_CSS: &str = "bundle.css";
/// The most a bundle may weigh, its code and CSS: every version's is kept for good.
const BUNDLE_MAX: usize = 8 << 20;
/// The pane's entry, whose default export is `definePlugin(...)`.
const ENTRY: &str = "ui/plugin.tsx";
/// A packed pane's files: a written version never holds them.
const PACKED: [&str; 2] = ["ui/index.js", "ui/index.css"];

/// Whether `m` declares a pane.
pub(super) fn declares(m: &Manifest) -> bool {
    m.ui.as_ref().is_some_and(|ui| !ui.panes.is_empty())
}

/// `files`, whose manifest is `m`, held to a written pane's rules: no packed
/// pane's file, no sheet below `ui/`, and a pane's entry beside it.
///
/// # Errors
/// The sentence naming the file or the table and what to change.
pub(super) fn admits(m: &Manifest, files: &Files) -> Result<(), String> {
    if let Some(path) = (files.0.keys()).find(|p| PACKED.contains(&&*p.to_lowercase())) {
        return Err(format!(
            "`{path}` is a packed pane's file: a written pane is `{ENTRY}`, which the kernel transforms, so leave it out"
        ));
    }
    if let Some(path) = (files.0.keys()).find(|p| sheet(p) && p[3..].contains('/')) {
        return Err(format!(
            "`{path}` is a sheet below `ui/`: a written pane's sheets are flat in `ui/`, so move it there"
        ));
    }
    let Some(pane) = (m.ui.iter()).flat_map(|ui| ui.panes.first()).next() else {
        return Ok(());
    };
    if !files.0.contains_key(ENTRY) {
        return Err(format!(
            "[[ui.panes]] `{}` is drawn by `{ENTRY}`, which this write does not hold: write it, its default export `definePlugin(...)`",
            pane.kind
        ));
    }
    Ok(())
}

/// Each `.ts` and `.tsx` under `ui/` of `dir`'s version, bundled by one
/// Bun run in `runs` with the packages of `env`, its environment: its bundle, none with an error, and each error at its
/// place, a bundle past [`BUNDLE_MAX`] among them ([`capped`]).
///
/// # Errors
/// `dir`'s files unread, or [`taji_host::pane::transform`]'s: Bun did not run.
pub(super) fn transformed(
    dir: &Path,
    env: Option<&Path>,
    gate: &Gate,
    runs: &Runs,
) -> Result<(Option<Bundle>, Vec<Diagnostic>), String> {
    let sources: Vec<(String, String)> = (Files::read(dir)?.0.into_iter())
        .filter(|(path, _)| {
            path.starts_with("ui/") && (path.ends_with(".ts") || path.ends_with(".tsx"))
        })
        .collect();
    let done = taji_host::pane::transform(&sources, env, gate, runs)?;
    Ok(capped(done.bundle, done.errors))
}

/// `bundle`, or none and a `pane` finding at [`ENTRY`]'s line 0 where its
/// code and CSS weigh past [`BUNDLE_MAX`].
fn capped(
    bundle: Option<Bundle>,
    mut errors: Vec<Diagnostic>,
) -> (Option<Bundle>, Vec<Diagnostic>) {
    let Some(weight) = (bundle.as_ref()).map(|b| b.code.len() + b.css.len()) else {
        return (bundle, errors);
    };
    if weight <= BUNDLE_MAX {
        return (bundle, errors);
    }
    #[allow(clippy::cast_precision_loss)]
    let mib = weight as f64 / f64::from(1 << 20);
    errors.push(Diagnostic {
        file: ENTRY.into(),
        line: 0,
        column: 0,
        rule: "bundle".into(),
        message: format!(
            "the pane's bundle is {mib:.1} MiB, at most {}: drop or replace a package",
            BUNDLE_MAX >> 20
        ),
        step: Step::Pane,
    });
    (None, errors)
}

/// Whether `path` is a sheet under `ui/`.
fn sheet(path: &str) -> bool {
    path.starts_with("ui/") && path.ends_with(".css")
}

/// `bundle` written into `dir`'s [`DIR`] as `plugin.js`, its map beside it
/// as `plugin.js.map` and its packages' CSS, where any, as [`BUNDLE_CSS`];
/// and, where either is, that CSS then each `ui/<name>.css` in path order as
/// one [`SHEET`], unprocessed.
///
/// # Errors
/// `dir`'s files unread, or a file not written.
pub(super) fn keep(dir: &Path, bundle: &Bundle) -> Result<(), String> {
    let at = dir.join(DIR);
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir(&at).map_err(|e| failed(&at, e))?;
    let css = (!bundle.css.is_empty()).then_some((BUNDLE_CSS, &bundle.css));
    for (file, text) in [("plugin.js", &bundle.code), ("plugin.js.map", &bundle.map)]
        .into_iter()
        .chain(css)
    {
        let path = at.join(file);
        std::fs::write(&path, text).map_err(|e| failed(&path, e))?;
    }
    let own = (Files::read(dir)?.0.into_iter())
        .filter(|(path, _)| sheet(path))
        .map(|(_, text)| text);
    let sheets: String = (css.map(|(_, text)| text.clone()).into_iter())
        .chain(own)
        .map(|text| text + "\n")
        .collect();
    if !sheets.is_empty() {
        let path = at.join(SHEET);
        std::fs::write(&path, sheets).map_err(|e| failed(&path, e))?;
    }
    Ok(())
}

/// This kernel's launch nonce, 16 hex characters: the path segment a written
/// pane's modules are served under, `/plugin/<id>/ui/<nonce>/<N>/<name>.js`.
pub(crate) fn nonce() -> &'static str {
    static NONCE: OnceLock<String> = OnceLock::new();
    NONCE.get_or_init(|| crate::wire::random_hex()[..16].to_string())
}

/// A source file, line and column, each from 1.
type Place = (String, u32, u32);

/// Where `stack`'s fault lands in `id`'s version: the version of its first
/// frame in one of `id`'s modules under [`nonce`], and the innermost of that
/// version's frames whose module's map (in `dir(<version>)`'s [`DIR`])
/// places it in an own source ([`source`]): that file, line and column, each
/// from 1; a frame placed in a package is skipped. `None` for a stack with
/// no frame in `id`'s modules.
pub(super) fn frame(
    id: &str,
    stack: &str,
    dir: impl Fn(u32) -> PathBuf,
) -> Option<(u32, Option<Place>)> {
    let under = format!("/plugin/{id}/ui/{}/", nonce());
    let mut frames = stack.lines().filter_map(|frame| {
        let (_, at) = frame.split_once(&under)?;
        let at = at.split(|c: char| c == ')' || c.is_whitespace()).next()?;
        let (n, at) = at.split_once('/')?;
        let mut at = at.rsplitn(3, ':');
        let (column, line, name) = (at.next()?, at.next()?, at.next()?);
        Some((
            n.parse::<u32>().ok()?,
            name,
            line.parse().ok()?,
            column.parse().ok()?,
        ))
    });
    let (n, name, line, column) = frames.next()?;
    let dir = dir(n);
    let placed = std::iter::once((n, name, line, column))
        .chain(frames)
        .filter(|(version, ..)| *version == n)
        .find_map(|(_, name, line, column)| source(&dir, name, line, column));
    Some((n, placed))
}

/// Where `line` and `column` of module `name` of `dir`'s version come from:
/// the own source its map names (`ui/<name>.ts[x]`, a file of the version),
/// line and column, each from 1. `None` when `name` is none of the version's
/// [`DIR`] listing, or its map places nothing there or a package's file.
fn source(dir: &Path, name: &str, line: u32, column: u32) -> Option<Place> {
    let modules = dir.join(DIR);
    let module = (std::fs::read_dir(&modules).ok()?.flatten())
        .filter_map(|e| e.file_name().into_string().ok())
        .find(|listed| listed.ends_with(".js") && listed == name)?;
    let map = std::fs::read_to_string(modules.join(format!("{module}.map"))).ok()?;
    let (file, line, column) = source_at(&map, line, column)?;
    // A bundle's map names `ui/<name>`; one from before D4 names it under the transform's virtual root.
    let file = file
        .rsplit_once("__pane__/")
        .map_or(file.as_str(), |(_, f)| f);
    let name = file.strip_prefix("ui/")?;
    let own = !name.contains(['/', '\\'])
        && (name.ends_with(".ts") || name.ends_with(".tsx"))
        && dir.join(file).is_file();
    own.then(|| (file.to_string(), line, column))
}

/// Decision 1: the source, line and column, each from 1, a v3 source `map`
/// places at generated `line` and `column`, each from 1: its last segment on
/// that line at or before that column, its source as the map's `sources`
/// names it. `None` for none.
pub(super) fn source_at(map: &str, line: u32, column: u32) -> Option<Place> {
    #[derive(serde::Deserialize)]
    struct Map {
        sources: Vec<String>,
        mappings: String,
    }
    let map: Map = serde_json::from_str(map).ok()?;
    // Source index, line, column and name index: deltas across the whole map.
    let mut kept = [0i64; 4];
    let mut at = None;
    for (generated, segments) in (1..=line).zip(map.mappings.split(';')) {
        let mut col = 0;
        for segment in segments.split(',').filter(|s| !s.is_empty()) {
            let fields = vlq(segment)?;
            col += fields[0];
            for (kept, delta) in kept.iter_mut().zip(&fields[1..]) {
                *kept += delta;
            }
            if generated == line && fields.len() >= 4 && col < i64::from(column) {
                at = Some((kept[0], kept[1], kept[2]));
            }
        }
    }
    let (source, line, column) = at?;
    Some((
        map.sources.get(usize::try_from(source).ok()?)?.clone(),
        u32::try_from(line + 1).ok()?,
        u32::try_from(column + 1).ok()?,
    ))
}

/// A map segment's base64 VLQ fields.
fn vlq(segment: &str) -> Option<Vec<i64>> {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut fields, mut value, mut shift) = (Vec::new(), 0i64, 0);
    for b in segment.bytes() {
        let digit = DIGITS.iter().position(|&d| d == b)? as i64;
        value += (digit & 31) << shift;
        if digit & 32 == 0 {
            fields.push(if value & 1 == 1 {
                -(value >> 1)
            } else {
                value >> 1
            });
            (value, shift) = (0, 0);
        } else {
            shift += 5;
        }
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use taji_host::lint::Step;
    use taji_host::pane::Bundle;

    use super::super::{File, Files, MANIFEST, admit};
    use super::{BUNDLE_MAX, DIR, capped, frame, nonce};
    use crate::plugin::Registry;

    const TOML: &str = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n";

    /// A pane-only plugin's files, its manifest and entry beside `more`.
    fn files(more: &[(&str, &str)]) -> Files {
        let all = [(MANIFEST, TOML), ("ui/plugin.tsx", "")].iter().chain(more);
        Files::parse(
            all.map(|(path, text)| File {
                path: (*path).into(),
                text: (*text).into(),
            })
            .collect(),
        )
        .expect("files parse")
    }

    #[test]
    fn a_sheet_flat_in_ui_is_admitted_and_one_below_it_refused() {
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        admit("mine", &files(&[("ui/chain.css", "")]), &registry).expect("flat");
        for path in ["ui/look/chain.css", "ui/a/b/c.css"] {
            assert_eq!(
                admit("mine", &files(&[(path, "")]), &registry).unwrap_err(),
                format!(
                    "`{path}` is a sheet below `ui/`: a written pane's sheets are flat in `ui/`, so move it there"
                )
            );
        }
    }

    #[test]
    fn a_versions_sheets_are_kept_as_one_in_path_order() {
        let root = tempfile::tempdir().unwrap();
        let (dir, bare) = (root.path().join("1"), root.path().join("2"));
        let sheets = [
            ("ui/b.css", ".b {}"),
            ("ui/a.css", ".a {}\n"),
            ("look.css", ".x {}"),
        ];
        let bundle = |css: &str| Bundle {
            code: String::new(),
            map: String::new(),
            css: css.into(),
        };
        files(&sheets).lay(&dir).unwrap();
        super::keep(&dir, &bundle(".pkg {}")).unwrap();
        let read = |at: &Path, name: &str| std::fs::read_to_string(at.join(".pane").join(name));
        assert_eq!(read(&dir, "pane.css").unwrap(), ".pkg {}\n.a {}\n\n.b {}\n");
        assert_eq!(read(&dir, "bundle.css").unwrap(), ".pkg {}");
        files(&[]).lay(&bare).unwrap();
        super::keep(&bare, &bundle("")).unwrap();
        assert!(read(&bare, "pane.css").is_err());
        assert!(read(&bare, "bundle.css").is_err());
    }

    #[test]
    fn a_bundle_over_the_cap_is_the_pane_finding() {
        let bundle = |n: usize| Bundle {
            code: "x".repeat(n),
            map: String::new(),
            css: ".a {}".into(),
        };
        let (kept, errors) = capped(Some(bundle(BUNDLE_MAX - 5)), Vec::new());
        assert_eq!((kept.is_some(), errors.len()), (true, 0));
        let (kept, errors) = capped(Some(bundle(BUNDLE_MAX - 4)), Vec::new());
        assert_eq!(kept, None);
        let placed: Vec<_> = (errors.iter())
            .map(|e| (e.file.as_str(), e.line, e.step, e.message.as_str()))
            .collect();
        assert_eq!(
            placed,
            [(
                "ui/plugin.tsx",
                0,
                Step::Pane,
                "the pane's bundle is 8.0 MiB, at most 8: drop or replace a package"
            )]
        );
    }

    /// A version's `ui/table.tsx` and, in `.pane/`, `modules`, each a name and its text.
    fn version(modules: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ui")).unwrap();
        std::fs::create_dir_all(dir.path().join(DIR)).unwrap();
        std::fs::write(dir.path().join("ui/table.tsx"), "").unwrap();
        for (name, text) in modules {
            std::fs::write(dir.path().join(DIR).join(name), text).unwrap();
        }
        dir
    }

    /// A stack whose frames are each `<module>:<line>:<column>` of `mine`'s version 3, innermost first.
    fn stack(frames: &[&str]) -> String {
        let at = |f: &&str| {
            format!(
                "    at f (http://127.0.0.1:7790/plugin/mine/ui/{}/3/{f})",
                nonce()
            )
        };
        let frames: Vec<String> = frames.iter().map(at).collect();
        format!("Error: no place\n{}", frames.join("\n"))
    }

    /// `table.js` and its map as the transform before D4 kept them: a throw
    /// at its line 3, column 9, from `ui/table.tsx`'s line 2, column 9. And a
    /// bundle whose line 1 is a package's and line 2 `ui/table.tsx`'s line 3,
    /// column 5.
    #[test]
    fn a_fault_lands_at_the_innermost_frame_its_versions_map_places_in_an_own_source() {
        let per_file = r#"{"version":3,"sources":["__pane__/ui/table.tsx"],"mappings":";AAAO,SAAS,GAAG,GAAG;AAAA,EACpB,MAAM,IAAI,MAAM,GAAG;AAAA;"}"#;
        let bundled = r#"{"version":3,"sources":["node_modules/.bun/x@1.0.0/node_modules/x/index.js","ui/table.tsx"],"mappings":"AAAA;ACEI"}"#;
        let per_file = version(&[("table.js", ""), ("table.js.map", per_file)]);
        let bundled = version(&[("plugin.js", ""), ("plugin.js.map", bundled)]);
        let own =
            |line: u32, column: u32| Some((3, Some(("ui/table.tsx".to_string(), line, column))));
        for (case, dir, id, frames, want) in [
            (
                "a version stored per file",
                &per_file,
                "mine",
                &["table.js:3:9"][..],
                own(2, 9),
            ),
            (
                "a module the version does not hold",
                &per_file,
                "mine",
                &["other.js:3:9"],
                Some((3, None)),
            ),
            (
                "another plugin's stack",
                &per_file,
                "yours",
                &["table.js:3:9"],
                None,
            ),
            (
                "a package's frame innermost",
                &bundled,
                "mine",
                &["plugin.js:1:2", "plugin.js:2:2"],
                own(3, 5),
            ),
            (
                "an own frame innermost",
                &bundled,
                "mine",
                &["plugin.js:2:2", "plugin.js:1:2"],
                own(3, 5),
            ),
            (
                "a package's frame alone",
                &bundled,
                "mine",
                &["plugin.js:1:2"],
                Some((3, None)),
            ),
        ] {
            let at = |_| dir.path().to_path_buf();
            assert_eq!(frame(id, &stack(frames), at), want, "{case}");
        }
    }
}

#[cfg(all(test, unix))]
pub(crate) mod heavy_tests {
    use serde_json::Value;

    use super::super::{File, Files, MANIFEST, Report};
    use crate::install::tests::Rig;
    use crate::written::tests::heavy_routes::typescript_checkers;

    const TOML: &str = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n";
    /// Throws at its line 3 for an empty place: column 15, `Error`, once the
    /// bundle's syntax minifying drops `new`.
    const TABLE: &str = "export function Table(p: { place: string }) {\n  if (p.place === \"\") {\n    throw new Error(\"no place\");\n  }\n  return <table><tbody><tr><td>{p.place}</td></tr></tbody></table>;\n}\n";

    /// A pane-only plugin whose entry imports `import` on its line 2.
    fn pane(import: &str) -> Vec<File> {
        let entry = format!(
            "import {{ definePlugin, type PaneProps }} from \"@taji/plugin\";\n{import}\nimport {{ Table }} from \"./table\";\n\nfunction Board(p: PaneProps) {{\n  return <Table place={{p.place}} />;\n}}\n\nexport default definePlugin({{ id: \"mine\", panes: [{{ kind: \"mine.board\", label: \"Board\", Body: Board }}] }});\n"
        );
        vec![
            file(MANIFEST, TOML),
            file("ui/plugin.tsx", &entry),
            file("ui/table.tsx", TABLE),
        ]
    }

    fn file(path: &str, text: &str) -> File {
        File {
            path: path.into(),
            text: text.into(),
        }
    }

    pub(crate) fn rig() -> Rig {
        let rig = Rig::new();
        typescript_checkers(&rig.state());
        rig
    }

    /// `files` checked and kept as `mine`'s next version, as a write does
    /// before its seat: its number, and the report, none for the head's files.
    fn stored(rig: &Rig, files: Vec<File>) -> Result<(u32, Option<Report>), Value> {
        let installed = &rig.installed;
        let refused = |r: crate::wire::Reply| serde_json::from_slice(&r.body).unwrap();
        let (files, m) = installed.parsed("mine", files).map_err(refused)?;
        let head = installed.written("mine").and_then(|w| w.head());
        (rig.rt
            .block_on(installed.stored_checked("mine", head, &files, &m, "a note", None)))
        .map_err(refused)
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_only_write_keeps_its_bundle_beside_its_files() {
        let rig = rig();
        let sent = pane("");
        let (n, report) = stored(&rig, sent.clone()).expect("stored");
        let steps: Vec<String> = (report.expect("checked").lines.iter())
            .map(|l| format!("{} {:?}", l.step, l.state))
            .collect();
        assert_eq!(
            steps,
            [
                "packages Ok",
                "pane Ok",
                "lint Ok",
                "types Ok",
                "manifest Ok"
            ]
        );
        let modules = rig.state().join("plugins/mine/1/.pane");
        let listed: Vec<String> = (std::fs::read_dir(&modules).unwrap().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert_eq!(listed, ["plugin.js", "plugin.js.map"]);
        let entry = std::fs::read_to_string(modules.join("plugin.js")).unwrap();
        assert!(entry.contains("function Table("), "{entry}");
        let read = rig.installed.files("mine", n).expect("its files");
        let paths: Vec<&str> = read.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, [MANIFEST, "ui/plugin.tsx", "ui/table.tsx"]);
        assert_eq!(
            Files::parse(read.files).unwrap(),
            Files::parse(sent.clone()).unwrap()
        );
        let (again, report) = stored(&rig, sent).expect("the head");
        assert_eq!((again, report), (n, None), "the head's files store nothing");
    }

    /// A pane-only write declaring `d3-format` and its types: laid with no
    /// `[process.bun]`, linted, and bundled from its environment.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_only_write_bundles_its_declared_package() {
        let rig = Rig::on(Err("no Python in a test".into()), taji_host::proxy::system);
        typescript_checkers(&rig.state());
        let mut sent =
            pane("import { format } from \"d3-format\";\nexport const percent = format(\".0%\");");
        sent.push(file(
            "package.json",
            r#"{"dependencies": {"d3-format": "3.1.0", "@types/d3-format": "3.0.4"}}"#,
        ));
        let (n, report) = stored(&rig, sent).unwrap_or_else(|body| panic!("{body}"));
        let steps: Vec<String> = (report.expect("checked").lines.iter())
            .map(|l| format!("{} {:?}", l.step, l.state))
            .collect();
        assert_eq!(steps[..2], ["packages Ok", "pane Ok"], "{steps:?}");
        let version = rig.state().join(format!("plugins/mine/{n}"));
        let code = std::fs::read_to_string(version.join(".pane/plugin.js")).unwrap();
        assert!(code.contains("function formatSpecifier("), "{code}");
        assert!(!code.contains("from\"d3-format\""), "{code}");
        assert!(version.join("bun.lock").is_file());
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_importing_outside_its_list_is_refused_at_its_line() {
        let rig = rig();
        let body = stored(&rig, pane("import \"lodash\";")).expect_err("refused");
        assert_eq!(body["error"], "check", "{body}");
        let diagnostics = body["report"]["diagnostics"].as_array().unwrap();
        assert!(
            diagnostics.iter().any(|d| d["file"] == "ui/plugin.tsx"
                && d["line"] == 2
                && d["rule"] == "lint/style/noRestrictedImports"),
            "{body}"
        );
        assert!(rig.installed.written("mine").is_none());
        let home = rig.state().join("plugins/mine");
        let left: Vec<_> = (std::fs::read_dir(&home).into_iter().flatten().flatten())
            .map(|e| e.file_name())
            .filter(|name| name != "run")
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A pane-only `mine` written, checked by the real helper, and seated:
    /// its version, `changed` drained.
    pub(crate) fn seated(rig: &Rig) -> u32 {
        let (n, _) = stored(rig, pane("")).expect("stored");
        rig.rt
            .block_on(rig.installed.seat_version("mine", n, true))
            .expect("seated");
        rig.framed();
        n
    }

    /// `mine`'s health, read by the page.
    fn health(rig: &Rig) -> Value {
        crate::wire::to_wire(
            (rig.installed)
                .health("mine", taji_plugin::Scope::Page)
                .unwrap(),
        )
    }

    /// The faults of `mine`'s `window` row.
    fn window(rig: &Rig) -> Vec<Value> {
        let read = health(rig);
        let rows = read["processes"].as_array().unwrap();
        let row = rows.iter().find(|row| row["name"] == "window").unwrap();
        row["faults"].as_array().unwrap().clone()
    }

    /// A stack as Chromium writes one for a throw in a pane module at
    /// `module`, under `/plugin/mine/ui/`, React's frame below it.
    fn stack(module: &str) -> String {
        format!(
            "Error: no place\n    at Table (http://127.0.0.1:7790/plugin/mine/ui/{module})\n    at renderWithHooks (http://127.0.0.1:7790/app/frame/runtime/0/react.js:1:5021)"
        )
    }

    /// Decisions 1 and 16. A pane-only plugin reads `live`, its one row
    /// `window`. A stack naming another nonce, `../x.js` or no pane module is
    /// kept unplaced; one naming a version not seated is dropped; the 33rd
    /// kept drops the first; each kept frames `changed plugins/mine/health`.
    /// A throw in `ui/table.tsx`'s line 3, reported at its position in the
    /// bundle, lands at its source through its map; the plugin's message is
    /// kept cut.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_pane_fault_is_kept_at_its_source_or_unplaced_and_an_unseated_versions_dropped() {
        let rig = rig();
        let n = seated(&rig);
        let read = health(&rig);
        assert_eq!(read["state"], "live", "{read}");
        let names: Vec<&Value> = (read["processes"].as_array().unwrap().iter())
            .map(|row| &row["name"])
            .collect();
        assert_eq!(names, ["window"], "{read}");
        assert_eq!(read["processes"][0]["log_tail"], serde_json::json!([]));

        let nonce = super::nonce();
        let other: String = nonce
            .chars()
            .map(|c| if c == '0' { '1' } else { '0' })
            .collect();
        let react = "Error: bad prop\n    at renderWithHooks (http://127.0.0.1:7790/app/frame/runtime/0/react.js:1:5021)";
        for (k, at) in [
            stack(&format!("{other}/{n}/table.js:4:11")),
            stack(&format!("{nonce}/{n}/../x.js:1:1")),
            react.into(),
        ]
        .iter()
        .enumerate()
        {
            rig.installed
                .pane_fault("mine", &format!("unplaced {k}"), at)
                .unwrap();
            assert_eq!(rig.framed(), ["plugins/mine/health"], "{at}");
            let fault = window(&rig).pop().unwrap();
            assert_eq!(
                (
                    &fault["where"],
                    &fault["line"],
                    &fault["column"],
                    &fault["version"]
                ),
                (
                    &Value::Null,
                    &Value::Null,
                    &Value::Null,
                    &serde_json::json!(n)
                ),
                "{at}"
            );
        }
        let unseated = format!("{nonce}/{}/table.js:4:11", n + 1);
        rig.installed
            .pane_fault("mine", "gone", &stack(&unseated))
            .unwrap();
        assert!(rig.framed().is_empty(), "a dropped fault frames nothing");
        assert_eq!(window(&rig).len(), 3);
        for k in 0..30 {
            rig.installed
                .pane_fault("mine", &k.to_string(), "")
                .unwrap();
        }
        assert_eq!(rig.framed().len(), 30);
        let faults = window(&rig);
        assert_eq!(faults.len(), 32);
        assert_eq!(faults[0]["message"], "unplaced 1");
        assert_eq!(faults[31]["message"], "29");

        let code =
            std::fs::read_to_string(rig.state().join("plugins/mine/1/.pane/plugin.js")).unwrap();
        let (line, column) = (code.lines().enumerate())
            .find_map(|(i, text)| Some((i + 1, text.find("Error(\"no place\")")? + 1)))
            .expect("the throw bundled");
        let at = format!("{nonce}/{n}/plugin.js:{line}:{column}");
        let long = "x".repeat(300);
        rig.installed
            .pane_fault("mine", &long, &stack(&at))
            .unwrap();
        assert_eq!(rig.framed(), ["plugins/mine/health"]);
        let fault = window(&rig).pop().unwrap();
        assert_eq!(
            (
                &fault["kind"],
                &fault["where"],
                &fault["line"],
                &fault["column"],
                &fault["version"]
            ),
            (
                &serde_json::json!("throw"),
                &serde_json::json!("ui/table.tsx"),
                &serde_json::json!(3),
                &serde_json::json!(15),
                &serde_json::json!(n)
            ),
            "{fault} from {at}"
        );
        assert_eq!(fault["message"].as_str().unwrap().chars().count(), 200);
        let refused = rig.installed.pane_fault("nobody", "x", "").unwrap_err();
        assert_eq!(refused.status, 404);
    }
}
