//! The open docs are one indexed tree (`docs/README.md` links every page but the ADRs, and
//! `llms.txt` every page it links), every path and link in them resolves, every `TAJI_*` variable
//! `docs/reference/configuration.md` names is read by the code, each schema type
//! a plugin reference covers is named in it, each ADR is numbered and indexed,
//! each plugin has the page `docs/contribute/docs.md` describes, a vendor
//! plugin its architecture page too, and the agent's `commit` tool text names
//! every ungated `asks` route the wire serves it.
//!
//! An example directory (`docs/<section>/examples/<slug>/`) holds what `docs_capture.sh` wrote and
//! hashed: every output and picture is its capture, every `file=` fence its file's content, and
//! every page of a templated type follows that type's template (`docs/contribute/docs.md`).
//!
//! "Open" is every page but those `is_private` names.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const ROOT: &[&str] = &[
    "README.md",
    "CONTRIBUTING.md",
    "AGENTS.md",
    "CLAUDE.md",
    "SECURITY.md",
    "CODE_OF_CONDUCT.md",
    "LICENSING.md",
    "TRADEMARK.md",
    "CHANGELOG.md",
    "LICENSE-APACHE",
];

/// Plugin directories with no page: the examples and fixtures the author guide walks, and a shared library.
const NO_PAGE: &[&str] = &[
    "echo",
    "gexfeed",
    "hello",
    "keyed",
    "outsider",
    "probe",
    "pyecho",
    "pyfeed",
    "pyvendor",
    "robinhood-reads",
    "samplefeed",
];

/// Each plugin reference and the `$defs` it covers; `*Row` and `Frame*` are every def so named.
const SCHEMA_PAGES: &[(&str, &[&str])] = &[
    (
        "docs/plugins/manifest.md",
        &[
            "Manifest",
            "Process",
            "Link",
            "LinkField",
            "LinkStep",
            "SignIn",
            "Source",
            "SourceRead",
            "Product",
            "ProductRow",
            "Word",
            "Verb",
            "Node",
            "Field",
            "Indicator",
            "Ui",
            "UiItem",
            "UiPane",
            "UiLayer",
            "Mark",
        ],
    ),
    (
        "docs/plugins/protocol.md",
        &[
            "Hello",
            "HelloAnswer",
            "KernelMessage",
            "PluginMessage",
            "ReadAsk",
            "SubAsk",
            "Column",
            "*Row",
        ],
    ),
    ("docs/plugins/window.md", &["Frame*"]),
];

/// Where `TAJI_*` variables are read.
const ENV_ROOTS: &[&str] = &["engine", "window", "agent/src", "substrate", "plugins"];
const SOURCE_EXTENSIONS: &[&str] = &["rs", "ts", "tsx", "js", "mjs", "cjs", "sh", "py"];
const SKIPPED_DIRS: &[&str] = &["target", "node_modules", "dist", ".git"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn read(relative: &str) -> String {
    let path = root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// Every file under `dir` (relative to the root), as root-relative `/` paths.
/// A page's own plugin run under `taji plugin dev` or `check` writes its git-ignored `target/` beside its sources.
const DOCS_SKIPPED: &[&str] = &["target"];

fn walk(dir: &str, skipped: &[&str], out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root().join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{dir}/{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !skipped.contains(&name.as_str()) {
                walk(&path, skipped, out);
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

fn is_private(path: &str) -> bool {
    path.starts_with("docs/internal/") || path.starts_with("docs/specs/")
}

/// The open markdown files: those of `docs/`, the root, `plugins/*/README.md` and `plugins/*/ARCHITECTURE.md`.
fn open_pages() -> Vec<String> {
    let mut files = Vec::new();
    walk("docs", DOCS_SKIPPED, &mut files);
    for entry in std::fs::read_dir(root()).unwrap().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            files.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    for id in plugin_dirs() {
        files.push(format!("plugins/{id}/README.md"));
        files.push(architecture_page(&id));
    }
    let mut pages: Vec<String> = files
        .into_iter()
        .filter(|path| path.ends_with(".md") && !is_private(path) && root().join(path).is_file())
        .collect();
    pages.sort();
    pages
}

/// The directories of `plugins/`, `node_modules` aside.
fn plugin_dirs() -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(root().join("plugins"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|id| id != "node_modules")
        .collect();
    ids.sort();
    ids
}

/// The files a page links to by relative link, canonicalised; a target that is missing is `paths_resolve`'s to name.
fn linked_files(page: &str) -> BTreeSet<PathBuf> {
    let dir = Path::new(page).parent().unwrap_or(Path::new(""));
    relative_links(&outside_fences(&read(page)))
        .into_iter()
        .filter_map(|target| {
            let resolved = match target.strip_prefix('/') {
                Some(from_root) => root().join(from_root),
                None => root().join(dir).join(&target),
            };
            resolved.canonicalize().ok()
        })
        .collect()
}

fn is_adr(path: &str) -> bool {
    path.starts_with("docs/decisions/") && path != "docs/decisions/README.md"
}

#[test]
fn every_page_is_indexed() {
    let mut files = Vec::new();
    walk("docs", DOCS_SKIPPED, &mut files);
    files.sort();
    let docs_index = linked_files("docs/README.md");
    let decisions_index = linked_files("docs/decisions/README.md");
    let mut problems = Vec::new();
    for path in files.iter().filter(|path| !is_private(path)) {
        if example_file(path).is_some() {
            continue;
        }
        if !path.ends_with(".md") {
            problems.push(format!("{path}: not a Markdown file"));
            continue;
        }
        let generated = path.starts_with("docs/reference/coverage/")
            && path != "docs/reference/coverage/README.md";
        if path == "docs/README.md" || path == "docs/decisions/README.md" || generated {
            continue;
        }
        let (index, name) = if is_adr(path) {
            (&decisions_index, "docs/decisions/README.md")
        } else {
            (&docs_index, "docs/README.md")
        };
        let linked = root()
            .join(path)
            .canonicalize()
            .is_ok_and(|file| index.contains(&file));
        if !linked {
            problems.push(format!("{path}: not linked from {name}"));
        }
    }
    for path in ROOT.iter().filter(|path| !root().join(path).is_file()) {
        problems.push(format!("{path}: missing"));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `llms.txt` indexes every page `docs/README.md` does, so an agent reading it misses none.
#[test]
fn llms_txt_indexes_the_docs() {
    let indexed = linked_files("llms.txt");
    let missing: Vec<String> = linked_files("docs/README.md")
        .into_iter()
        .filter(|page| !indexed.contains(page))
        .map(|page| page.display().to_string())
        .collect();
    assert!(
        missing.is_empty(),
        "not in llms.txt:\n{}",
        missing.join("\n")
    );
}

#[test]
fn decisions() {
    let mut names: Vec<String> = std::fs::read_dir(root().join("docs/decisions"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "README.md")
        .collect();
    names.sort();
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for name in names {
        let path = format!("docs/decisions/{name}");
        let number = name
            .get(..4)
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()));
        let slug = name.get(5..).and_then(|rest| rest.strip_suffix(".md"));
        let named = name.as_bytes().get(4) == Some(&b'-')
            && slug.is_some_and(|slug| {
                !slug.is_empty()
                    && slug
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            });
        let Some(number) = number.filter(|_| named) else {
            problems.push(format!("{path}: name is not NNNN-<slug>.md"));
            continue;
        };
        if !seen.insert(number.to_string()) {
            problems.push(format!("{path}: number {number} is used twice"));
        }
        let text = read(&path);
        let h1 = outside_fences(&text)
            .lines()
            .find_map(|line| line.strip_prefix("# ").map(str::to_string));
        if !h1.is_some_and(|h1| h1.starts_with(number)) {
            problems.push(format!("{path}: H1 does not begin with {number}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The `##` headings a plugin page may carry, in the order it must keep (`Use` and `What you get` are alternatives).
const PLUGIN_HEADINGS: &[&str] = &[
    "Before you link",
    "Link",
    "What it needs",
    "What you get",
    "Use",
    "Reads",
    "Behaviour and limits",
    "Open",
    "Unlink",
    "If it fails",
    "References",
];

fn heading_rank(name: &str) -> usize {
    let name = if name == "Use" { "What you get" } else { name };
    PLUGIN_HEADINGS.iter().position(|h| *h == name).unwrap()
}

/// A link form is named when a code span of the page holds it as a whole word (`acme`, `taji-link acme`).
fn names_form(text: &str, form: &str) -> bool {
    code_spans(text)
        .iter()
        .any(|span| span.split_whitespace().any(|word| word == form))
}

#[test]
fn a_form_in_a_path_is_not_named() {
    let path_only = "[coverage](../../docs/reference/coverage/acme.md)";
    assert!(!names_form(path_only, "acme"));
    assert!(!names_form("`docs/reference/coverage/acme.md`", "acme"));
    assert!(names_form("Start `acme` from Connections.", "acme"));
    assert!(names_form("Run `taji-link acme`.", "acme"));
}

#[test]
fn plugin_pages() {
    let linked = linked_files("docs/plugins/README.md");
    let mut problems = Vec::new();
    for id in plugin_dirs() {
        let page = format!("plugins/{id}/README.md");
        let exists = root().join(&page).is_file();
        if NO_PAGE.contains(&id.as_str()) {
            if exists {
                problems.push(format!("{page}: {id} is a NO_PAGE directory"));
            }
            continue;
        }
        if !exists {
            problems.push(format!("{page}: missing"));
            continue;
        }
        let text = outside_fences(&read(&page));
        let manifest = manifest(&id);

        let h1 = text.lines().find_map(|line| line.strip_prefix("# "));
        match (h1, manifest.as_ref().and_then(|m| m.get("name")?.as_str())) {
            (None, _) => problems.push(format!("{page}: no H1")),
            (Some(h1), Some(name)) if h1 != name => {
                problems.push(format!(
                    "{page}: H1 `{h1}` is not the manifest name `{name}`"
                ));
            }
            _ => {}
        }

        let forms: Vec<&str> = manifest
            .iter()
            .filter_map(|m| m.get("link")?.as_array())
            .flatten()
            .filter_map(|link| link.get("form")?.as_str())
            .collect();
        let headings: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("## "))
            .map(str::trim)
            .collect();
        let coverage = format!("docs/reference/coverage/{id}.md");
        let has_coverage = root().join(&coverage).is_file();
        let links_to = |file: &str| {
            relative_links(&text)
                .iter()
                .any(|target| target.ends_with(file))
        };

        let mut required: Vec<&str> = Vec::new();
        if !forms.is_empty() {
            required.extend(["Before you link", "Link"]);
        }
        if has_coverage {
            required.extend(["What you get", "Behaviour and limits", "Open"]);
            if !links_to(&format!("reference/coverage/{id}.md")) {
                problems.push(format!("{page}: no link to {coverage}"));
            }
        } else {
            required.push("Use");
        }
        if manifest.is_none() {
            required.push("Reads");
            if !links_to("reference/coverage/panels.md") {
                problems.push(format!(
                    "{page}: no link to docs/reference/coverage/panels.md"
                ));
            }
        }
        for form in &forms {
            if !names_form(&text, form) {
                problems.push(format!("{page}: does not name the link form `{form}`"));
            }
        }
        for heading in headings.iter().filter(|h| !PLUGIN_HEADINGS.contains(h)) {
            problems.push(format!("{page}: unknown heading `## {heading}`"));
        }
        for name in &required {
            if !headings.contains(name) {
                problems.push(format!("{page}: no `## {name}`"));
            }
        }
        let ranks: Vec<usize> = headings
            .iter()
            .filter(|h| PLUGIN_HEADINGS.contains(h))
            .map(|h| heading_rank(h))
            .collect();
        if ranks.windows(2).any(|pair| pair[0] > pair[1]) {
            problems.push(format!(
                "{page}: headings out of order, expected {}",
                PLUGIN_HEADINGS.join(", ")
            ));
        }

        let canonical = root().join(&page).canonicalize().unwrap();
        if !linked.contains(&canonical) {
            problems.push(format!("{page}: not linked from docs/plugins/README.md"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `plugins/<id>/taji-plugin.toml`, where there is one.
fn manifest(id: &str) -> Option<toml::Table> {
    std::fs::read_to_string(root().join(format!("plugins/{id}/taji-plugin.toml")))
        .ok()
        .map(|text| text.parse().unwrap_or_else(|err| panic!("{id}: {err}")))
}

fn architecture_page(id: &str) -> String {
    format!("plugins/{id}/ARCHITECTURE.md")
}

/// The `##` headings an architecture page may carry, in the order it must keep.
const ARCHITECTURE_HEADINGS: &[&str] = &[
    "The vendor",
    "Code map",
    "How it plugs into Taji",
    "Why it is built this way",
    "Constraints and limits",
    "Examples",
    "Testing",
    "References",
];

/// Each vendor plugin (a manifest with `about` and a `[[sources]]` or `[[link]]`) has the
/// architecture page `docs/contribute/docs.md` describes.
#[test]
fn architecture_pages() {
    let mut problems = Vec::new();
    for id in plugin_dirs() {
        let Some(manifest) = manifest(&id) else {
            continue;
        };
        if !manifest.contains_key("about")
            || !(manifest.contains_key("sources") || manifest.contains_key("link"))
        {
            continue;
        }
        let page = architecture_page(&id);
        if !root().join(&page).is_file() {
            problems.push(format!("{page}: missing"));
            continue;
        }
        let text = outside_fences(&read(&page));
        let name = manifest.get("name").and_then(|n| n.as_str()).unwrap_or(&id);
        let want = format!("{name}: how it works");
        match text.lines().find_map(|line| line.strip_prefix("# ")) {
            Some(h1) if h1 == want => {}
            h1 => problems.push(format!("{page}: H1 {h1:?}, expected `# {want}`")),
        }
        let ranks: Vec<usize> = text
            .lines()
            .filter_map(|line| line.strip_prefix("## "))
            .map(str::trim)
            .filter_map(|heading| {
                let rank = ARCHITECTURE_HEADINGS.iter().position(|h| *h == heading);
                if rank.is_none() {
                    problems.push(format!("{page}: unknown heading `## {heading}`"));
                }
                rank
            })
            .collect();
        if ranks.windows(2).any(|pair| pair[0] >= pair[1]) {
            problems.push(format!(
                "{page}: headings repeated or out of order, expected {}",
                ARCHITECTURE_HEADINGS.join(", ")
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The text outside fenced code blocks.
fn outside_fences(text: &str) -> String {
    let mut fenced = false;
    let mut out = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The text of each `` `code span` `` on one line.
fn code_spans(text: &str) -> Vec<&str> {
    text.lines()
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .collect()
}

/// A code span that names a repo path: no spaces or placeholders, a first
/// component that is a top-level entry of the repo, and a file extension or a
/// trailing `/` (a bare `plugins/enable` is as likely a route as a directory).
fn repo_path(span: &str, top: &BTreeSet<String>) -> Option<String> {
    if span.contains(|c: char| c.is_whitespace() || "<>*{}$|=,;()".contains(c))
        || span.contains("...")
    {
        return None;
    }
    let span = span.split('#').next().unwrap();
    let span = match span.rsplit_once(':') {
        Some((path, line)) if line.chars().all(|c| c.is_ascii_digit() || c == '-') => path,
        _ => span,
    };
    let (first, rest) = span.split_once('/')?;
    let last = span.rsplit('/').next().unwrap();
    let named = span.ends_with('/') || last.contains('.');
    (top.contains(first) && !rest.is_empty() && named)
        .then(|| span.trim_end_matches('/').to_string())
}

/// The targets of `[text](target)` links that stay in the repo; link syntax inside a code span is
/// code, not a link.
fn relative_links(text: &str) -> Vec<String> {
    let text: String = text
        .lines()
        .flat_map(|line| line.split('`').step_by(2).chain(["\n"]))
        .collect();
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("](") {
        rest = &rest[at + 2..];
        let end = rest.find(')').unwrap_or(rest.len());
        let target = rest[..end].split_whitespace().next().unwrap_or("");
        let target = target.split('#').next().unwrap();
        let external = target.contains("://") || target.starts_with("mailto:");
        if !target.is_empty() && !external {
            out.push(target.to_string());
        }
    }
    out
}

#[test]
fn a_link_in_a_code_span_is_not_a_link() {
    assert!(relative_links("write `[Label](path.md)` for a link").is_empty());
    assert_eq!(
        relative_links("`a` [Label](path.md) `[x](y.md)`"),
        ["path.md"]
    );
}

#[test]
fn paths_resolve() {
    // A top-level symlink is a local mount (the gitignored `data/`), and `target/` cargo's output
    // wherever `CARGO_TARGET_DIR` points: neither is part of the tree.
    let top: BTreeSet<String> = std::fs::read_dir(root())
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_symlink()))
        .filter(|entry| entry.file_name() != "target")
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let mut broken = Vec::new();
    // A changelog names what existed at each release, not what the tree holds now.
    for page in open_pages()
        .into_iter()
        .filter(|page| page != "CHANGELOG.md")
        .chain(["llms.txt".to_string()])
    {
        let text = outside_fences(&read(&page));
        let dir = Path::new(&page).parent().unwrap_or(Path::new(""));
        for span in code_spans(&text) {
            if let Some(path) = repo_path(span, &top)
                && !root().join(&path).exists()
            {
                broken.push(format!("{page}: `{span}`"));
            }
        }
        for target in relative_links(&text) {
            let resolved = match target.strip_prefix('/') {
                Some(from_root) => root().join(from_root),
                None => root().join(dir).join(&target),
            };
            if !resolved.exists() {
                broken.push(format!("{page}: link ({target})"));
            }
        }
    }
    assert!(
        broken.is_empty(),
        "paths that do not resolve:\n{}",
        broken.join("\n")
    );
}

/// Every `TAJI_*` name in `text`.
fn taji_vars(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("TAJI_") {
        let before_ok = !rest[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let tail = &rest[at..];
        let len = tail
            .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            .unwrap_or(tail.len());
        if before_ok {
            found.insert(tail[..len].to_string());
        }
        rest = &tail[len.max(1)..];
    }
    found
}

/// `TAJI_*` names the shipped code mentions that configuration.md leaves out: test hooks, benches, the
/// packaging and what one Taji process hands the next. A name here that no shipped file mentions fails.
const NOT_CONFIGURATION: &[&str] = &[
    "TAJI_APPS_DIR",
    "TAJI_BENCH_BARS",
    "TAJI_CHART_STDERR_PROBE",
    "TAJI_CHAT",
    "TAJI_EXIT_TRACE_INDUCE",
    "TAJI_EXIT_TRACE_LOG",
    "TAJI_HELD_STORE",
    "TAJI_LAUNCH_CANARY",
    "TAJI_LINK_PROFILE",
    "TAJI_LIVE_A",
    "TAJI_LIVE_B",
    "TAJI_LIVE_C",
    "TAJI_LIVE_ENV",
    "TAJI_LIVE_SIGNIN",
    "TAJI_PRESERVE_ORDERS",
    "TAJI_RATE_LIMITED",
    "TAJI_SPAWNED",
    "TAJI_STAGE_OS",
    "TAJI_STORE_CRASH_READ",
    "TAJI_STORE_CRASH_ROOT",
    "TAJI_STORE_DUMP_STEP",
    "TAJI_TICKS",
    "TAJI_TICKS_ALL",
    "TAJI_UPDATE_URL",
    "TAJI_VERSION",
];

/// A file of tests or of a gate or walk: not shipped code.
fn is_test_path(path: &str) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.split('.').next().unwrap_or(name);
    dir.split('/')
        .any(|part| matches!(part, "tests" | "scripts" | "agentic_tests"))
        || name.contains(".test.")
        || stem.ends_with("test")
        || stem.ends_with("tests")
}

/// `TAJI_*` names mentioned by the source files under `ENV_ROOTS` that pass `keep`.
fn vars_in_source(keep: impl Fn(&str) -> bool) -> BTreeSet<String> {
    let mut files = Vec::new();
    for dir in ENV_ROOTS {
        walk(dir, SKIPPED_DIRS, &mut files);
    }
    files
        .iter()
        .filter(|path| {
            Path::new(path)
                .extension()
                .is_some_and(|ext| SOURCE_EXTENSIONS.iter().any(|source| ext == *source))
        })
        .filter(|path| keep(path))
        .filter_map(|path| std::fs::read(root().join(path)).ok())
        .flat_map(|bytes| taji_vars(&String::from_utf8_lossy(&bytes)))
        .collect()
}

#[test]
fn env_vars_documented() {
    let read_by_code = vars_in_source(|_| true);
    let documented = taji_vars(&read("docs/reference/configuration.md"));
    // A name ending `_` is a family (`TAJI_PLUGIN_*`): some variable starts with it.
    let unread: Vec<&String> = documented
        .iter()
        .filter(|var| {
            if var.ends_with('_') {
                !read_by_code
                    .iter()
                    .any(|read| read.starts_with(var.as_str()))
            } else {
                !read_by_code.contains(*var)
            }
        })
        .collect();
    assert!(
        unread.is_empty(),
        "docs/reference/configuration.md names variables no code reads: {unread:?}"
    );

    let shipped = vars_in_source(|path| !is_test_path(path));
    let undocumented: Vec<&String> = shipped
        .iter()
        .filter(|var| {
            !documented.contains(*var)
                && !NOT_CONFIGURATION.contains(&var.as_str())
                && !var.ends_with('_')
        })
        .collect();
    assert!(
        undocumented.is_empty(),
        "shipped code reads variables docs/reference/configuration.md does not document (add each there, or to NOT_CONFIGURATION): {undocumented:?}"
    );
    let stale: Vec<&&str> = NOT_CONFIGURATION
        .iter()
        .filter(|var| !shipped.contains(**var) || documented.contains(**var))
        .collect();
    assert!(
        stale.is_empty(),
        "NOT_CONFIGURATION names variables no shipped file mentions, or that configuration.md documents: {stale:?}"
    );
}

/// Each fenced block `page` marks `<!-- scaffold: NAME -->` is the scaffold template `NAME`
/// (under `engine/crates/taji/src/plugin/scaffold/`) with `{{id}}` and `{{crate}}` as `toy`, so a changed
/// starter fails here until the guide follows.
fn guide_shows_the_scaffold(page: &str) {
    let text = read(page);
    let mut lines = text.lines();
    let (mut marked, mut problems) = (0, Vec::new());
    while let Some(line) = lines.next() {
        let Some(name) = line
            .strip_prefix("<!-- scaffold: ")
            .and_then(|rest| rest.strip_suffix(" -->"))
        else {
            continue;
        };
        marked += 1;
        if !lines.next().is_some_and(|fence| fence.starts_with("```")) {
            problems.push(format!(
                "{name}: the marker is not followed by a code block"
            ));
            continue;
        }
        let block: Vec<&str> = lines
            .by_ref()
            .take_while(|l| !l.starts_with("```"))
            .collect();
        let template = read(&format!("engine/crates/taji/src/plugin/scaffold/{name}"))
            .replace("{{id}}", "toy")
            .replace("{{crate}}", "toy");
        let want: Vec<&str> = template.lines().collect();
        if let Some(at) = (0..block.len().max(want.len())).find(|&i| block.get(i) != want.get(i)) {
            problems.push(format!(
                "{name}: line {} of the guide's block is {:?}, the template's {:?}",
                at + 1,
                block.get(at),
                want.get(at)
            ));
        }
    }
    assert!(marked > 0, "{page} marks no scaffold block");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn feature_guide_shows_the_scaffold() {
    guide_shows_the_scaffold("docs/plugins/feature.md");
}

/// `pane.md` marks the pane scaffold's manifest and `plugin.tsx`: it teaches `Chart` by the scaffold's output.
#[test]
fn pane_guide_shows_the_scaffold() {
    guide_shows_the_scaffold("docs/plugins/pane.md");
}

#[test]
fn schema_defs_documented() {
    let schema: serde_json::Value = serde_json::from_str(&read("schema/taji.json")).unwrap();
    let defs: Vec<String> = schema["$defs"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let mut problems = Vec::new();
    for (page, names) in SCHEMA_PAGES {
        let text = read(page);
        for name in *names {
            let matching: Vec<&str> = match (name.strip_prefix('*'), name.strip_suffix('*')) {
                (Some(suffix), _) => defs
                    .iter()
                    .map(String::as_str)
                    .filter(|d| d.ends_with(suffix))
                    .collect(),
                (_, Some(prefix)) => defs
                    .iter()
                    .map(String::as_str)
                    .filter(|d| d.starts_with(prefix))
                    .collect(),
                _ => defs
                    .iter()
                    .map(String::as_str)
                    .filter(|d| d == name)
                    .collect(),
            };
            if matching.is_empty() {
                problems.push(format!(
                    "{page}: `{name}` is no `$defs` name in schema/taji.json"
                ));
            }
            for def in matching {
                if !names_word(&text, def) {
                    problems.push(format!("{page}: does not name `{def}`"));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "schema types not documented:\n{}",
        problems.join("\n")
    );
}

/// A page's `use taji_plugin::<module>::{..}` imports are public items of that module, so a
/// tutorial's crate builds.
#[test]
fn tutorial_imports_are_public() {
    let mut problems = Vec::new();
    for page in open_pages()
        .iter()
        .filter(|p| p.starts_with("docs/plugins/"))
    {
        for line in read(page).lines() {
            let Some(rest) = line.trim().strip_prefix("use taji_plugin::") else {
                continue;
            };
            let Some((module, names)) = rest.trim_end_matches(';').split_once("::") else {
                continue;
            };
            let src = format!("engine/crates/taji-plugin/src/{module}.rs");
            if !root().join(&src).exists() {
                continue;
            }
            let source = read(&src);
            for name in names.trim_matches(|c| c == '{' || c == '}').split(',') {
                let name = name.trim();
                let public = ["struct", "enum", "trait", "fn", "type", "const", "use"]
                    .iter()
                    .any(|kw| source.contains(&format!("pub {kw} {name}")));
                if !name.is_empty() && !public {
                    problems.push(format!("{page}: `{module}::{name}` is not pub in {src}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `word` appears in `text` not inside a longer identifier.
fn names_word(text: &str, word: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word)
        .any(|(at, _)| !text[..at].ends_with(ident) && !text[at + word.len()..].starts_with(ident))
}

/// Each phrase of the `commit` tool's description in `agent/src/mcp/catalog.ts` and the ungated
/// `asks` routes it names.
const COMMIT_NAMES: &[(&str, &[&str])] = &[
    ("`/fetch`", &["/fetch"]),
    ("`data/dump`", &["/verb/data/dump"]),
    ("deleting a desk", &["/verb/desk/{id}/delete"]),
    (
        "removing, closing or changing the kind of a pane",
        &[
            "/verb/desk/{id}/layout/close_pane",
            "/verb/desk/{id}/layout/remove_pane",
            "/verb/desk/{id}/layout/set_kind",
        ],
    ),
    (
        "removing a layout, series, watch, watchlist row or list, symbol note or sound",
        &[
            "/verb/desk/{id}/layouts/remove",
            "/verb/desk/{id}/series/remove",
            "/verb/desk/{id}/watches/remove",
            "/verb/desk/{id}/watchlist/remove",
            "/verb/desk/{id}/watchlist/delete",
            "/verb/desk/{id}/symbol_notes/remove",
            "/verb/ui/sounds/remove",
        ],
    ),
    (
        "clearing a watchlist, its flags or a watch log",
        &[
            "/verb/desk/{id}/watchlist/clear",
            "/verb/desk/{id}/watchlist/unflag_all",
            "/verb/desk/{id}/watches/clear_log",
        ],
    ),
    ("`report/send`", &["/verb/report/send"]),
    ("`ui/quit`", &["/verb/ui/quit"]),
    (
        "linking or unlinking a venue, data source or channel",
        &["/verb/channels/unlink"],
    ),
    ("unlinking voice", &["/verb/voice/unlink"]),
    (
        "`remote/{stop,unlink,forget,sign_out}`",
        &[
            "/verb/remote/stop",
            "/verb/remote/unlink",
            "/verb/remote/forget",
            "/verb/remote/sign_out",
        ],
    ),
];

/// The `commit` tool's description as the model reads it: its string literals joined.
fn commit_description() -> String {
    let source = read("agent/src/mcp/catalog.ts");
    let from = source
        .find("writer(\n      \"commit\",")
        .expect("catalog.ts has no `commit` tool");
    let tail = &source[from..];
    let to = tail
        .find("destructiveHint")
        .expect("`commit` has no annotations");
    tail[..to]
        .lines()
        .skip(2)
        .filter_map(|line| line.trim().strip_prefix('"'))
        .map(|line| line.trim_end_matches(['+', ',', ' ']).trim_end_matches('"'))
        .collect()
}

#[test]
fn commit_names_every_ungated_asks_route() {
    let wire: serde_json::Value = serde_json::from_str(&read("schema/wire.json")).unwrap();
    let served: BTreeSet<&str> = wire["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, path)| {
            let x = &path["post"]["x-taji"];
            x["effect"] == "asks"
                && x["gate"] == "none"
                && x["scopes"]
                    .as_array()
                    .is_some_and(|s| s.iter().any(|s| s == "agent"))
        })
        .map(|(route, _)| route.as_str())
        .collect();
    let named: BTreeSet<&str> = COMMIT_NAMES
        .iter()
        .flat_map(|(_, routes)| routes.iter().copied())
        .collect();
    assert_eq!(
        served, named,
        "COMMIT_NAMES and schema/wire.json's ungated agent `asks` routes differ"
    );
    let description = commit_description();
    let missing: Vec<&str> = COMMIT_NAMES
        .iter()
        .map(|(phrase, _)| *phrase)
        .filter(|phrase| !description.contains(phrase))
        .collect();
    assert!(
        missing.is_empty(),
        "the `commit` description in catalog.ts lacks: {missing:?}"
    );
}

#[test]
fn security_names_every_adapter() {
    let source = read("engine/crates/taji/src/agent.rs");
    let table = source
        .split("pub const ADAPTERS")
        .nth(1)
        .expect("no ADAPTERS");
    let names: Vec<&str> = table
        .split("\n];")
        .next()
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("        name: \""))
        .map(|name| name.split('"').next().unwrap())
        .collect();
    assert_eq!(names.len(), 6, "ADAPTERS' names: {names:?}");
    let page = read("docs/architecture/security.md");
    let bullet = page
        .lines()
        .find(|line| line.starts_with("- **Adapters**"))
        .expect("security.md has no Adapters limit");
    let missing: Vec<&str> = names
        .into_iter()
        .filter(|name| !bullet.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "security.md's Adapters limit lacks {missing:?}"
    );
}

/// A bare `claude mcp add` registers Taji for one directory, where `taji-register remove` cannot
/// find it; the guide also names a chat's start in Auto and the registrar for other clients.
#[test]
fn agent_guide_commands_register_for_the_user() {
    let guide = read("docs/guide/agent.md");
    for file in [
        "docs/guide/agent.md",
        "agent/skills/taji/SKILL.md",
        "agent/src/mcp/stdio.ts",
    ] {
        for line in read(file).lines().filter(|l| l.contains("claude mcp add")) {
            assert!(
                line.contains("claude mcp add -s user taji"),
                "{file}: `claude mcp add` without `-s user`: {line}"
            );
        }
    }
    for needle in [
        "Auto",
        "taji-register list",
        "taji-register mcp",
        "taji.exe",
    ] {
        assert!(
            guide.contains(needle),
            "docs/guide/agent.md lacks `{needle}`"
        );
    }
}

/// What the policy files promise a reporter, a researcher and a member: each sentence a launch-week
/// reader looks for, so a rewrite that drops one fails here.
#[test]
fn policy_files_make_their_promises() {
    let promises = [
        ("SECURITY.md", "acknowledgement within 48 hours"),
        ("SECURITY.md", "legal action"),
        ("SECURITY.md", "No third-party review"),
        ("CODE_OF_CONDUCT.md", "its Discord"),
        ("CODE_OF_CONDUCT.md", "can be questioned"),
        ("CONTRIBUTING.md", "## Maintainers"),
        (
            "CONTRIBUTING.md",
            "licensed under Apache-2.0, as its section 5 provides",
        ),
        ("CONTRIBUTING.md", "A vendor that objects to a plugin"),
    ];
    let missing: Vec<String> = promises
        .iter()
        .filter(|(file, text)| !read(file).contains(text))
        .map(|(file, text)| format!("{file} lacks {text:?}"))
        .collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

/// An example directory's file as `(section, slug, path inside the directory)`.
fn example_file(path: &str) -> Option<(&str, &str, &str)> {
    let mut parts = path.splitn(5, '/');
    let (docs, section, examples) = (parts.next()?, parts.next()?, parts.next()?);
    let (slug, rest) = (parts.next()?, parts.next()?);
    (docs == "docs" && examples == "examples" && !rest.is_empty()).then_some((section, slug, rest))
}

/// The hand-written inputs of an example, as `docs_capture.sh` tells them from its outputs: `read` holds
/// the paths its `calls.json` inlines with `{"$file": path}`, whatever their names, and every file under
/// a directory of the example its `plugins` or `dev` names (the page's own plugin).
fn is_source(name: &str, read: &BTreeSet<String>) -> bool {
    read.contains(name)
        || read
            .iter()
            .any(|dir| dir.ends_with('/') && name.starts_with(dir.as_str()))
        || name.ends_with(".ts")
        || matches!(
            name,
            "calls.json" | "setup.sh" | "rows.jq" | "plugins" | "dev"
        )
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A source `capture.json` names by a path relative to the example directory `dir` (a `{"$file": path}` of
/// `calls.json`, `../first-indicator/pulse.ts`) joins `files` by its hash as it is now; a missing one stays out.
fn add_files_read(dir: &str, record: &str, files: &mut BTreeMap<String, String>) {
    let Ok(record) = serde_json::from_str::<serde_json::Value>(record) else {
        return;
    };
    for key in record["sources"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
    {
        if !files.contains_key(key)
            && let Ok(bytes) = std::fs::read(root().join(join_normalized(dir, key)))
        {
            files.insert(key.clone(), sha256(&bytes));
        }
    }
}

/// Each directory inside the example `dir` that its `plugins` or `dev` names, relative to `dir` with a
/// trailing `/`: the page's own plugin, every file of which is a source.
fn owned_plugins(dir: &str) -> Vec<String> {
    let prefix = format!("{dir}/");
    ["plugins", "dev"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(root().join(format!("{dir}/{f}"))).ok())
        .flat_map(|text| {
            text.lines()
                .filter_map(|line| {
                    line.trim()
                        .strip_prefix(&prefix)
                        .map(|d| format!("{}/", d.trim_end_matches('/')))
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Every `{"$file": path}` path in `calls`, a `calls.json`'s text.
fn files_read(calls: &str) -> BTreeSet<String> {
    fn walk(value: &serde_json::Value, read: &mut BTreeSet<String>) {
        match value {
            serde_json::Value::Object(map) => {
                if let (1, Some(serde_json::Value::String(path))) = (map.len(), map.get("$file")) {
                    read.insert(path.clone());
                }
                map.values().for_each(|v| walk(v, read));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, read)),
            _ => {}
        }
    }
    let mut read = BTreeSet::new();
    if let Ok(calls) = serde_json::from_str(calls) {
        walk(&calls, &mut read);
    }
    read
}

/// What `capture.json` gets wrong about the example's `files` (name to SHA-256, `capture.json` aside),
/// `calls` its `calls.json`'s text, empty without one.
fn capture_problems(
    files: &BTreeMap<String, String>,
    record: &str,
    calls: &str,
    owned: &[String],
) -> Vec<String> {
    let Ok(record) = serde_json::from_str::<serde_json::Value>(record) else {
        return vec!["capture.json is not JSON".to_string()];
    };
    let mut problems = Vec::new();
    for key in ["date", "commit", "ran"] {
        if !record[key].as_str().is_some_and(|text| !text.is_empty()) {
            problems.push(format!("capture.json: `{key}` is not a non-empty string"));
        }
    }
    if let Some(date) = record["date"].as_str()
        && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err()
    {
        problems.push(format!("capture.json: date `{date}` is not YYYY-MM-DD"));
    }
    let (Some(sources), Some(outputs)) =
        (record["sources"].as_object(), record["outputs"].as_object())
    else {
        problems.push("capture.json: `sources` and `outputs` are not objects".to_string());
        return problems;
    };
    for (kind, listed) in [("source", sources), ("output", outputs)] {
        for (name, hash) in listed {
            match files.get(name) {
                None => problems.push(format!("{name}: capture.json names this {kind}, the file is gone")),
                Some(actual) if hash.as_str() != Some(actual) => problems.push(format!(
                    "{name}: its SHA-256 is not the one capture.json records for this {kind}; run make docs-capture"
                )),
                Some(_) => {}
            }
        }
    }
    let mut read = files_read(calls);
    read.extend(owned.iter().cloned());
    for name in sources.keys().filter(|name| !is_source(name, &read)) {
        problems.push(format!(
            "{name}: listed as a source, but a source is a .ts, calls.json, setup.sh, rows.jq, plugins, dev, a $file of calls.json or a file of the example's own plugin"
        ));
    }
    for name in files.keys() {
        if !sources.contains_key(name) && !outputs.contains_key(name) {
            problems.push(format!(
                "{name}: not a source or an output capture.json names"
            ));
        }
    }
    problems
}

/// A fenced code block: its info string, its lines, each ended by a newline, and whether the line before it is a
/// `<!-- scaffold: NAME -->` marker.
struct Fence {
    info: String,
    body: String,
    scaffold: bool,
}

impl Fence {
    /// The first word of the info string.
    fn language(&self) -> &str {
        self.info.split_whitespace().next().unwrap_or("")
    }

    /// The `file="..."` attribute's value.
    fn file(&self) -> Option<&str> {
        let at = self.info.find("file=\"")?;
        let before_ok = at == 0 || self.info[..at].ends_with(char::is_whitespace);
        let rest = &self.info[at + 6..];
        before_ok.then(|| rest.split('"').next()).flatten()
    }
}

/// The fenced blocks of `text`, a closing fence being as long as its opening one.
fn fences(text: &str) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut open: Option<(usize, Fence)> = None;
    let mut before = "";
    for line in text.lines() {
        let ticks = line.trim_start().chars().take_while(|c| *c == '`').count();
        match open.take() {
            Some((len, fence)) if ticks >= len && line.trim_start()[ticks..].trim().is_empty() => {
                out.push(fence);
            }
            Some((len, mut fence)) => {
                fence.body.push_str(line);
                fence.body.push('\n');
                open = Some((len, fence));
            }
            None if ticks >= 3 => {
                let info = line.trim_start()[ticks..].trim().to_string();
                open = Some((
                    ticks,
                    Fence {
                        info,
                        body: String::new(),
                        scaffold: before.starts_with("<!-- scaffold: "),
                    },
                ));
            }
            None => {}
        }
        before = line;
    }
    out
}

/// A fence equals its file as the harness writes it: the file's lines, the last one ended.
fn fence_matches(fence: &Fence, file: &str) -> bool {
    fence.body.trim_end_matches('\n') == file.trim_end_matches('\n')
}

/// `target` read from the directory `dir`, as a root-relative path.
fn join_normalized(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => dir.split('/').filter(|part| !part.is_empty()).collect(),
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The targets of `![alt](target)` images outside fences.
fn image_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in outside_fences(text).lines() {
        for (at, _) in line.match_indices("![") {
            let Some(close) = line[at..].find("](") else {
                continue;
            };
            let rest = &line[at + close + 2..];
            let target = rest[..rest.find(')').unwrap_or(rest.len())]
                .split_whitespace()
                .next()
                .unwrap_or("");
            out.push(target.to_string());
        }
    }
    out
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// What a page's capture captions get wrong against `dates`, those of the examples it links: a `Captured <date>`
/// (any case) names one of them, and a caption line (`*Captured ...*`) has a date after `Captured`.
fn caption_problems(text: &str, dates: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for line in outside_fences(text).lines() {
        let lower = line.to_ascii_lowercase();
        let mut dated = false;
        for (at, _) in lower.match_indices("captured ") {
            let Some(word) = line.get(at + 9..).and_then(|rest| rest.get(..10)) else {
                continue;
            };
            if chrono::NaiveDate::parse_from_str(word, "%Y-%m-%d").is_ok() {
                dated = true;
                if !dates.iter().any(|date| date == word) {
                    problems.push(format!(
                        "`Captured {word}` is not the date of an example the page links ({dates:?})"
                    ));
                }
            }
        }
        if lower.trim_start().starts_with("*captured ") && !dated {
            problems.push(format!(
                "the caption `{}` does not read `*Captured YYYY-MM-DD ...*`",
                line.trim()
            ));
        }
    }
    problems
}

/// Every example directory has a `capture.json` its files match, every `file=` fence of an open
/// page is its file, every image is an example's `shot.png`, and a page uses each example.
#[test]
fn examples_are_captured() {
    let mut files = Vec::new();
    walk("docs", DOCS_SKIPPED, &mut files);
    files.sort();
    let mut examples: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for path in files.iter().filter(|path| !is_private(path)) {
        if let Some((_, _, inside)) = example_file(path) {
            let dir = path[..path.len() - inside.len() - 1].to_string();
            let hash = sha256(&std::fs::read(root().join(path)).unwrap());
            examples
                .entry(dir)
                .or_default()
                .insert(inside.to_string(), hash);
        }
    }
    let mut problems = Vec::new();
    let mut dates: BTreeMap<String, String> = BTreeMap::new();
    for (dir, mut hashes) in examples {
        let Some(_) = hashes.remove("capture.json") else {
            problems.push(format!("{dir}: no capture.json; run make docs-capture"));
            continue;
        };
        let record = read(&format!("{dir}/capture.json"));
        if let Some(date) = serde_json::from_str::<serde_json::Value>(&record)
            .ok()
            .and_then(|r| r["date"].as_str().map(str::to_string))
        {
            dates.insert(dir.clone(), date);
        }
        add_files_read(&dir, &record, &mut hashes);
        let calls =
            std::fs::read_to_string(root().join(format!("{dir}/calls.json"))).unwrap_or_default();
        for problem in capture_problems(&hashes, &record, &calls, &owned_plugins(&dir)) {
            problems.push(format!("{dir}: {problem}"));
        }
        let slug = dir.rsplit('/').next().unwrap();
        let section = parent(parent(&dir));
        let used = files.iter().any(|page| {
            page.ends_with(".md")
                && parent(page) == section
                && read(page).contains(&format!("examples/{slug}/"))
        });
        if !used {
            problems.push(format!("{dir}: no page of {section}/ uses it"));
        }
    }
    for page in open_pages()
        .iter()
        .filter(|page| page.starts_with("docs/") && example_file(page).is_none())
    {
        let text = read(page);
        let linked: Vec<String> = dates
            .iter()
            .filter(|(dir, _)| {
                let slug = dir.rsplit('/').next().unwrap();
                parent(parent(dir)) == parent(page) && text.contains(&format!("examples/{slug}/"))
            })
            .map(|(_, date)| date.clone())
            .collect();
        for problem in caption_problems(&text, &linked) {
            problems.push(format!("{page}: {problem}"));
        }
        for fence in fences(&text) {
            let Some(file) = fence.file() else { continue };
            let path = join_normalized(parent(page), file);
            if example_file(&path).is_none() {
                problems.push(format!(
                    "{page}: file=\"{file}\" is not in an example directory"
                ));
            } else if !root().join(&path).is_file() {
                problems.push(format!("{page}: file=\"{file}\" does not exist"));
            } else if !fence_matches(&fence, &read(&path)) {
                problems.push(format!(
                    "{page}: the fence for {file} differs from the file; run make docs-capture"
                ));
            }
        }
        for target in image_targets(&text) {
            let shot = example_file(&join_normalized(parent(page), &target))
                .is_some_and(|(_, _, inside)| inside == "shot.png");
            if !shot {
                problems.push(format!(
                    "{page}: image ({target}) is not an example's shot.png"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Each templated page or directory (its Markdown but `README.md`) and its type
/// (`docs/contribute/docs.md`). It only grows.
const TEMPLATED: &[(&str, &str)] = &[
    ("docs/guide/what-is-taji.md", "explanation"),
    ("docs/guide/agent.md", "how-to"),
    ("docs/guide/first-session.md", "tutorial"),
    ("docs/guide/fit-your-workflow.md", "tutorial"),
    ("docs/indicators/first-indicator.md", "tutorial"),
    ("docs/indicators/README.md", "explanation"),
    ("docs/indicators/outputs.md", "explanation"),
    ("docs/indicators/inputs.md", "explanation"),
    ("docs/indicators/sdk.md", "explanation"),
    ("docs/indicators/execution.md", "explanation"),
    ("docs/plugins/README.md", "explanation"),
    ("docs/plugins/first-plugin.md", "tutorial"),
    ("docs/plugins/source.md", "how-to"),
    ("docs/plugins/pane.md", "how-to"),
    ("docs/plugins/feature.md", "how-to"),
    ("docs/plugins/layer.md", "how-to"),
    ("docs/plugins/publish.md", "how-to"),
    ("docs/plugins/channel.md", "how-to"),
    ("docs/architecture/overview.md", "explanation"),
    ("docs/guide/desks.md", "how-to"),
    ("docs/guide/app.md", "how-to"),
    ("docs/guide/alerts.md", "how-to"),
    ("docs/guide/install.md", "how-to"),
    ("docs/plugins/provider.md", "how-to"),
    ("docs/architecture/data.md", "explanation"),
    ("docs/architecture/security.md", "explanation"),
    ("docs/architecture/plugins.md", "explanation"),
    ("docs/architecture/orders.md", "explanation"),
    ("docs/guide/trading.md", "how-to"),
    ("docs/guide/market-data.md", "how-to"),
    ("docs/reference/configuration.md", "reference"),
    ("docs/contribute/ci.md", "explanation"),
    ("docs/contribute/testing.md", "reference"),
    ("docs/reference/compatibility.md", "reference"),
    ("docs/contribute/ui.md", "reference"),
    ("docs/reference/wire.md", "reference"),
    ("docs/reference/glossary.md", "reference"),
    ("docs/plugins/manifest.md", "reference"),
    ("docs/plugins/protocol.md", "reference"),
    ("docs/plugins/window.md", "reference"),
    ("docs/indicators/pine.md", "comparison"),
    ("docs/guide/tradingview.md", "comparison"),
    ("docs/cookbook/", "recipe"),
    ("docs/ai/README.md", "explanation"),
    ("docs/ai/docs-for-agents.md", "how-to"),
    ("docs/ai/voice.md", "how-to"),
    ("docs/ai/phone.md", "how-to"),
];

/// Headings an explanation page no longer carries.
const OLD_SCHEME_HEADINGS: &[&str] = &["The model", "The boundaries"];

/// The `##` headings outside fences.
fn h2s(text: &str) -> Vec<String> {
    outside_fences(text)
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .map(|heading| heading.trim().to_string())
        .collect()
}

/// A Markdown table: a row followed by a delimiter row.
fn has_table(text: &str) -> bool {
    let body = outside_fences(text);
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    lines.windows(2).any(|pair| {
        pair[0].starts_with('|')
            && pair[1].starts_with('|')
            && pair[1].contains('-')
            && pair[1].chars().all(|c| "|-: ".contains(c))
    })
}

/// What `page` (of type `kind`) lacks of its template.
fn template_problems(kind: &str, page: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let headings = h2s(text);
    let last = headings.last().map(String::as_str);
    let fences = fences(text);
    let ends_with = |want: &str| last == Some(want);
    let mut require = |ok: bool, what: &str| {
        if !ok {
            problems.push(what.to_string());
        }
    };
    let steps = |headings: &[String]| -> Vec<usize> {
        headings
            .iter()
            .filter_map(|h| h.split_once(". ")?.0.parse().ok())
            .collect()
    };
    // A command, a diagram or a diff is written by hand; any other fence shows an example's file.
    let exempt = |f: &&Fence| {
        matches!(
            f.language(),
            "sh" | "bash" | "shell" | "powershell" | "mermaid" | "diff"
        )
    };
    // A scaffold block is held to its template by `guide_shows_the_scaffold`.
    let hand_written = |fences: &[Fence]| -> Vec<String> {
        fences
            .iter()
            .filter(|f| !exempt(f) && !f.scaffold && f.file().is_none())
            .map(|f| format!("a `{}` fence has no file=\"examples/...\"", f.language()))
            .collect()
    };
    match kind {
        "tutorial" => {
            let numbers = steps(&headings);
            require(
                !numbers.is_empty() && numbers.iter().copied().eq(1..=numbers.len()),
                "its numbered `## N. ` steps are not 1, 2, 3, ...",
            );
            require(ends_with("Next"), "does not end with `## Next`");
        }
        "how-to" => require(ends_with("Next"), "does not end with `## Next`"),
        "recipe" => {
            let stem = page.rsplit('/').next().unwrap().trim_end_matches(".md");
            let own = format!("examples/{stem}/");
            require(
                fences
                    .iter()
                    .find(|f| !exempt(f))
                    .and_then(Fence::file)
                    .is_some_and(|f| f.starts_with(&own)),
                &format!("its first fence not a command, diagram or diff is not file=\"{own}...\""),
            );
            require(
                text.contains(&format!("]({own}shot.png)"))
                    || fences.iter().any(|f| {
                        f.file()
                            .is_some_and(|f| f.starts_with(&own) && f.ends_with(".json"))
                    }),
                &format!("shows neither {own}shot.png nor an output of {own}"),
            );
            require(
                headings.iter().any(|h| h == "Change it"),
                "has no `## Change it`",
            );
            require(ends_with("Next"), "does not end with `## Next`");
        }
        "explanation" => {
            require(
                fences.iter().any(|f| f.language() == "mermaid"),
                "has no Mermaid fence",
            );
            let body = outside_fences(text);
            let old: Vec<&str> = body
                .lines()
                .filter(|line| line.starts_with('#'))
                .map(|line| line.trim_start_matches('#').trim())
                .filter(|h| OLD_SCHEME_HEADINGS.contains(h))
                .collect();
            require(
                old.is_empty(),
                &format!("has the old-scheme headings {old:?}"),
            );
            require(ends_with("See also"), "does not end with `## See also`");
        }
        "comparison" => {
            require(has_table(text), "has no table");
            require(
                outside_fences(text)
                    .lines()
                    .any(|l| l.starts_with("[^") && l.contains("]:")),
                "has no footnote",
            );
        }
        "reference" => {
            let body = outside_fences(text);
            let mut lines = body.lines().skip_while(|l| !l.starts_with("# ")).skip(1);
            let first: Vec<&str> = lines
                .by_ref()
                .skip_while(|l| l.trim().is_empty())
                .take_while(|l| !l.trim().is_empty())
                .collect();
            require(
                !code_spans(&first.join("\n")).is_empty(),
                "its first paragraph names no source of truth as a code span",
            );
        }
        _ => require(false, &format!("`{kind}` is not a template type")),
    }
    if matches!(kind, "tutorial" | "how-to" | "recipe") {
        problems.extend(hand_written(&fences));
    }
    problems
        .into_iter()
        .map(|problem| format!("{page}: {problem}"))
        .collect()
}

#[test]
fn pages_follow_their_template() {
    let mut problems = Vec::new();
    for (path, kind) in TEMPLATED {
        let pages = if root().join(path).is_dir() {
            let mut files = Vec::new();
            walk(path.trim_end_matches('/'), &[], &mut files);
            files.retain(|f| {
                f.ends_with(".md") && !f.ends_with("/README.md") && example_file(f).is_none()
            });
            files.sort();
            files
        } else {
            vec![path.to_string()]
        };
        for page in pages {
            if root().join(&page).is_file() {
                problems.extend(template_problems(kind, &page, &read(&page)));
            } else {
                problems.push(format!("{page}: missing"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_caption_must_name_the_date_of_a_linked_example() {
    let dates = ["2026-12-03".to_string()];
    assert!(caption_problems("*Captured 2026-12-03 on a keyless kernel.*", &dates).is_empty());
    assert!(
        caption_problems("Output.\n\n```json\n\"Captured 2020-01-01\"\n```", &dates).is_empty()
    );
    let other = caption_problems("*captured 2026-12-02 on a keyless kernel.*", &dates);
    assert_eq!(other.len(), 1, "{other:?}");
    let none = caption_problems("*Captured 2026-12-03.*", &[]);
    assert_eq!(none.len(), 1, "{none:?}");
    let undated = caption_problems("*Captured on 2026-12-03 on a keyless kernel.*", &dates);
    assert!(
        undated.iter().any(|p| p.contains("does not read")),
        "{undated:?}"
    );
}

#[test]
fn example_files_are_told_from_other_docs() {
    assert_eq!(
        example_file("docs/cookbook/examples/ema-cross/shot.png"),
        Some(("cookbook", "ema-cross", "shot.png"))
    );
    assert_eq!(
        example_file("docs/cookbook/examples/ema-cross/sub/a.json"),
        Some(("cookbook", "ema-cross", "sub/a.json"))
    );
    assert_eq!(example_file("docs/cookbook/examples/ema-cross"), None);
    assert_eq!(example_file("docs/guide/shot.png"), None);
    assert_eq!(example_file("docs/examples/a/b.png"), None);
    assert_eq!(example_file("plugins/x/examples/a/b.png"), None);
}

#[test]
fn a_capture_must_match_its_files() {
    let files = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(n, c)| (n.to_string(), sha256(c.as_bytes())))
            .collect()
    };
    let record = |sources: &[(&str, &str)], outputs: &[(&str, &str)]| {
        let table = |pairs: &[(&str, &str)]| -> serde_json::Value {
            pairs
                .iter()
                .map(|(n, c)| (n.to_string(), sha256(c.as_bytes()).into()))
                .collect::<serde_json::Map<_, _>>()
                .into()
        };
        serde_json::json!({
            "date": "2026-12-03", "commit": "abc", "ran": "a keyless headless kernel",
            "sources": table(sources), "outputs": table(outputs),
        })
        .to_string()
    };
    let (src, out) = ("plot(1)", "[1]\n");
    let good = record(&[("a.ts", src)], &[("a.json", out)]);
    assert!(capture_problems(&files(&[("a.ts", src), ("a.json", out)]), &good, "", &[]).is_empty());
    // An output edited by hand, a source changed and not recaptured.
    let hand_edited = capture_problems(
        &files(&[("a.ts", src), ("a.json", "[2]\n")]),
        &good,
        "",
        &[],
    );
    assert!(
        hand_edited
            .iter()
            .any(|p| p.starts_with("a.json: its SHA-256")),
        "{hand_edited:?}"
    );
    let stale = capture_problems(
        &files(&[("a.ts", "plot(2)"), ("a.json", out)]),
        &good,
        "",
        &[],
    );
    assert!(
        stale.iter().any(|p| p.starts_with("a.ts: its SHA-256")),
        "{stale:?}"
    );
    // A file capture.json does not name, one it names that is gone.
    let stray = capture_problems(
        &files(&[("a.ts", src), ("a.json", out), ("b.png", "x")]),
        &good,
        "",
        &[],
    );
    assert!(
        stray.iter().any(|p| p.starts_with("b.png: not a source")),
        "{stray:?}"
    );
    let gone = capture_problems(&files(&[("a.ts", src)]), &good, "", &[]);
    assert!(
        gone.iter()
            .any(|p| p.starts_with("a.json: capture.json names")),
        "{gone:?}"
    );
    // A filter that picks the rows is a hand-written source; any other file is not.
    let picked = record(&[("a.ts", src), ("rows.jq", ".[-3:]")], &[("a.json", out)]);
    let with = |name: &str| files(&[("a.ts", src), (name, ".[-3:]"), ("a.json", out)]);
    assert!(capture_problems(&with("rows.jq"), &picked, "", &[]).is_empty());
    let odd = record(&[("a.ts", src), ("rows.txt", ".[-3:]")], &[("a.json", out)]);
    assert!(
        capture_problems(&with("rows.txt"), &odd, "", &[])
            .iter()
            .any(|p| p.starts_with("rows.txt: listed as a source")),
    );
    // The plugin list and the dev plugin are hand-written sources.
    let none = BTreeSet::new();
    assert!(
        is_source("plugins", &none) && is_source("dev", &none) && !is_source("shot.png", &none)
    );
    // Every file of the example's own plugin is a source, and only under a directory it names.
    let own = record(&[("memo/taji-plugin.toml", "id")], &[("a.json", out)]);
    let now = files(&[("memo/taji-plugin.toml", "id"), ("a.json", out)]);
    assert!(capture_problems(&now, &own, "", &["memo/".to_string()]).is_empty());
    assert!(!capture_problems(&now, &own, "", &["other/".to_string()]).is_empty());
    // A body's inlined file is a source by any name, and only when calls.json inlines it.
    let calls = r#"[{"name": "q", "body": {"a": [{"$file": "query.json"}]}}]"#;
    let inlined = record(
        &[("calls.json", calls), ("query.json", "{}")],
        &[("q.json", out)],
    );
    let now = files(&[("calls.json", calls), ("query.json", "{}"), ("q.json", out)]);
    assert!(capture_problems(&now, &inlined, calls, &[]).is_empty());
    assert!(
        capture_problems(&now, &inlined, "[]", &[])
            .iter()
            .any(|p| p.starts_with("query.json: listed as a source")),
    );
    // A source read from another directory is named as written and judged by its hash.
    let sibling = "../a/b.ts";
    let read = record(&[("a.ts", src), (sibling, "plot(3)")], &[("a.json", out)]);
    let now = |text: &str| files(&[("a.ts", src), (sibling, text), ("a.json", out)]);
    assert!(capture_problems(&now("plot(3)"), &read, "", &[]).is_empty());
    let edited = capture_problems(&now("plot(4)"), &read, "", &[]);
    assert!(
        edited
            .iter()
            .any(|p| p.starts_with("../a/b.ts: its SHA-256")),
        "{edited:?}"
    );
    assert_eq!(
        join_normalized("docs/indicators/examples/check", "../first/pulse.ts"),
        "docs/indicators/examples/first/pulse.ts"
    );
    // A hand-written file passed off as an output is not a source.
    let passed_off = record(&[("a.json", out)], &[]);
    assert!(!capture_problems(&files(&[("a.json", out)]), &passed_off, "", &[]).is_empty());
    assert!(!capture_problems(&files(&[]), "not json", "", &[]).is_empty());
    let bad_date = good.replace("2026-12-03", "yesterday");
    assert!(
        !capture_problems(
            &files(&[("a.ts", src), ("a.json", out)]),
            &bad_date,
            "",
            &[]
        )
        .is_empty()
    );
}

#[test]
fn a_fence_is_read_with_its_file() {
    let page = "text\n````md file=\"examples/a/x.md\"\n```sh\nls\n```\n````\n```json title=\"a.json\" file=\"examples/a/a.json\"\n[1]\n```\n";
    let found = fences(page);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].body, "```sh\nls\n```\n");
    assert_eq!(found[0].file(), Some("examples/a/x.md"));
    assert_eq!(found[1].file(), Some("examples/a/a.json"));
    assert_eq!(found[1].language(), "json");
    assert!(fence_matches(&found[1], "[1]\n") && fence_matches(&found[1], "[1]"));
    assert!(!fence_matches(&found[1], "[2]\n"));
    assert_eq!(fences("```sh\nunclosed\n").len(), 0);
    assert_eq!(fences("```json notfile=\"x\"\n```\n")[0].file(), None);
}

#[test]
fn an_image_must_be_an_examples_shot() {
    let text = "![a](examples/ema/shot.png) and ![b](../x.png \"t\")\n```\n![c](c.png)\n```\n";
    assert_eq!(image_targets(text), ["examples/ema/shot.png", "../x.png"]);
    assert_eq!(
        join_normalized("docs/cookbook", "examples/ema/shot.png"),
        "docs/cookbook/examples/ema/shot.png"
    );
    assert_eq!(
        join_normalized("docs/cookbook", "../guide/examples/a/shot.png"),
        "docs/guide/examples/a/shot.png"
    );
    assert_eq!(
        join_normalized("docs/cookbook", "/docs/a.png"),
        "docs/a.png"
    );
}

#[test]
fn a_page_lacking_its_template_is_named() {
    let problems =
        |kind: &str, page: &str, text: &str| template_problems(kind, page, text).join("\n");
    let diagram = "```mermaid\nflowchart LR\n```\n";
    assert_eq!(
        problems(
            "explanation",
            "p.md",
            &format!("# T\n{diagram}\n## See also\n")
        ),
        ""
    );
    assert!(problems("explanation", "p.md", "# T\n\n## See also\n").contains("no Mermaid fence"));
    assert!(
        problems(
            "explanation",
            "p.md",
            &format!("# T\n{diagram}\n## The model\n\n## See also\n")
        )
        .contains("old-scheme")
    );
    assert!(
        problems("explanation", "p.md", &format!("# T\n{diagram}\n## Next\n")).contains("See also")
    );
    let fenced_model = format!("# T\n{diagram}\n```\n## The model\n```\n## See also\n");
    assert_eq!(problems("explanation", "p.md", &fenced_model), "");

    assert_eq!(
        problems("tutorial", "p.md", "# T\n## 1. A\n## 2. B\n## Next\n"),
        ""
    );
    assert!(problems("tutorial", "p.md", "# T\n## 1. A\n## 3. B\n## Next\n").contains("1, 2, 3"));
    assert!(problems("tutorial", "p.md", "# T\n## A\n## Next\n").contains("1, 2, 3"));
    assert!(problems("tutorial", "p.md", "# T\n## 1. A\n").contains("`## Next`"));
    assert!(problems("how-to", "p.md", "# T\n## Next\n## Extra\n").contains("`## Next`"));
    assert!(
        problems("how-to", "p.md", "# T\n```text\nhello\n```\n## Next\n")
            .contains("`text` fence has no file=")
    );
    assert_eq!(
        problems(
            "how-to",
            "p.md",
            "# T\n<!-- scaffold: pane/plugin.tsx.tmpl -->\n```tsx\nx\n```\n## Next\n"
        ),
        ""
    );
    assert_eq!(
        problems(
            "how-to",
            "p.md",
            "# T\n```sh tab={\"label\":\"macOS\"}\nls\n```\n```powershell tab={\"label\":\"Windows\"}\ndir\n```\n## Next\n"
        ),
        ""
    );

    let recipe = "# T\n```ts file=\"examples/p/p.ts\" title=\"p.ts\"\nx\n```\n![s](examples/p/shot.png)\n## Change it\n## Next\n";
    assert_eq!(problems("recipe", "docs/cookbook/p.md", recipe), "");
    assert!(problems("recipe", "docs/cookbook/q.md", recipe).contains("first fence"));
    let typed_first = recipe.replace("# T\n", "# T\n```sh\ncurl x\n```\n");
    assert_eq!(problems("recipe", "docs/cookbook/p.md", &typed_first), "");
    assert!(
        problems(
            "recipe",
            "docs/cookbook/p.md",
            &recipe.replace(
                "# T\n",
                "# T\n```json file=\"examples/q/a.json\"\n{}\n```\n"
            )
        )
        .contains("first fence")
    );
    assert!(
        problems(
            "recipe",
            "docs/cookbook/p.md",
            &recipe.replace("![s](examples/p/shot.png)\n", "")
        )
        .contains("shot.png")
    );
    assert!(
        problems(
            "recipe",
            "docs/cookbook/p.md",
            &recipe.replace("## Change it\n", "")
        )
        .contains("Change it")
    );
    assert!(
        problems(
            "recipe",
            "docs/cookbook/p.md",
            &recipe.replace("```ts file", "```ts hand")
        )
        .contains("first fence")
    );

    let comparison = "# T\n| a | b |\n|---|:--|\n| 1 | 2 |\nSee[^1].\n[^1]: page, 2026-12-03\n";
    assert_eq!(problems("comparison", "p.md", comparison), "");
    assert!(
        problems("comparison", "p.md", &comparison.replace("|---|:--|", "")).contains("no table")
    );
    assert!(
        problems(
            "comparison",
            "p.md",
            &comparison.replace("[^1]: page", "page")
        )
        .contains("footnote")
    );

    assert_eq!(
        problems(
            "reference",
            "p.md",
            "# T\n\nSource of truth: `lib.rs`, held by `docs`.\n\n## A\n"
        ),
        ""
    );
    assert!(
        problems("reference", "p.md", "# T\n\nNo span here.\n\nBut `here`.\n")
            .contains("code span")
    );
    assert!(problems("guide", "p.md", "# T\n").contains("not a template type"));
}
