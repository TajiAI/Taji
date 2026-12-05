//! Words of wire surfaces Taji no longer serves, banned from every client,
//! doc and script.
//!
//! This file is outside the scanned roots. A test inside a
//! scanned root spells a banned word in two halves.
//!
//! A second test bans the strategy runtime's execution unit from every
//! source, schema and doc: no tree here ships one.

use std::path::{Path, PathBuf};

/// Under the repo root, scanned whole.
const ROOTS: &[&str] = &[
    "agent/src",
    "agent/skills",
    "ui/src",
    "ui/mock",
    "window/src",
    "engine/crates/taji/src",
    "engine/crates/taji-trading/src",
    "substrate/taji-brokerage",
    "engine/crates/taji/scripts",
    "docs",
];

/// Each plugin's README, where its measured vendor facts live.
const PLUGIN_README: &str = "README.md";

const SKIPPED_DIRS: &[&str] = &["node_modules", "target", "dist", ".git", "specs"];

/// Banned wherever they appear.
const BANNED: &[&str] = &[
    "data/providers",
    "data_cursor",
    "bars_read",
    "get_visible_bars",
    "EventSource",
    "earnings_seed",
    "quoteFromJson",
    TIMEFRAME_1D,
    CUSTOM_DATASET,
    SYMBOL_IN_GET,
    "AgentTimeframe",
    // In halves, so a search of the tree for a use finds none here.
    concat!("Update::", "Row"),
    concat!("TickEvent::", "Row"),
    "Shape::Point",
    "served_shape",
    concat!("Fresh", "::"),
    "put_point",
    "Span::Point",
    "point read",
    "answer_get",
    "Typed::List",
    "read/data/bars",
    "read/data/quotes",
    "read/data/held",
    "verb/data/fetch",
    concat!("read_", "forming"),
    concat!("Product", "Ask"),
    OPTION_CHAINS,
    "chart/bars",
];

const OPTION_CHAINS: &str = "option_chains";
const TIMEFRAME_1D: &str = "\"timeframe\": \"1d\"";
const CUSTOM_DATASET: &str = "custom:<name>";
const SYMBOL_IN_GET: &str = "symbol= inside a get/ URL";

/// Whether `line` uses `word`: the three shapes below, else the word not
/// continuing an identifier or a kebab name (`a_bars_read_asks…` is a test's
/// name, `first-chart/bars.json` an example's file).
fn uses(word: &str, line: &str) -> bool {
    match word {
        OPTION_CHAINS => option_chains(line),
        TIMEFRAME_1D => timeframe_1d(line),
        CUSTOM_DATASET => custom_dataset(line),
        SYMBOL_IN_GET => singular_symbol_in_get(line),
        _ => line.match_indices(word).any(|(at, _)| {
            !line[..at]
                .chars()
                .next_back()
                .is_some_and(|before| before.is_alphanumeric() || "_-".contains(before))
        }),
    }
}

#[test]
fn a_word_inside_a_name_is_not_its_use() {
    assert!(uses("chart/bars", "GET /chart/bars"));
    assert!(!uses(
        "chart/bars",
        "file=\"examples/first-chart/bars.json\""
    ));
    assert!(!uses("read/data/bars", "a_read/data/bars"));
}

/// The Robinhood vendor's own tool is `get_option_chains`.
fn option_chains(line: &str) -> bool {
    line.replace("get_option_chains", "")
        .contains("option_chains")
}

/// `custom:` glued to a name (`custom:vix`, `custom:${name}`), not an object key.
fn custom_dataset(line: &str) -> bool {
    line.match_indices("custom:").any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + 7..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && after.is_some_and(|c| c.is_alphanumeric() || "$<`\"'".contains(c))
    })
}

fn timeframe_1d(line: &str) -> bool {
    line.match_indices("\"timeframe\"").any(|(at, key)| {
        let after = line[at + key.len()..].trim_start();
        after
            .strip_prefix(':')
            .is_some_and(|value| value.trim_start().starts_with("\"1d\""))
    })
}

fn singular_symbol_in_get(line: &str) -> bool {
    line.match_indices("/get/").any(|(at, _)| {
        let url = line[at..]
            .split(|c: char| c.is_whitespace() || "\"'`)".contains(c))
            .next()
            .unwrap_or_default();
        url.contains("symbol=")
    })
}

/// Scanned whole for the execution unit's name: every tree the repo ships.
const UNIT_ROOTS: &[&str] = &[
    "agent",
    "docs",
    "engine",
    "packages",
    "plugins",
    "schema",
    "substrate",
    "ui",
    "window",
];

/// The unit's word and its two identifier forms, in halves.
const UNIT: &str = concat!("po", "d");
const UNIT_IDENTIFIERS: &[&str] = &[concat!("Po", "dProtocol"), concat!("po", "d_protocol")];

/// Whether `line` says the unit's word whole, plural, possessive or hyphenated, not as part of
/// another word or identifier.
fn says_unit(line: &str) -> bool {
    let line = line.to_lowercase();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(UNIT).any(|(at, _)| {
        let rest = &line[at + UNIT.len()..];
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        !word(line[..at].chars().next_back()) && !word(rest.chars().next())
    })
}

fn files(dir: &Path, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if !SKIPPED_DIRS.iter().any(|skip| name == *skip) {
                files(&path, into);
            }
        } else if path.is_file() {
            into.push(path);
        }
    }
}

/// `(word, "path:line")` for every banned word the tree uses.
fn hits() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut paths = Vec::new();
    for dir in ROOTS {
        files(&root.join(dir), &mut paths);
    }
    if let Ok(plugins) = std::fs::read_dir(root.join("plugins")) {
        paths.extend(
            plugins
                .flatten()
                .map(|plugin| plugin.path().join(PLUGIN_README))
                .filter(|readme| readme.is_file()),
        );
    }
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let shown = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (n, line) in text.lines().enumerate() {
            let at = format!("{shown}:{}", n + 1);
            for word in BANNED.iter().filter(|word| uses(word, line)) {
                found.push(((*word).to_string(), at.clone()));
            }
        }
    }
    found
}

#[test]
fn no_legacy_word_is_in_the_tree() {
    let found = hits();
    let banned: Vec<String> = found
        .iter()
        .map(|(word, at)| format!("{at}  {word}"))
        .collect();
    assert!(banned.is_empty(), "banned words:\n{}", banned.join("\n"));
}

#[test]
fn no_execution_unit_is_in_the_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut paths = Vec::new();
    for dir in UNIT_ROOTS {
        files(&root.join(dir), &mut paths);
    }
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            if says_unit(line) || UNIT_IDENTIFIERS.iter().any(|id| line.contains(id)) {
                let shown = path.strip_prefix(&root).unwrap_or(&path).display();
                found.push(format!("{shown}:{}", n + 1));
            }
        }
    }
    assert!(found.is_empty(), "the unit's word:\n{}", found.join("\n"));
}
