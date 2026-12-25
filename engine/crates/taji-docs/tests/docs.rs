//! The open docs are one indexed tree (`docs/README.md` links every page but the ADRs, and
//! `llms.txt` every page it links), every path and link in them resolves, every `TAJI_*` variable
//! `docs/reference/configuration.md` names is read by the code, each schema type
//! a plugin reference covers is named in it, each ADR is numbered and indexed,
//! each plugin has the page `docs/contribute/docs.md` describes, a vendor
//! plugin its architecture page too, and the agent's `commit` tool text names
//! every ungated `asks` route the wire serves it. Every capability group (the routes by tag and by
//! `effect`, the catalog's kinds, each product, plugin kind and language) has a page section, a
//! captured example and a skill section, or `UNCOVERED` says why not.
//! `docs/reference/vendors.md` is the render of one vendor model, whose every cell holds a rule of `docs/plugins/provider.md` § "Present the vendor".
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
            "Orders",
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
            "OrderEvent",
            "Column",
            "*Row",
        ],
    ),
    (
        "docs/plugins/strategies.md",
        &[
            "StrategyHello",
            "StrategyHelloAnswer",
            "StrategyMessage",
            "StrategyKernelMessage",
        ],
    ),
    ("docs/plugins/window.md", &["Frame*"]),
];

/// Where `TAJI_*` variables are read.
const ENV_ROOTS: &[&str] = &["engine", "window", "agent/src", "substrate", "plugins"];
const SOURCE_EXTENSIONS: &[&str] = &["rs", "ts", "tsx", "js", "mjs", "cjs", "sh", "py"];
const SKIPPED_DIRS: &[&str] = &["target", "node_modules", "dist", ".git"];

fn root() -> PathBuf {
    PathBuf::from(env!("TAJI_CHECKOUT"))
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

/// `docs/README.md` links every page under `docs/`, an ADR its own index, and `llms.txt` every
/// page `docs/README.md` does, so an agent reading it misses none.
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
    let for_agents = linked_files("llms.txt");
    for page in docs_index.difference(&for_agents) {
        problems.push(format!("{}: not in llms.txt", page.display()));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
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

/// A link form is named when a code span of the page holds it as a whole word (`acme`, `taji link acme`).
fn names_form(text: &str, form: &str) -> bool {
    code_spans(text)
        .iter()
        .any(|span| span.split_whitespace().any(|word| word == form))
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
    // A release cannot be tagged while its heading has no link, and nothing else reads that before the tag.
    let changelog = read("CHANGELOG.md");
    for heading in changelog.lines().filter(|line| line.starts_with("## [")) {
        let version = heading[4..].split(']').next().unwrap_or_default();
        let link = format!("[{version}]: https://github.com/TajiAI/Taji/releases/tag/v{version}");
        if !changelog.lines().any(|line| line == link) {
            broken.push(format!("CHANGELOG.md: no line `{link}`"));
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
    "TAJI_CANARY_PRIVATE",
    // `.cargo/config.toml`'s checkout root, read at compile time.
    "TAJI_CHECKOUT",
    "TAJI_CHART_STDERR_PROBE",
    "TAJI_CHAT",
    "TAJI_EXIT_TRACE_INDUCE",
    "TAJI_EXIT_TRACE_LOG",
    // taji-host's harden lib test re-execs itself as the process that hardens under it.
    "TAJI_HARDEN_CHILD",
    "TAJI_HELD_STORE",
    "TAJI_LAUNCH_CANARY",
    "TAJI_LIVE_A",
    "TAJI_LIVE_B",
    "TAJI_LIVE_C",
    "TAJI_LIVE_ENV",
    "TAJI_LIVE_SIGNIN",
    "TAJI_PRESERVE_ORDERS",
    "TAJI_RATE_LIMITED",
    // taji-host's registry lib test re-execs itself as a dead kernel under it.
    "TAJI_REGISTRY_DEAD_KERNEL",
    // taji-robinhood-window's test stands a script in for Chrome with it.
    "TAJI_ROBINHOOD_CHROME",
    "TAJI_SCRIPT_BARE_PROBE",
    // taji-open's build.rs stamp of the sources, read at compile time by the headless example and suite.
    "TAJI_SOURCES",
    "TAJI_SPAWNED",
    "TAJI_STAGE_OS",
    "TAJI_STORE_CRASH_ROOT",
    "TAJI_STORE_DUMP_STEP",
    "TAJI_THROWAWAY",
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

/// `pane.md` marks the pane scaffold's manifest and `plugin.tsx`: it teaches `Chart` by the scaffold's output.
#[test]
fn each_guide_shows_its_scaffold() {
    for page in ["docs/plugins/feature.md", "docs/plugins/pane.md"] {
        guide_shows_the_scaffold(page);
    }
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

/// Each phrase of the `commit` tool's description in `agent/src/mcp/catalog.ts` and the `asks`
/// routes it names.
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
        "linking or unlinking a venue or data source",
        &[
            "/verb/link/venue/link",
            "/verb/link/venue/oauth",
            "/verb/link/venue/start",
            "/verb/link/venue/redirect",
            "/verb/link/venue/unlink",
            "/verb/link/data/link",
            "/verb/link/data/unlink",
        ],
    ),
    (
        "`link/data/{reopen,sign_out}`",
        &["/verb/link/data/reopen", "/verb/link/data/sign_out"],
    ),
    (
        "unlinking a channel or voice",
        &["/verb/channels/unlink", "/verb/voice/unlink"],
    ),
    ("a routing or data preference", &["/verb/link/prefer"]),
    (
        "locking the vault or its lock hours",
        &["/verb/link/vault/lock", "/verb/link/vault/ttl"],
    ),
    (
        "renaming or approving an account",
        &[
            "/verb/link/account/alias",
            "/verb/link/accounts/{handle}/approve",
        ],
    ),
    (
        "cancelling or re-detecting a venue sign-in",
        &["/verb/link/venue/cancel", "/verb/link/venue/redetect"],
    ),
    (
        "finding, connecting or disconnecting an agent",
        &[
            "/verb/agent/detect",
            "/verb/agent/connect",
            "/verb/agent/disconnect",
        ],
    ),
    (
        "arming or resuming a strategy",
        &[
            "/verb/strategies/{desk}/{id}/{name}/arm",
            "/verb/strategies/{desk}/{id}/{name}/resume",
        ],
    ),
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
fn commit_names_every_asks_route() {
    let wire: serde_json::Value = serde_json::from_str(&read("schema/wire.json")).unwrap();
    let served: BTreeSet<&str> = wire["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, path)| {
            let x = &path["post"]["x-taji"];
            x["effect"] == "asks"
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
        "COMMIT_NAMES and schema/wire.json's agent `asks` routes differ"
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

/// The plugin kinds of `docs/plugins/README.md` § "Which kind do I need?", each with the manifest
/// tables it declares and the words a section naming it holds.
const PLUGIN_KINDS: &[(&str, &[&str], &[&str])] = &[
    (
        "verb",
        &["process", "kernel.verbs", "orders"],
        &["kernel.verbs"],
    ),
    (
        "node",
        &["process", "kernel.nodes", "kernel.fields"],
        &["kernel.nodes"],
    ),
    (
        "source",
        &["process", "sources", "products", "grants", "sign_in"],
        &["[[sources]]"],
    ),
    (
        "pane",
        &["ui.panes", "ui.items", "ui.trades"],
        &["ui.panes"],
    ),
    (
        "feature",
        &["process", "grants", "products", "kernel.indicators"],
        &["--feature", "[grants]"],
    ),
    ("layer", &["products", "ui.layers"], &["ui.layers"]),
    ("indicator", &["kernel.indicators"], &["kernel.indicators"]),
    ("channel", &["link"], &["impl Channel", "read/channels"]),
    (
        "provider",
        &["sources", "link", "sign_in"],
        &["FACTS", "read/link/rate_limits"],
    ),
    ("voice", &["link"], &["verb/voice/link"]),
    (
        "written backend",
        &["process", "grants", "products", "sources"],
        &["backend", "Backend", "[grants]"],
    ),
    (
        "written source",
        &["process", "grants", "products", "sources", "sign_in"],
        &["[grants.net]", "[sign_in]"],
    ),
    ("written pane", &["ui.panes", "grants"], &["ui/plugin.tsx"]),
];

/// The languages, runtimes and SDKs a plugin or an indicator is written in, each with the words a
/// section naming it holds (`docs/plugins/README.md` § "What do you build against?").
const LANGUAGES: &[(&str, &[&str])] = &[
    ("rust indicator", &["use taji::*;"]),
    ("python written", &["[process.python]"]),
    ("typescript written", &["[process.bun]", "package.json"]),
    ("rust sdk", &["taji-sdk", "taji_sdk"]),
    ("python sdk", &["from taji import", "import taji"]),
    ("typescript sdk", &["@taji/process"]),
    ("window sdk", &["@taji/plugin"]),
    ("compiled in", &["taji_plugin::"]),
    ("any language", &["taji-plugin/1"]),
];

/// Each capability group mapped to where it is taught: a page section `<path>#<anchor>`, a captured
/// example directory, and a section `<file>#<anchor>` of a file under `agent/skills/taji/`; `""`
/// where there is none yet, which `UNCOVERED` then names.
const COVERS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "tag",
        "Market data",
        "docs/guide/market-data.md#1-your-first-read",
        "docs/guide/examples/market-data",
        "references/data.md#what-which-when",
    ),
    (
        "tag",
        "Trading",
        "docs/guide/trading.md#let-the-limit-price-follow-the-quote",
        "docs/guide/examples/trading",
        "SKILL.md#orders",
    ),
    (
        "tag",
        "Desks and charts",
        "docs/guide/desks.md#lay-out-a-desk-over-the-wire",
        "docs/guide/examples/desks",
        "SKILL.md#the-desk",
    ),
    (
        "tag",
        "Connections",
        "docs/guide/trading.md#decide-what-your-agents-orders-do",
        "docs/plugins/examples/provider",
        "SKILL.md#install-and-set-up",
    ),
    (
        "tag",
        "Agent",
        "docs/guide/agent.md#if-it-fails",
        "docs/api/examples/wire-and-agent",
        "references/takeaway.md#your-chats-and-what-acted-on-a-desk",
    ),
    (
        "tag",
        "Plugins",
        "docs/plugins/written.md#what-does-a-write-look-like-at-work",
        "docs/plugins/examples/written",
        "references/written.md#the-routes",
    ),
    (
        "tag",
        "Phone and channels",
        "docs/plugins/channel.md#3-link-and-pair-it",
        "docs/plugins/examples/channel",
        "references/channels.md#answering-a-phone-turn",
    ),
    (
        "tag",
        "Voice",
        "docs/guide/agent.md#talk-to-it",
        "docs/guide/examples/agent",
        "references/takeaway.md#your-chats-and-what-acted-on-a-desk",
    ),
    (
        "tag",
        "Window",
        "docs/api/README.md#your-first-call",
        "docs/reference/examples/wire",
        "SKILL.md#working-on-a-chart-with-the-user",
    ),
    (
        "tag",
        "Wire",
        "docs/reference/wire.md#requests-and-answers",
        "docs/api/examples/wire-and-agent",
        "references/bugs.md#filing-a-bug-or-wish",
    ),
    (
        "effect",
        "read",
        "docs/reference/wire.md#requests-and-answers",
        "docs/cookbook/examples/wire-read-bars",
        "SKILL.md#the-tree",
    ),
    (
        "effect",
        "write",
        "docs/guide/desks.md#lay-out-a-desk-over-the-wire",
        "docs/guide/examples/desks",
        "SKILL.md#the-desk",
    ),
    (
        "effect",
        "asks",
        "docs/guide/desks.md#lay-out-a-desk-over-the-wire",
        "docs/guide/examples/desks",
        "references/reach.md#anything-on-my-list",
    ),
    (
        "effect",
        "order",
        "docs/guide/trading.md#decide-what-your-agents-orders-do",
        "docs/guide/examples/trading",
        "SKILL.md#orders",
    ),
    (
        "effect",
        "stage",
        "docs/guide/trading.md#let-the-limit-price-follow-the-quote",
        "docs/guide/examples/trading",
        "SKILL.md#orders",
    ),
    (
        "catalog",
        "product",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/desks.md#composing-a-desk",
    ),
    (
        "catalog",
        "plugin",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/desks.md#composing-a-desk",
    ),
    (
        "catalog",
        "pane",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/desks.md#composing-a-desk",
    ),
    (
        "catalog",
        "playbook",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/desks.md#composing-a-desk",
    ),
    (
        "catalog",
        "layer",
        "docs/plugins/layer.md#4-load-it-and-bind-it-to-a-chart",
        "docs/api/examples/catalog",
        "references/desks.md#composing-a-desk",
    ),
    (
        "catalog",
        "indicator",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "SKILL.md#indicators",
    ),
    (
        "product",
        "bars",
        "docs/guide/market-data.md#1-your-first-read",
        "docs/cookbook/examples/wire-read-bars",
        "references/data.md#bars-or-quotes",
    ),
    (
        "product",
        "quotes",
        "docs/guide/market-data.md#2-a-quote",
        "docs/guide/examples/market-data",
        "references/data.md#bars-or-quotes",
    ),
    (
        "product",
        "chains",
        "docs/guide/market-data.md#3-an-option-chain",
        "docs/guide/examples/market-data",
        "references/reach.md#the-two-shapes",
    ),
    (
        "product",
        "earnings",
        "docs/guide/market-data.md#4-earnings",
        "docs/guide/examples/market-data",
        "references/data.md#every-product",
    ),
    (
        "product",
        "search",
        "docs/architecture/data.md#how-are-news-earnings-and-search-joined",
        "docs/api/examples/catalog",
        "references/data.md#what-which-when",
    ),
    (
        "product",
        "details",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/data.md#every-product",
    ),
    (
        "product",
        "taji.sessions",
        "docs/api/README.md#the-catalog",
        "docs/api/examples/catalog",
        "references/data.md#every-product",
    ),
    (
        "product",
        "news",
        "docs/architecture/data.md#how-are-news-earnings-and-search-joined",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "corporate_actions",
        "docs/architecture/data.md#how-are-news-earnings-and-search-joined",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "ipos",
        "docs/architecture/data.md#how-are-news-earnings-and-search-joined",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "trades",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "depth",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "economic",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "filings",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "filing_sections",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "holdings",
        "docs/architecture/data.md#who-may-read-through-the-hub",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "screener",
        "docs/plugins/pane.md#draw-a-chart-with-no-backend",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "index_daily",
        "docs/plugins/protocol.md#indexdailyrow",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "constituents",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "executive_comp",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "political_trades",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "estimates",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "ratings",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "transcripts",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "fundamentals",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "imbalance",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "insider_trades",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "instrument",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "option_flow",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "ownership_stakes",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "series",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "statistics",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "status",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "product",
        "taji.paths",
        "docs/api/README.md#the-catalog",
        "",
        "references/data.md#every-product",
    ),
    (
        "kind",
        "verb",
        "docs/plugins/first-plugin.md#1-write-the-manifest",
        "docs/plugins/examples/first-plugin",
        "",
    ),
    (
        "kind",
        "node",
        "docs/plugins/first-plugin.md#1-write-the-manifest",
        "docs/plugins/examples/first-plugin",
        "",
    ),
    (
        "kind",
        "source",
        "docs/plugins/source.md#1-declare-the-source-and-its-product",
        "docs/plugins/examples/source",
        "",
    ),
    (
        "kind",
        "pane",
        "docs/plugins/pane.md#1-declare-the-pane",
        "docs/plugins/examples/pane",
        "",
    ),
    (
        "kind",
        "feature",
        "docs/plugins/feature.md#1-scaffold-and-build",
        "docs/plugins/examples/feature",
        "",
    ),
    (
        "kind",
        "layer",
        "docs/plugins/layer.md#1-declare-the-product-and-the-layer",
        "docs/plugins/examples/layer",
        "",
    ),
    (
        "kind",
        "indicator",
        "docs/plugins/manifest.md#kernelindicators",
        "docs/plugins/examples/first-plugin",
        "",
    ),
    (
        "kind",
        "channel",
        "docs/plugins/channel.md#1-write-the-crate",
        "docs/plugins/examples/channel",
        "",
    ),
    (
        "kind",
        "provider",
        "docs/plugins/provider.md#2-declare-facts-and-offer",
        "docs/plugins/examples/provider",
        "",
    ),
    (
        "kind",
        "voice",
        "docs/plugins/provider.md#write-a-voice-arm",
        "",
        "",
    ),
    (
        "kind",
        "written backend",
        "docs/plugins/written.md#which-kinds-can-your-agent-write",
        "docs/plugins/examples/written",
        "references/written.md#the-check",
    ),
    (
        "kind",
        "written source",
        "docs/plugins/written.md#which-kinds-can-your-agent-write",
        "docs/plugins/examples/written-source",
        "references/written.md#a-source",
    ),
    (
        "kind",
        "written pane",
        "docs/plugins/written.md#how-does-your-agent-write-a-pane",
        "docs/plugins/examples/written-pane",
        "references/written.md#a-pane",
    ),
    (
        "language",
        "rust indicator",
        "docs/indicators/sdk.md#what-does-a-file-hold",
        "docs/indicators/examples/first-indicator",
        "references/indicators.md#the-shape-of-every-source",
    ),
    (
        "language",
        "python written",
        "docs/plugins/written.md#how-does-a-written-plugin-get-its-packages",
        "docs/plugins/examples/written",
        "references/written.md#the-manifest",
    ),
    (
        "language",
        "typescript written",
        "docs/plugins/written.md#how-does-a-written-plugin-get-its-packages",
        "docs/plugins/examples/written",
        "references/written.md#the-manifest",
    ),
    (
        "language",
        "rust sdk",
        "docs/plugins/feature.md#1-scaffold-and-build",
        "docs/plugins/examples/feature",
        "",
    ),
    (
        "language",
        "python sdk",
        "docs/plugins/first-plugin.md#2-write-the-program",
        "docs/plugins/examples/first-plugin",
        "references/written.md#the-python-sdk",
    ),
    (
        "language",
        "typescript sdk",
        "docs/plugins/written.md#what-do-the-sdks-give-it",
        "docs/plugins/examples/written",
        "references/written.md#the-typescript-sdk",
    ),
    (
        "language",
        "window sdk",
        "docs/plugins/pane.md#3-write-the-pane",
        "docs/plugins/examples/pane",
        "",
    ),
    (
        "language",
        "compiled in",
        "docs/plugins/provider.md#1-create-the-crate",
        "",
        "",
    ),
    (
        "language",
        "any language",
        "docs/plugins/protocol.md#hello",
        "",
        "",
    ),
];

/// The groups lacking a page, an example or a skill section: the parts each row excuses, and why.
/// It only shrinks: a missing part no row excuses fails, and so does an excused part `COVERS` has.
const UNCOVERED: &[(&str, &str, &[&str], &str)] = &[
    (
        "product",
        "constituents",
        &["example"],
        "no keyless source to capture: SSGA serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "corporate_actions",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "depth",
        &["example"],
        "no keyless source to capture: Coinbase, Kraken and Bitstamp serve it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "economic",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "executive_comp",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "filing_sections",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "filings",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "fundamentals",
        &["example"],
        "no keyless source to capture: Yahoo and EDGAR serve it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "holdings",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "imbalance",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "index_daily",
        &["example"],
        "no keyless source to capture: Cboe daily serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "insider_trades",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "instrument",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "ipos",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "news",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "option_flow",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "ownership_stakes",
        &["example"],
        "no keyless source to capture: EDGAR serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "political_trades",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "estimates",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "ratings",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "transcripts",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "screener",
        &["example"],
        "no keyless source to capture: Yahoo serves it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "series",
        &["example"],
        "no page teaches registering a table (`verb/data/register` on a CSV in a desk's directory), so no captured example registers one and reads it back",
    ),
    (
        "product",
        "statistics",
        &["example"],
        "no keyless source to capture: Yahoo and Cboe daily serve it keyless off the network, which a capture turns off",
    ),
    (
        "product",
        "status",
        &["example"],
        "no keyless source to capture: only a linked provider serves it",
    ),
    (
        "product",
        "taji.paths",
        &["example"],
        "no page teaches running a path study (`verb/desk/<id>/studies/run`), whose run its rows are (`study=<id>`), so no captured example runs one",
    ),
    (
        "product",
        "trades",
        &["example"],
        "no keyless source to capture: Yahoo, Coinbase, Kraken and Bitstamp serve it keyless off the network, which a capture turns off",
    ),
    (
        "kind",
        "channel",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "feature",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "indicator",
        &["skill"],
        "the skill's indicators reference (`references/indicators.md`) writes an indicator file to a desk, not a plugin that ships one, and a plugin your agent writes may not declare `[[kernel.indicators]]` (`references/written.md`)",
    ),
    (
        "kind",
        "layer",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "node",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "pane",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "provider",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "source",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "verb",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "kind",
        "voice",
        &["example", "skill"],
        "no keyless capture: a voice arm's calls need a linked voice provider's key; the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "language",
        "any language",
        &["example", "skill"],
        "no captured plugin in a language past Rust, Python and TypeScript, and the skill names none",
    ),
    (
        "language",
        "compiled in",
        &["example", "skill"],
        "no captured example builds a compiled-in plugin; the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "language",
        "rust sdk",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
    (
        "language",
        "window sdk",
        &["skill"],
        "the skill covers only the plugins your agent writes (`references/written.md`)",
    ),
];

/// The routes of `schema/wire.json` a text can name: its segments, whether the last takes the
/// rest of the path, its tag and its `effect`. A catch-all (`/read/{path}`, `/`) names nothing.
struct WireRoute {
    segments: Vec<String>,
    rest: bool,
    tag: String,
    effect: Option<String>,
}

fn wire_routes(wire: &serde_json::Value) -> Vec<WireRoute> {
    let mut out = Vec::new();
    for (path, verbs) in wire["paths"].as_object().unwrap() {
        for op in verbs.as_object().unwrap().values() {
            let segments: Vec<String> = path
                .trim_start_matches('/')
                .split('/')
                .map(String::from)
                .collect();
            let literal = segments
                .iter()
                .filter(|s| !s.is_empty() && !s.starts_with('{'))
                .count();
            if literal < 2 {
                continue;
            }
            out.push(WireRoute {
                segments,
                rest: op["x-taji"].get("rest").is_some(),
                tag: op["tags"][0].as_str().unwrap().to_string(),
                effect: op["x-taji"]["effect"].as_str().map(String::from),
            });
        }
    }
    out
}

impl WireRoute {
    fn fits(&self, token: &str) -> bool {
        let mut parts: Vec<&str> = token.split('/').collect();
        let n = self.segments.len();
        if self.rest && parts.len() > n {
            parts.truncate(n);
        }
        parts.len() == n
            && self.segments.iter().zip(&parts).all(|(s, p)| {
                if s.starts_with('{') {
                    !p.is_empty()
                } else {
                    s == p
                }
            })
    }
}

/// The `(tag, entry)` and `(effect, entry)` groups of the routes `text` names, each path written
/// whole (`/verb/trading/{acct}/plans/arm`, `read/desk/<id>/layout`) and taken as its most
/// specific route.
fn route_groups(text: &str, routes: &[WireRoute]) -> BTreeSet<(&'static str, String)> {
    let heads: BTreeSet<&str> = routes.iter().map(|r| r.segments[0].as_str()).collect();
    let stop = |c: char| c.is_whitespace() || "`\"'?)#,;]|".contains(c);
    let mut out = BTreeSet::new();
    for head in heads {
        for (at, _) in text.match_indices(&format!("{head}/")) {
            if text[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
                continue;
            }
            let tail = &text[at..];
            let token = tail[..tail.find(stop).unwrap_or(tail.len())].trim_end_matches(['.', ':']);
            let best = routes
                .iter()
                .filter(|r| r.fits(token))
                .max_by_key(|r| r.segments.iter().filter(|s| !s.starts_with('{')).count());
            if let Some(route) = best {
                out.insert(("tag", route.tag.clone()));
                if let Some(effect) = &route.effect {
                    out.insert(("effect", effect.clone()));
                }
            }
        }
    }
    out
}

/// github-slugger's id of a heading's text, as the docs site gives it.
fn heading_slug(heading: &str) -> String {
    let mut text = String::new();
    let mut rest = heading;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else {
            break;
        };
        let Some(end) = rest[close..].find(')').map(|i| close + i) else {
            break;
        };
        text.push_str(&rest[..open]);
        text.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    text.push_str(rest);
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// The section of `file` headed by the heading whose id is `anchor`, to the next heading of its
/// rank or above; `None` when no heading has that id.
fn anchored_section(file: &str, anchor: &str) -> Option<String> {
    let text = std::fs::read_to_string(root().join(file)).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let mut heads = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut fenced = false;
    for (at, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let rank = line.chars().take_while(|c| *c == '#').count();
        if fenced || rank == 0 || rank > 6 || !line[rank..].starts_with(' ') {
            continue;
        }
        let slug = heading_slug(line[rank..].trim());
        let repeat = seen.entry(slug.clone()).or_insert(0);
        let id = if *repeat == 0 {
            slug
        } else {
            format!("{slug}-{repeat}")
        };
        *repeat += 1;
        heads.push((at, rank, id));
    }
    let (start, rank, _) = heads.iter().find(|(_, _, id)| id == anchor)?;
    let end = heads
        .iter()
        .find(|(at, r, _)| at > start && r <= rank)
        .map_or(lines.len(), |(at, _, _)| *at);
    Some(lines[*start..end].join("\n"))
}

/// Every text file of an example directory, joined.
fn example_text(dir: &str) -> Option<String> {
    let mut files = Vec::new();
    walk(dir, DOCS_SKIPPED, &mut files);
    let texts: Vec<String> = files
        .iter()
        .filter_map(|file| std::fs::read_to_string(root().join(file)).ok())
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n"))
}

/// Whether `text` names the capability `(class, entry)`.
fn names_capability(text: &str, class: &str, entry: &str, routes: &[WireRoute]) -> bool {
    let any = |words: &[&str]| words.iter().any(|w| text.contains(w));
    match class {
        "tag" | "effect" => route_groups(text, routes).contains(&(class, entry.to_string())),
        "catalog" => {
            text.contains("read/catalog")
                && (names_word(text, entry) || names_word(text, &format!("{entry}s")))
        }
        "product" => {
            text.contains(&format!("`{entry}`"))
                || text.contains(&format!("\"{entry}\""))
                || text
                    .match_indices(&format!("get/{entry}"))
                    .any(|(at, word)| {
                        !text[at + word.len()..]
                            .starts_with(|c: char| c.is_ascii_alphanumeric() || "_.".contains(c))
                    })
        }
        "kind" => PLUGIN_KINDS
            .iter()
            .any(|(kind, _, words)| *kind == entry && any(words)),
        "language" => LANGUAGES
            .iter()
            .any(|(lang, words)| *lang == entry && any(words)),
        _ => false,
    }
}

/// The manifest's tables in `schema/taji.json`, `kernel` and `ui` as their members
/// (`kernel.verbs`); `mark` is every kind's.
fn manifest_tables() -> BTreeSet<String> {
    let schema: serde_json::Value = serde_json::from_str(&read("schema/taji.json")).unwrap();
    let mut out = BTreeSet::new();
    for (key, value) in schema["$defs"]["Manifest"]["properties"]
        .as_object()
        .unwrap()
    {
        let def = match value["$ref"].as_str() {
            Some(r) => &schema["$defs"][r.trim_start_matches("#/$defs/")],
            None => value,
        };
        match key.as_str() {
            "kernel" | "ui" => out.extend(
                def["properties"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|m| format!("{key}.{m}")),
            ),
            "mark" | "card" | "details" => {}
            _ if def["type"] == "object" || value["items"].get("$ref").is_some() => {
                out.insert(key.clone());
            }
            _ => {}
        }
    }
    out
}

/// What Taji can do, by group: the routes by tag and by `effect` (`schema/wire.json`), the catalog's
/// kinds (the wire fixture's `catalog.json`), each core product (its product rows and
/// `data-products.json`), each plugin kind and each language.
fn capabilities() -> BTreeSet<(&'static str, String)> {
    let wire: serde_json::Value = serde_json::from_str(&read("schema/wire.json")).unwrap();
    let mut out = BTreeSet::new();
    for tag in wire["tags"].as_array().unwrap() {
        out.insert(("tag", tag["name"].as_str().unwrap().to_string()));
    }
    for verbs in wire["paths"].as_object().unwrap().values() {
        for op in verbs.as_object().unwrap().values() {
            if let Some(effect) = op["x-taji"]["effect"].as_str() {
                out.insert(("effect", effect.to_string()));
            }
        }
    }
    let fixture = "engine/crates/taji/tests/fixtures/wire";
    let catalog: serde_json::Value =
        serde_json::from_str(&read(&format!("{fixture}/catalog.json"))).unwrap();
    for row in catalog["rows"].as_array().unwrap() {
        let kind = row["kind"].as_str().unwrap();
        out.insert(("catalog", kind.to_string()));
        if kind == "product" {
            out.insert(("product", row["id"].as_str().unwrap().to_string()));
        }
    }
    let products: serde_json::Value =
        serde_json::from_str(&read(&format!("{fixture}/data-products.json"))).unwrap();
    for row in products.as_array().unwrap() {
        out.insert(("product", row["product"].as_str().unwrap().to_string()));
    }
    out.extend(
        PLUGIN_KINDS
            .iter()
            .map(|(kind, _, _)| ("kind", kind.to_string())),
    );
    out.extend(
        LANGUAGES
            .iter()
            .map(|(lang, _)| ("language", lang.to_string())),
    );
    out
}

#[test]
fn every_capability_is_covered() {
    let declared: BTreeSet<String> = PLUGIN_KINDS
        .iter()
        .flat_map(|(_, tables, _)| tables.iter().map(|t| t.to_string()))
        .collect();
    assert_eq!(
        declared,
        manifest_tables(),
        "PLUGIN_KINDS' tables and schema/taji.json's Manifest tables differ"
    );
    let wire: serde_json::Value = serde_json::from_str(&read("schema/wire.json")).unwrap();
    let routes = wire_routes(&wire);
    let capabilities = capabilities();
    let mut problems = Vec::new();
    let mut mapped = BTreeSet::new();
    for (class, entry, page, example, skill) in COVERS {
        let key = (*class, entry.to_string());
        if !mapped.insert(key.clone()) {
            problems.push(format!("{class} {entry}: two COVERS rows"));
        }
        if !capabilities.contains(&key) {
            problems.push(format!("{class} {entry}: in COVERS, not a capability"));
        }
        let skill = (!skill.is_empty()).then(|| format!("agent/skills/taji/{skill}"));
        for (part, at) in [
            ("page", (!page.is_empty()).then(|| page.to_string())),
            (
                "example",
                (!example.is_empty()).then(|| example.to_string()),
            ),
            ("skill", skill),
        ] {
            let Some(at) = at else { continue };
            let text = match at.split_once('#') {
                Some((file, anchor)) => anchored_section(file, anchor),
                None if part == "example" && at.contains("/examples/") => example_text(&at),
                None => None,
            };
            match text {
                None => problems.push(format!("{class} {entry}: {part} {at} does not exist")),
                Some(text) if !names_capability(&text, class, entry, &routes) => {
                    problems.push(format!("{class} {entry}: {part} {at} does not name it"))
                }
                Some(_) => {}
            }
        }
    }
    let mut excused = BTreeMap::new();
    for (class, entry, parts, reason) in UNCOVERED {
        let key = (*class, entry.to_string());
        if excused.insert(key.clone(), *parts).is_some() {
            problems.push(format!("{class} {entry}: two UNCOVERED rows"));
        }
        if !capabilities.contains(&key) {
            problems.push(format!("{class} {entry}: in UNCOVERED, not a capability"));
        }
        if parts.is_empty() {
            problems.push(format!("{class} {entry}: in UNCOVERED excusing no part"));
        }
        for part in *parts {
            if !["page", "example", "skill"].contains(part) {
                problems.push(format!(
                    "{class} {entry}: UNCOVERED excuses {part}, not a part"
                ));
            }
        }
        if reason.trim().is_empty() {
            problems.push(format!("{class} {entry}: in UNCOVERED with no reason"));
        }
    }
    for (class, entry) in &capabilities {
        let row = COVERS
            .iter()
            .find(|(c, e, ..)| c == class && e == entry)
            .map_or(["", "", ""], |(_, _, page, example, skill)| {
                [*page, *example, *skill]
            });
        let parts = excused
            .get(&(*class, entry.clone()))
            .copied()
            .unwrap_or_default();
        for (part, at) in ["page", "example", "skill"].into_iter().zip(row) {
            match (at.is_empty(), parts.contains(&part)) {
                (true, false) => problems.push(format!("{class} {entry}: no {part}")),
                (false, true) => problems.push(format!(
                    "{class} {entry}: {part} covered; drop it from its UNCOVERED row"
                )),
                _ => {}
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{}\nWrite the missing page section, captured example (`make docs-capture`) or skill \
         heading and name it in COVERS, or say why it waits in UNCOVERED \
         (engine/crates/taji-docs/tests/docs.rs)",
        problems.join("\n")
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

/// The `## ` section of `page` headed `heading`, to the next `## `.
fn h2_section(page: &str, heading: &str) -> String {
    let text = read(page);
    let start = text
        .find(&format!("\n## {heading}\n"))
        .unwrap_or_else(|| panic!("{page} has no `## {heading}`"));
    let body = &text[start + 1..];
    let end = body[3..].find("\n## ").map_or(body.len(), |at| at + 3);
    body[..end].to_string()
}

/// A bare `claude mcp add` registers Taji for one directory, where `taji register remove` cannot
/// find it; the guide also names a chat's start in Auto.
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
    for needle in ["Auto", "taji.exe"] {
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
        || name.ends_with(".rs")
        || matches!(
            name,
            "calls.json" | "setup.sh" | "rows.jq" | "plugins" | "dev" | "pack"
        )
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A source `capture.json` names by a path relative to the example directory `dir` (a `{"$file": path}` of
/// `calls.json`, `../first-indicator/pulse.rs`) joins `files` by its hash as it is now; a missing one stays out.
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
    ["plugins", "dev", "pack"]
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
            "{name}: listed as a source, but a source is a .rs, calls.json, setup.sh, rows.jq, plugins, dev, a $file of calls.json or a file of the example's own plugin"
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

/// The key of a wire answer that is a wall-clock duration: no captured output may hold it.
const WALL_CLOCK: &str = "elapsed_ms";

/// Whether `key` is a key of any object inside `value`.
fn holds_key(value: &serde_json::Value, key: &str) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            map.contains_key(key) || map.values().any(|v| holds_key(v, key))
        }
        serde_json::Value::Array(items) => items.iter().any(|v| holds_key(v, key)),
        _ => false,
    }
}

/// Every example directory has a `capture.json` its files match, every `file=` fence of an open
/// page is its file, every image is an example's `shot.png`, a page uses each example, and no
/// JSON output holds a wall-clock duration.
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
        for name in serde_json::from_str::<serde_json::Value>(&record)
            .ok()
            .and_then(|r| {
                r["outputs"]
                    .as_object()
                    .map(|o| o.keys().cloned().collect::<Vec<_>>())
            })
            .unwrap_or_default()
            .iter()
            .filter(|name| name.ends_with(".json"))
        {
            let text =
                std::fs::read_to_string(root().join(format!("{dir}/{name}"))).unwrap_or_default();
            if serde_json::from_str(&text).is_ok_and(|v| holds_key(&v, WALL_CLOCK)) {
                problems.push(format!(
                    "{dir}/{name}: holds `{WALL_CLOCK}`, a wall-clock duration a recapture changes; leave that call's answer unnamed and say it in words"
                ));
            }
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
    ("docs/plugins/written.md", "explanation"),
    ("docs/plugins/sidecars.md", "explanation"),
    ("docs/plugins/desks.md", "explanation"),
    ("docs/plugins/data.md", "explanation"),
    ("docs/plugins/strategies.md", "explanation"),
    ("docs/architecture/overview.md", "explanation"),
    ("docs/guide/desks.md", "how-to"),
    ("docs/guide/app.md", "how-to"),
    ("docs/guide/alerts.md", "how-to"),
    ("docs/guide/install.md", "how-to"),
    ("docs/plugins/provider.md", "how-to"),
    ("docs/architecture/constraints.md", "explanation"),
    ("docs/architecture/data.md", "explanation"),
    ("docs/architecture/security.md", "explanation"),
    ("docs/architecture/plugins.md", "explanation"),
    ("docs/architecture/orders.md", "explanation"),
    ("docs/guide/trading.md", "how-to"),
    ("docs/guide/market-data.md", "how-to"),
    ("docs/reference/configuration.md", "reference"),
    ("docs/contribute/ci.md", "explanation"),
    ("docs/contribute/test-strategy.md", "explanation"),
    ("docs/contribute/testing.md", "reference"),
    ("docs/reference/compatibility.md", "reference"),
    ("docs/contribute/ui.md", "reference"),
    ("docs/reference/wire.md", "reference"),
    ("docs/reference/glossary.md", "reference"),
    ("docs/reference/vendors.md", "reference"),
    ("docs/reference/capabilities.md", "reference"),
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
    let good = record(&[("a.rs", src)], &[("a.json", out)]);
    assert!(capture_problems(&files(&[("a.rs", src), ("a.json", out)]), &good, "", &[]).is_empty());
    // An output edited by hand, a source changed and not recaptured.
    let hand_edited = capture_problems(
        &files(&[("a.rs", src), ("a.json", "[2]\n")]),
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
        &files(&[("a.rs", "plot(2)"), ("a.json", out)]),
        &good,
        "",
        &[],
    );
    assert!(
        stale.iter().any(|p| p.starts_with("a.rs: its SHA-256")),
        "{stale:?}"
    );
    // A file capture.json does not name, one it names that is gone.
    let stray = capture_problems(
        &files(&[("a.rs", src), ("a.json", out), ("b.png", "x")]),
        &good,
        "",
        &[],
    );
    assert!(
        stray.iter().any(|p| p.starts_with("b.png: not a source")),
        "{stray:?}"
    );
    let gone = capture_problems(&files(&[("a.rs", src)]), &good, "", &[]);
    assert!(
        gone.iter()
            .any(|p| p.starts_with("a.json: capture.json names")),
        "{gone:?}"
    );
    // A filter that picks the rows is a hand-written source; any other file is not.
    let picked = record(&[("a.rs", src), ("rows.jq", ".[-3:]")], &[("a.json", out)]);
    let with = |name: &str| files(&[("a.rs", src), (name, ".[-3:]"), ("a.json", out)]);
    assert!(capture_problems(&with("rows.jq"), &picked, "", &[]).is_empty());
    let odd = record(&[("a.rs", src), ("rows.txt", ".[-3:]")], &[("a.json", out)]);
    assert!(
        capture_problems(&with("rows.txt"), &odd, "", &[])
            .iter()
            .any(|p| p.starts_with("rows.txt: listed as a source")),
    );
    // The plugin list, the dev plugin and the packed plugin are hand-written sources.
    let none = BTreeSet::new();
    assert!(
        is_source("plugins", &none)
            && is_source("dev", &none)
            && is_source("pack", &none)
            && !is_source("shot.png", &none)
    );
    // An indicator source is a .rs; a .ts is no source.
    assert!(is_source("a.rs", &none) && !is_source("a.ts", &none));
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
    let sibling = "../a/b.rs";
    let read = record(&[("a.rs", src), (sibling, "plot(3)")], &[("a.json", out)]);
    let now = |text: &str| files(&[("a.rs", src), (sibling, text), ("a.json", out)]);
    assert!(capture_problems(&now("plot(3)"), &read, "", &[]).is_empty());
    let edited = capture_problems(&now("plot(4)"), &read, "", &[]);
    assert!(
        edited
            .iter()
            .any(|p| p.starts_with("../a/b.rs: its SHA-256")),
        "{edited:?}"
    );
    assert_eq!(
        join_normalized("docs/indicators/examples/check", "../first/pulse.rs"),
        "docs/indicators/examples/first/pulse.rs"
    );
    // A hand-written file passed off as an output is not a source.
    let passed_off = record(&[("a.json", out)], &[]);
    assert!(!capture_problems(&files(&[("a.json", out)]), &passed_off, "", &[]).is_empty());
    assert!(!capture_problems(&files(&[]), "not json", "", &[]).is_empty());
    let bad_date = good.replace("2026-12-03", "yesterday");
    assert!(
        !capture_problems(
            &files(&[("a.rs", src), ("a.json", out)]),
            &bad_date,
            "",
            &[]
        )
        .is_empty()
    );
}

/// A fence is read with its `file=`; link syntax in a code span is no link, and a link form is
/// named by a code span's whole word, not by a path that holds it.
#[test]
fn a_pages_fences_links_and_link_forms_are_read_apart() {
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

    assert!(relative_links("write `[Label](path.md)` for a link").is_empty());
    assert_eq!(
        relative_links("`a` [Label](path.md) `[x](y.md)`"),
        ["path.md"]
    );

    let path_only = "[coverage](../../docs/reference/coverage/acme.md)";
    assert!(!names_form(path_only, "acme"));
    assert!(!names_form("`docs/reference/coverage/acme.md`", "acme"));
    assert!(names_form("Start `acme` from Connections.", "acme"));
    assert!(names_form("Run `taji link acme`.", "acme"));
}

#[test]
fn an_image_is_resolved_to_the_example_file_it_shows() {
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

    let recipe = "# T\n```rust file=\"examples/p/p.rs\" title=\"p.rs\"\nx\n```\n![s](examples/p/shot.png)\n## Change it\n## Next\n";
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
            &recipe.replace("```rust file", "```rust hand")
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

const VENDOR_PAGE: &str = "docs/reference/vendors.md";
const WRITE_VENDOR_PAGE: &str =
    "cargo test -p taji-docs --test docs write_the_vendor_page -- --ignored";
/// The page's sections, in order: a vendor's first `[[link]].group`, or "Data, no key" for a source with no `[[link]]`.
const VENDOR_GROUPS: &[&str] = &[
    "Brokerages",
    "Data providers",
    "Data, no key",
    "Channels",
    "Voice",
    "Phone",
];
const VENDOR_COLUMNS: &[&str] = &[
    "Key",
    "Mark",
    "Architecture",
    "Offered, not read",
    "Coverage",
    "Live leg",
    "Licensing",
    "README strip",
    "Welcome hero",
    "No-key hosts",
];

/// A cell of the vendor page: `—` where the vendor does not need it, `missing` where it needs it and lacks it (and why).
enum Cell {
    NotNeeded,
    Has(String),
    Missing(String),
}

struct Vendor {
    id: String,
    name: String,
    group: String,
    /// One per `VENDOR_COLUMNS`.
    cells: Vec<Cell>,
}

fn cell(needed: bool, has: impl FnOnce() -> Result<String, String>) -> Cell {
    if !needed {
        return Cell::NotNeeded;
    }
    has().map_or_else(Cell::Missing, Cell::Has)
}

/// Whether the file the manifest's `mark` declares is there: what the welcome draws (`ui/src/art/providers.ts`).
fn has_declared_mark(id: &str, m: &toml::Table) -> bool {
    m.get("mark")
        .and_then(|mark| mark.get("file"))
        .and_then(toml::Value::as_str)
        .is_some_and(|file| root().join(format!("plugins/{id}/{file}")).is_file())
}

/// The architecture page's faults against `docs/contribute/docs.md`.
fn architecture_problems(id: &str, name: &str) -> Vec<String> {
    let page = architecture_page(id);
    if !root().join(&page).is_file() {
        return vec![format!("{page} is missing")];
    }
    let text = outside_fences(&read(&page));
    let mut problems = Vec::new();
    let want = format!("{name}: how it works");
    match text.lines().find_map(|line| line.strip_prefix("# ")) {
        Some(h1) if h1 == want => {}
        h1 => problems.push(format!("H1 {h1:?}, expected `# {want}`")),
    }
    let ranks: Vec<usize> = text
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .map(str::trim)
        .filter_map(|heading| {
            let rank = ARCHITECTURE_HEADINGS.iter().position(|h| *h == heading);
            if rank.is_none() {
                problems.push(format!("unknown heading `## {heading}`"));
            }
            rank
        })
        .collect();
    if ranks.windows(2).any(|pair| pair[0] >= pair[1]) {
        problems.push(format!(
            "headings repeated or out of order, expected {}",
            ARCHITECTURE_HEADINGS.join(", ")
        ));
    }
    problems
}

/// Every vendor plugin (a manifest with `about` and `[[sources]]` or `[[link]]`), each cell read
/// from the repo by the rule `docs/plugins/provider.md` § "Present the vendor" states.
fn vendors() -> Vec<Vendor> {
    let licensing = read("LICENSING.md");
    let brands = licensing
        .lines()
        .find(|line| line.starts_with("- `plugins/*/ui/mark.*`"))
        .expect("LICENSING.md lists the `plugins/*/ui/mark.*` brands");
    let brands: Vec<&str> =
        code_spans(&brands[brands.find('(').unwrap()..brands.find(')').unwrap()]);
    let readme = read("README.md");
    let strip = readme
        .split("BROKERAGES AND DATA</a></b></sub>")
        .nth(1)
        .and_then(|rest| rest.split("<sub>").next())
        .expect("README.md has a BROKERAGES AND DATA strip");
    // A dangling `src` shows nothing; the vendor it was meant for is the one left missing.
    let shown: Vec<Vec<u8>> = strip
        .split("src=\"")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '#']).next())
        .filter(|path| path.starts_with("plugins/"))
        .filter_map(|path| std::fs::read(root().join(path)).ok())
        .collect();
    let live_script = read("engine/crates/taji-open/scripts/vendor_live.sh");
    let keyless_pages = [
        (
            "docs/architecture/security.md",
            "What does Taji contact before you link a key?",
        ),
        ("docs/guide/first-session.md", "2. Open the chart"),
    ]
    .map(|(page, heading)| (page, heading, h2_section(page, heading)));
    // `ui/src/art/providers.ts`: by id, a `[[sources]]` manifest with a name and a declared mark, the first of its vendor (the id to its first `-`).
    let mut hero: BTreeMap<String, (String, String)> = BTreeMap::new();
    for id in plugin_dirs() {
        let Some(m) = manifest(&id) else { continue };
        let name = m.get("name").and_then(toml::Value::as_str);
        let vendor = id.split('-').next().unwrap().to_string();
        if let (Some(name), true, true) =
            (name, m.contains_key("sources"), has_declared_mark(&id, &m))
        {
            hero.entry(vendor)
                .or_insert_with(|| (id.clone(), name.to_string()));
        }
    }

    let mut out = Vec::new();
    for id in plugin_dirs() {
        let Some(m) = manifest(&id) else { continue };
        let sources = m.contains_key("sources");
        let link = m
            .get("link")
            .and_then(toml::Value::as_array)
            .and_then(|links| links.first());
        if !m.contains_key("about") || !(sources || link.is_some()) {
            continue;
        }
        let name = m["name"].as_str().expect("name").to_string();
        let group = link.map_or("Data, no key", |l| l["group"].as_str().expect("group"));
        let keyless = sources && link.is_none();
        let brand = brands.contains(&id.as_str());
        let mark_file = m
            .get("mark")
            .and_then(|mark| mark["file"].as_str())
            .map(|file| format!("plugins/{id}/{file}"));
        let mark = mark_file
            .as_ref()
            .and_then(|path| std::fs::read(root().join(path)).ok());
        let architecture = architecture_problems(&id, &name);
        let has_live = root().join(format!("plugins/{id}/tests/live.rs")).is_file();
        let cells = vec![
            cell(true, || {
                match link.map(|l| l["kind"].as_str().expect("kind")) {
                    None => Ok("none".into()),
                    Some("fields") => Ok("key".into()),
                    Some("start" | "oauth") => Ok("sign-in".into()),
                    Some(kind) => Err(format!("`[[link]].kind` {kind:?} has no word here")),
                }
            }),
            cell(true, || match (&mark_file, &mark) {
                (None, _) => Err("the manifest declares no `mark`".into()),
                (Some(path), None) => Err(format!("{path} is missing")),
                _ => Ok(if brand { "brand" } else { "drawn" }.into()),
            }),
            cell(true, || {
                if architecture.is_empty() {
                    Ok(format!(
                        "[ARCHITECTURE.md](../../plugins/{id}/ARCHITECTURE.md)"
                    ))
                } else {
                    Err(architecture.join("; "))
                }
            }),
            cell(sources, || {
                let page = architecture_page(&id);
                let text = std::fs::read_to_string(root().join(&page)).unwrap_or_default();
                if outside_fences(&text)
                    .lines()
                    .any(|l| l == "### Offered, not read")
                {
                    Ok("yes".into())
                } else {
                    Err(format!("{page} has no `### Offered, not read`"))
                }
            }),
            cell(sources, || {
                let page = format!("docs/reference/coverage/{id}.md");
                if root().join(&page).is_file() {
                    Ok(format!("[{id}.md](coverage/{id}.md)"))
                } else {
                    Err(format!("{page} is missing"))
                }
            }),
            cell(sources || group == "Voice", || {
                if has_live {
                    Ok("`tests/live.rs`".into())
                } else if live_script
                    .lines()
                    .any(|l| l.starts_with(&format!("leg {id} ")))
                {
                    Ok("`vendor_live.sh`".into())
                } else {
                    Err("no `tests/live.rs` and no `leg` in vendor_live.sh".into())
                }
            }),
            cell(true, || {
                if brand {
                    Ok("brand list".into())
                } else if licensing.contains(&format!("plugins/{id}/")) {
                    Ok("own line".into())
                } else {
                    Err("LICENSING.md does not name its mark".into())
                }
            }),
            cell(sources && brand, || match &mark {
                Some(bytes) if shown.contains(bytes) => Ok("yes".into()),
                Some(_) => {
                    Err("the root README's BROKERAGES AND DATA strip does not show its mark".into())
                }
                None => Err("no mark file to show".into()),
            }),
            cell(sources, || {
                let vendor = id.split('-').next().unwrap();
                match hero.get(vendor) {
                    Some((shown, _)) if *shown == id => Ok("yes".into()),
                    Some((_, shown)) => Ok(format!("as {shown}")),
                    None => Err("not drawn: a `[[sources]]` manifest needs a declared mark".into()),
                }
            }),
            cell(keyless, || {
                let lacking: Vec<String> = keyless_pages
                    .iter()
                    .filter(|(_, _, section)| !section.contains(&format!("| {name} |")))
                    .map(|(page, heading, _)| format!("{page} § {heading} has no row `| {name} |`"))
                    .collect();
                if lacking.is_empty() {
                    Ok("yes".into())
                } else {
                    Err(lacking.join("; "))
                }
            }),
        ];
        out.push(Vendor {
            id,
            name,
            group: group.to_string(),
            cells,
        });
    }
    out
}

fn vendor_page(vendors: &[Vendor]) -> String {
    let mut page = format!(
        "# Vendors\n\n\
         Generated by `{WRITE_VENDOR_PAGE}`; do not edit.\n\n\
         Every vendor plugin, a manifest with `about` and `[[sources]]` or `[[link]]`, against what \
         [Present the vendor](../plugins/provider.md#present-the-vendor) asks of it. Each cell is read \
         from the repo by `vendors` in `engine/crates/taji-docs/tests/docs.rs`, and \
         `every_vendor_is_presented` fails on a `missing` one. `—` = the vendor does not need it.\n\n\
         - **Key**: what linking takes, by `[[link]].kind`: `none` (no `[[link]]`), `key` or `sign-in`.\n\
         - **Mark**: the manifest's `mark`, `brand` if `LICENSING.md` lists it among the vendors' own marks, else `drawn`.\n\
         - **Architecture**, **Offered, not read**: the plugin's `ARCHITECTURE.md` in its template; a source's names what the vendor offers and Taji does not read.\n\
         - **Coverage**: a source's generated [coverage](coverage/README.md) page.\n\
         - **Live leg**: the test that runs it against its vendor, its own `tests/live.rs` or a `leg` in `vendor_live.sh`; a source or a voice.\n\
         - **Licensing**: where `LICENSING.md` names the mark.\n\
         - **README strip**: a source with a brand mark is shown in the root README's BROKERAGES AND DATA strip.\n\
         - **Welcome hero**: the welcome's exchange art draws one mark per vendor of every source, by `ui/src/art/providers.ts`; `as` names the plugin drawn for it.\n\
         - **No-key hosts**: a source with no `[[link]]` is a row of the security page's and the first-session guide's lists of what Taji contacts with no key.\n"
    );
    let header = format!("| Vendor | {} |", VENDOR_COLUMNS.join(" | "));
    let rule = format!("|---|{}", "---|".repeat(VENDOR_COLUMNS.len()));
    for group in VENDOR_GROUPS {
        page += &format!("\n## {group}\n\n{header}\n{rule}\n");
        for v in vendors.iter().filter(|v| v.group == *group) {
            let cells: Vec<&str> = v
                .cells
                .iter()
                .map(|c| match c {
                    Cell::NotNeeded => "—",
                    Cell::Has(text) => text,
                    Cell::Missing(_) => "missing",
                })
                .collect();
            page += &format!(
                "| [{}](../../plugins/{}/README.md) | {} |\n",
                v.name,
                v.id,
                cells.join(" | ")
            );
        }
    }
    page
}

/// No vendor lacks what `docs/plugins/provider.md` § "Present the vendor" asks of it.
#[test]
fn every_vendor_is_presented() {
    let mut problems = Vec::new();
    for v in vendors() {
        if !VENDOR_GROUPS.contains(&v.group.as_str()) {
            problems.push(format!(
                "{}: group {:?} is not one of {VENDOR_GROUPS:?}",
                v.id, v.group
            ));
        }
        for (column, c) in VENDOR_COLUMNS.iter().zip(&v.cells) {
            if let Cell::Missing(why) = c {
                problems.push(format!("{}: {column}: {why}", v.id));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
#[ignore = "writes docs/reference/vendors.md"]
fn write_the_vendor_page() {
    std::fs::write(root().join(VENDOR_PAGE), vendor_page(&vendors())).unwrap();
}

const CAPABILITY_PAGE: &str = "docs/reference/capabilities.md";
const WRITE_CAPABILITY_PAGE: &str =
    "cargo test -p taji-docs --test docs write_the_capability_page -- --ignored";

/// A link from `CAPABILITY_PAGE` to a root-relative path, or `—` where `COVERS` names none.
fn capability_link(to: &str) -> String {
    if to.is_empty() {
        return "—".into();
    }
    let (file, anchor) = to.split_once('#').unwrap_or((to, ""));
    let text = file.rsplit('/').next().unwrap();
    // The docs site gives a page's title no anchor.
    let titled = !anchor.is_empty()
        && outside_fences(&read(file))
            .lines()
            .find_map(|line| line.strip_prefix("# "))
            .is_some_and(|title| heading_slug(title.trim()) == anchor);
    let to = if titled { file } else { to };
    match to.strip_prefix("docs/") {
        Some(rest) => format!("[{text}](../{rest})"),
        None => format!("[{text}](../../{to})"),
    }
}

fn capability_page() -> String {
    let mut page = format!(
        "# Capabilities\n\n\
         Generated by `{WRITE_CAPABILITY_PAGE}`; do not edit.\n\n\
         Every capability group, by `capabilities` in `engine/crates/taji-docs/tests/docs.rs`, with the \
         page section, captured example and skill section that `every_capability_is_covered` holds it to. \
         `—` = none yet, and the last column says why.\n"
    );
    let mut section = "";
    for (class, entry) in capabilities() {
        if class != section {
            section = class;
            let title = match class {
                "catalog" => "Catalog kinds",
                "effect" => "Route effects",
                "kind" => "Plugin kinds",
                "language" => "Languages and SDKs",
                "product" => "Products",
                "tag" => "Route tags",
                _ => panic!("{class}: no section title"),
            };
            page += &format!(
                "\n## {title}\n\n| Capability | Page | Example | Skill | Not covered |\n|---|---|---|---|---|\n"
            );
        }
        let (doc, example, skill) = COVERS
            .iter()
            .find(|(c, e, ..)| *c == class && *e == entry)
            .map_or(("", "", ""), |(_, _, doc, example, skill)| {
                (*doc, *example, *skill)
            });
        let skill = match skill {
            "" => String::new(),
            at => format!("agent/skills/taji/{at}"),
        };
        let reason = UNCOVERED
            .iter()
            .find(|(c, e, ..)| *c == class && *e == entry)
            .map_or("", |(.., reason)| *reason);
        page += &format!(
            "| {entry} | {} | {} | {} | {reason} |\n",
            capability_link(doc),
            capability_link(example),
            capability_link(&skill),
        );
    }
    page
}

/// `docs/reference/vendors.md` and `docs/reference/capabilities.md` are their renders; a stale page
/// names the rows that changed.
#[test]
fn the_generated_pages_are_current() {
    let mut stale = Vec::new();
    for (page, write, want) in [
        (VENDOR_PAGE, WRITE_VENDOR_PAGE, vendor_page(&vendors())),
        (CAPABILITY_PAGE, WRITE_CAPABILITY_PAGE, capability_page()),
    ] {
        let have = std::fs::read_to_string(root().join(page)).unwrap_or_default();
        let changed: Vec<&str> = want
            .lines()
            .filter(|l| !have.lines().any(|h| h == *l))
            .collect();
        if have != want {
            stale.push(format!(
                "{page} is stale; run `{write}`. Lines it lacks:\n{}",
                changed.join("\n")
            ));
        }
    }
    assert!(stale.is_empty(), "{}", stale.join("\n"));
}

#[test]
#[ignore = "writes docs/reference/capabilities.md"]
fn write_the_capability_page() {
    std::fs::write(root().join(CAPABILITY_PAGE), capability_page()).unwrap();
}
