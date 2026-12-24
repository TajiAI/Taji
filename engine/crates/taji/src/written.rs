//! Plugins the agent writes: an installed plugin whose versions the kernel
//! numbered. Its record is `plugins.json`'s, with `written` set ([`Written`]);
//! each version is `<state dir>/plugins/<id>/<N>/`, the author's [`Files`] as
//! sent, laid into `check-<random>/` beside it and renamed to `<N>` whole, the
//! record saved after. Versions count from 1, never reused: the next is one
//! above every number recorded and every numbered directory present, so a
//! version renamed but never recorded is left and passed over.
//!
//! `POST /verb/plugins/<id>/write` stores the files sent as the next version,
//! once [`admit`] holds its manifest to what written code may have (a Python
//! or TypeScript backend or source, or a pane ([`pane`]) alone or beside a
//! backend; no verb, field, bound node, desk records, notices,
//! desk documents, menu item, helper, child, boot start, key post or
//! address) and they pass their [`check`] in `check-<random>/`, which writes
//! its locks, an npm environment's `node_modules` link and a pane's modules
//! there to travel with the rename, and seats it while the record follows
//! its head. `from` starts a new id from another written plugin's files,
//! or from a forkable Taji pane's ([`builtin`]), re-basing a fork of it,
//! recording the version taken as the new version's `from`;
//! `edit` writes the head's files
//! with replacements applied, all or none, and `check` checks files as a
//! write would, storing nothing. `seat` seats any version
//! and sets `follow`; `GET /read/plugins/<id>/versions` and
//! `/<n>/files` read them back. One act on an id runs at a time
//! ([`Installed::busy`]); while a write checks, the id's seated products'
//! readiness reads `checking` ([`Checking`]). A launch seats each enabled one's seated version,
//! holding one that no longer loads; `plugins/disable` stops it, `enable`
//! starts it again, and `uninstall` refuses it. `seat`, `enable` and a
//! launch hold a version's files to those its write stored and to [`admit`]
//! ([`Installed::admitted`]). The record's `served` is the version that last
//! started: a seat's `added` is counted against it. One long unused gives back
//! its `run/` and its process, never a version ([`reaper`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) mod builtin;
pub mod health;
pub(crate) mod pane;
pub mod provisional;
pub(crate) mod reaper;
pub(crate) mod served;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use taji_brokerage::DataProduct;
use taji_host::lint::{self, Step};
use taji_host::registry::{Fail, Runs};
use taji_host::supervise::Log;
use taji_host::{npm, python};
use taji_plugin::{ColumnDecl, Manifest, ProductDecl, Start, Unit};

use crate::install::{Held, Host, Installed, Made, Record, lock, reason};
use crate::plugin::{Listed, PluginUpstreamRow, PluginWrittenRow, Registry};
use crate::wire::{Code, Reply};

/// The files one write holds, at most.
pub const MAX_FILES: usize = 96;
/// Their texts' bytes, at most.
pub const MAX_BYTES: usize = 1 << 20;
/// A write's or an edit's note's bytes, at most: it is kept with its version for good.
pub const MAX_NOTE: usize = 1 << 10;
const MANIFEST: &str = "taji-plugin.toml";
/// What the kernel lays in a version's directory beside the author's files: a write
/// naming one is refused, and a read leaves them out.
const KERNEL_FILES: [&str; 5] = [
    "requirements.lock",
    "bun.lock",
    "bun.lockb",
    "node_modules",
    pane::DIR,
];
/// A checker's or a runtime's own configuration, which the kernel writes or
/// leaves out: a write naming one is refused.
const TOOL_FILES: [&str; 14] = [
    "pyproject.toml",
    "ty.toml",
    "ruff.toml",
    ".ruff.toml",
    "uv.toml",
    "biome.json",
    "biome.jsonc",
    ".biome.json",
    ".biome.jsonc",
    "tsconfig.json",
    "jsconfig.json",
    "bunfig.toml",
    ".npmrc",
    ".env",
];
/// The lock the kernel resolves for a version, one of these names.
const LOCKS: [&str; 2] = ["requirements.lock", "bun.lock"];

/// One file of a write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct File {
    /// Relative to the plugin's directory, `/` between parts.
    pub path: String,
    /// The file's whole text.
    pub text: String,
}

/// A version's files by path, each relative and inside its directory,
/// `taji-plugin.toml` among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files(BTreeMap<String, String>);

impl Files {
    /// `files` held to a write's bounds: at most [`MAX_FILES`] files and
    /// [`MAX_BYTES`] of text, each path relative and inside the directory,
    /// named once (a second spelling folding to the same name, or a path
    /// under another file, is the same place), `taji-plugin.toml` among them.
    ///
    /// # Errors
    /// The sentence naming what to change.
    pub fn parse(files: Vec<File>) -> Result<Self, String> {
        if files.len() > MAX_FILES {
            return Err(format!(
                "a write holds at most {MAX_FILES} files; this one holds {}",
                files.len()
            ));
        }
        let bytes: usize = files.iter().map(|f| f.text.len()).sum();
        if bytes > MAX_BYTES {
            return Err(format!(
                "a write holds at most {} KiB of text; this one holds {bytes} bytes",
                MAX_BYTES >> 10
            ));
        }
        let mut held = BTreeMap::new();
        let mut folded: BTreeMap<String, String> = BTreeMap::new();
        for File { path, text } in files {
            let parts = parts(&path)?;
            let name = parts.join("/");
            let key = name.to_lowercase();
            for depth in 1..parts.len() {
                let above = parts[..depth].join("/").to_lowercase();
                if let Some(first) = folded.get(&above) {
                    return Err(format!("`{path}` lies under the file `{first}`"));
                }
            }
            let under = format!("{key}/");
            if let Some((_, first)) = (folded.range(under.clone()..).next())
                .filter(|(below, _)| below.starts_with(&under))
            {
                return Err(format!("`{path}` is a file and `{first}` lies under it"));
            }
            if let Some(first) = folded.insert(key, name.clone()) {
                return Err(format!("`{path}` is in the write twice, or as `{first}`"));
            }
            held.insert(name, text);
        }
        if !held.contains_key(MANIFEST) {
            return Err(format!("a write holds `{MANIFEST}`; this one does not"));
        }
        Ok(Self(held))
    }

    /// Hex SHA-256 over each file in path order: its path's length and
    /// bytes, then its text's length and bytes, each length 8 bytes
    /// little-endian.
    #[must_use]
    pub fn sha256(&self) -> String {
        let mut hash = Sha256::new();
        for (path, text) in &self.0 {
            for part in [path.as_bytes(), text.as_bytes()] {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part);
            }
        }
        crate::install::hex(&hash.finalize())
    }

    /// `files` over these: each of these whose path, case folded, one of
    /// `files` names is left out, then `files` added, for [`Self::parse`].
    fn overlaid(self, files: Vec<File>) -> Vec<File> {
        let sent: Vec<String> = (files.iter())
            .filter_map(|f| Some(parts(&f.path).ok()?.join("/").to_lowercase()))
            .collect();
        (self.0.into_iter())
            .filter(|(path, _)| !sent.contains(&path.to_lowercase()))
            .map(|(path, text)| File { path, text })
            .chain(files)
            .collect()
    }

    /// These files with `edits` applied in order, each to its file as the
    /// edits before it left it, `name` the version they are.
    ///
    /// # Errors
    /// 400 `edit {index, found}` for the first edit whose `old` does not
    /// occur exactly once in its file (`found` 0 for a file `name` does not
    /// hold, 2 for two places or more); 400 `bad_args` for the first that
    /// makes the files' text past [`MAX_BYTES`]; nothing is applied.
    fn edited(mut self, name: &str, edits: Vec<Edit>) -> Result<Vec<File>, Reply> {
        let mut bytes: usize = self.0.values().map(String::len).sum();
        for (index, Edit { file, old, new }) in edits.into_iter().enumerate() {
            let refused = |found: usize, why: String| {
                Reply::refusal_with(
                    Code::Edit,
                    format!("edit {index}: {why}"),
                    json!({ "index": index, "found": found }),
                )
            };
            let Some(text) = self.0.get_mut(&file) else {
                return Err(refused(
                    0,
                    format!("{name} holds no `{file}`: name a path as its files read"),
                ));
            };
            match occurrences(text, &old) {
                1 => {
                    bytes = bytes - old.len() + new.len();
                    if bytes > MAX_BYTES {
                        return Err(Reply::refusal(
                            Code::BadArgs,
                            format!(
                                "edit {index}: a write holds at most {} KiB of text; this edit makes {name}'s files {bytes} bytes",
                                MAX_BYTES >> 10
                            ),
                        ));
                    }
                    *text = text.replacen(&old, &new, 1);
                }
                0 => {
                    return Err(refused(
                        0,
                        format!("`old` is not in `{file}`: quote its text as {name}'s files read"),
                    ));
                }
                found => {
                    return Err(refused(
                        found,
                        format!(
                            "`old` occurs more than once in `{file}`: quote enough around it to name one"
                        ),
                    ));
                }
            }
        }
        Ok((self.0.into_iter())
            .map(|(path, text)| File { path, text })
            .collect())
    }

    /// `taji-plugin.toml`'s text.
    #[must_use]
    pub fn manifest(&self) -> &str {
        &self.0[MANIFEST]
    }

    /// Each file written under `dir`, which must not exist.
    fn lay(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir.parent().expect("a version has a plugin directory"))?;
        std::fs::create_dir(dir)?;
        for (path, text) in &self.0 {
            let at = dir.join(path);
            std::fs::create_dir_all(at.parent().expect("a file has a directory"))?;
            std::fs::write(at, text)?;
        }
        Ok(())
    }

    /// The author's files under `dir`, links not followed and [`KERNEL_FILES`]
    /// left out; refused without `taji-plugin.toml`.
    fn read(dir: &Path) -> Result<Self, String> {
        fn walk(
            dir: &Path,
            above: &str,
            into: &mut BTreeMap<String, String>,
        ) -> Result<(), String> {
            let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
            for entry in std::fs::read_dir(dir).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let name = format!("{above}{}", entry.file_name().to_string_lossy());
                if KERNEL_FILES.contains(&name.as_str()) {
                    continue;
                }
                let kind = entry.file_type().map_err(failed)?;
                if kind.is_dir() {
                    walk(&entry.path(), &format!("{name}/"), into)?;
                } else if kind.is_file() {
                    let text = std::fs::read_to_string(entry.path())
                        .map_err(|e| format!("{}: {e}", entry.path().display()))?;
                    into.insert(name, text);
                }
            }
            Ok(())
        }
        let mut files = BTreeMap::new();
        walk(dir, "", &mut files)?;
        if !files.contains_key(MANIFEST) {
            return Err(format!("{}: holds no {MANIFEST}", dir.display()));
        }
        Ok(Self(files))
    }
}

/// `path`'s parts, held relative and inside its directory.
fn parts(path: &str) -> Result<Vec<String>, String> {
    Ok((taji_host::relative(path)?.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect())
}

/// The places `old` starts in `text`, overlapping ones each counted, up to
/// 2: two linear searches, where counting every place would search again
/// at each.
fn occurrences(text: &str, old: &str) -> usize {
    let Some(at) = text.find(old) else {
        return 0;
    };
    let Some(next) = text[at..].chars().next() else {
        return 1;
    };
    1 + usize::from(text[at + next.len_utf8()..].contains(old))
}

/// One replacement of `POST /verb/plugins/<id>/edit`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "PluginReplacement")]
pub struct Edit {
    /// The file's path, as `GET /read/plugins/<id>/<n>/files` lists it.
    pub file: String,
    /// Text that occurs exactly once in the file, as the edits before this one left it.
    pub old: String,
    /// What replaces it.
    pub new: String,
}

/// `plugins.json`'s `written`: a written plugin's versions, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Written {
    pub versions: Vec<Version>,
    /// The version seated; `null` for none.
    pub seated: Option<u32>,
    /// Whether each new head is seated.
    pub follow: bool,
    /// The version that last started; `null` for none.
    pub served: Option<u32>,
}

impl Written {
    /// Its row's `written`, `added` the hosts its seat added.
    pub(crate) fn row(&self, added: Vec<String>) -> PluginWrittenRow {
        PluginWrittenRow {
            head: self.head(),
            seated: self.seated,
            follow: self.follow,
            hosts: self.hosts(self.seated),
            added,
            upstream: self.upstream().map(|(_, up)| up),
        }
    }

    /// The Taji pane it was forked from, as its newest version taken from
    /// one recorded it, and that version's number; `None` for no fork of one.
    fn upstream(&self) -> Option<(u32, PluginUpstreamRow)> {
        self.versions.iter().rev().find_map(|v| {
            let from = v.from.as_deref()?;
            let b = builtin::builtin(from.split_once('@')?.0)?;
            let now = format!("{}@{}", b.id, builtin::version(b));
            Some((
                v.n,
                PluginUpstreamRow {
                    id: b.id.to_string(),
                    title: b.title.to_string(),
                    diverged: from != now,
                    from: from.to_string(),
                    now,
                },
            ))
        })
    }

    /// Its newest version's number; `None` for none.
    pub(crate) fn head(&self) -> Option<u32> {
        self.versions.last().map(|v| v.n)
    }

    /// The hosts version `n` reaches that the version that last started
    /// does not; none where none started.
    pub(crate) fn added(&self, n: u32) -> Vec<String> {
        if self.served.is_none() {
            return Vec::new();
        }
        let before = self.hosts(self.served);
        (self.hosts(Some(n)).into_iter())
            .filter(|h| !before.contains(h))
            .collect()
    }

    /// Version `n`'s hosts; none for `None`.
    fn hosts(&self, n: Option<u32>) -> Vec<String> {
        (self.versions.iter())
            .find(|v| Some(v.n) == n)
            .map(|v| v.hosts.clone())
            .unwrap_or_default()
    }
}

/// One stored version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub n: u32,
    /// [`Files::sha256`]: the author's files, not the kernel's lock.
    pub sha256: String,
    pub note: String,
    /// Unix seconds.
    pub at_utc: i64,
    /// [`hosts`] of its manifest.
    pub hosts: Vec<String>,
    /// The `<other>@<n>` a `write {from}` took its files from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// `POST /verb/plugins/<id>/write`'s answer.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginWritten {
    /// `<id>@<version>`.
    pub name: String,
    /// The version stored; the head's where the files were the head's.
    pub version: u32,
    /// `version` where it serves; `null` where the plugin pins another or is disabled.
    pub seated: Option<u32>,
    /// Its manifest's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once.
    pub hosts: Vec<String>,
    /// Those of `hosts` the version that last started did not reach; empty where none did, or where this write starts nothing (the plugin pins another or is disabled).
    pub added: Vec<String>,
    /// Kernel-written sentences naming each expected-answer case this write changed or dropped against the head it built on; empty when none did, on a new plugin, or on identical files.
    pub expected_changed: Vec<String>,
    /// The check the files passed; `null` where they were the head's, which store nothing and are not checked again.
    pub report: Option<Report>,
}

/// `POST /verb/plugins/<id>/check`'s answer: nothing is stored.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginChecked {
    /// Whether a write of these files would pass its check.
    pub ok: bool,
    /// The check's lines and diagnostics.
    pub report: Report,
}

/// `GET /read/plugins/<id>/versions`: a written plugin's versions.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginVersions {
    /// The newest version; `null` for none.
    pub head: Option<u32>,
    /// The version seated; `null` for none.
    pub seated: Option<u32>,
    /// Whether each new head is seated.
    pub follow: bool,
    /// Each version, oldest first.
    pub versions: Vec<PluginVersion>,
}

/// One version of a written plugin.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginVersion {
    /// Its number, from 1.
    pub version: u32,
    /// Hex SHA-256 over each of the author's files' path, length and bytes in path order; the kernel's lock is not in it.
    pub sha256: String,
    /// The note its write carried.
    pub note: String,
    /// When it was stored.
    pub at_utc: i64,
    /// Its manifest's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once.
    pub hosts: Vec<String>,
    /// The written plugin version, `<other>@<n>`, its `write {from}` took its files from; `null` for any other write.
    pub from: Option<String>,
    /// Kernel-written sentences naming each expected-answer case this version changed or dropped against the previous stored version; empty for the first version or when none did.
    pub expected_changed: Vec<String>,
}

/// `GET /read/plugins/<id>/upstream`: the Taji pane a written plugin was forked from, and what changed in it since.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginUpstream {
    #[serde(flatten)]
    pub upstream: PluginUpstreamRow,
    /// Each file, by path, whose text in the version the fork was taken from differs from the pane's now, its id filled; empty while not `diverged`.
    pub changed: Vec<UpstreamChange>,
}

/// One file the Taji pane and a fork's version taken from it hold differently.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct UpstreamChange {
    /// Relative to the plugin's directory, `/` between parts.
    pub path: String,
    /// Its text in the fork's version taken from the pane; `null` where that version lacks it.
    pub was: Option<String>,
    /// Its text in the pane now, the fork's id filled; `null` where the pane lacks it.
    pub now: Option<String>,
}

/// `GET /read/plugins/<id>/<n>/files`: one version's files.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginFiles {
    /// The author's files, by path.
    pub files: Vec<File>,
    /// The lock the kernel resolved for them, `requirements.lock` where they run on Python, else `bun.lock`; `null` for none.
    pub lock: Option<File>,
}

/// 404 `version`: `id` holds no version `n`.
#[must_use]
pub fn no_version(id: &str, n: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::Version, format!("{id} has no version {n}"))
}

/// 400 `bad_args` for a note past [`MAX_NOTE`].
fn noted(note: &str) -> Result<(), Reply> {
    if note.len() > MAX_NOTE {
        return Err(Reply::refusal(
            Code::BadArgs,
            format!(
                "a note holds at most {} KiB; this one holds {} bytes",
                MAX_NOTE >> 10,
                note.len()
            ),
        ));
    }
    Ok(())
}

/// 404 `not_found`: no written plugin holds `id`.
fn not_written(id: &str) -> Reply {
    Reply::refusal(Code::NotFound, format!("{id} is not a written plugin"))
}

/// 409 `busy`: another act on `id` runs.
fn busy(id: &str) -> Reply {
    Reply::refusal(
        Code::Busy,
        format!("{id} is being written or changed: read its versions once that is done"),
    )
}

/// 409 `base {head}`: `base` is not `id`'s head.
fn stale(id: &str, base: Option<u32>, head: Option<u32>) -> Reply {
    let said = |n: Option<u32>| n.map_or_else(|| "none".to_string(), |n| n.to_string());
    Reply::refusal_with(
        Code::Base,
        format!(
            "{id}'s head is {}, not {}: read its versions and write on its head",
            said(head),
            said(base)
        ),
        json!({ "head": head }),
    )
}

/// `m`'s `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once.
#[must_use]
pub fn hosts(m: &Manifest) -> Vec<String> {
    let signed = m.sign_in.iter().flat_map(|s| &s.hosts);
    let mut hosts: Vec<String> = (m.grants.net.hosts.iter()).chain(signed).cloned().collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// What a written plugin's `package.json` may hold.
const PACKAGE_MEMBERS: [&str; 6] = [
    "name",
    "version",
    "private",
    "type",
    "description",
    "dependencies",
];

/// `files`' manifest, where it is one a write to `id` may store: `id`
/// [`free`], the files and manifest held to [`rules`], then weighed against what the
/// registry holds ([`Registry::beside`]).
///
/// # Errors
/// The parser's sentence, or one naming the member and what to change.
pub fn admit(id: &str, files: &Files, registry: &Registry) -> Result<Manifest, String> {
    free(id, registry)?;
    let m = rules(id, files)?;
    registry.beside(&m)?;
    Ok(m)
}

/// Refuses `m`, written on `held`, where a column of the same name starts or
/// stops counting a percent: a sum stored over it ([`crate::calc`]) would divide
/// it by 100 once more, or no longer, and answer in the same unit as before.
///
/// # Errors
/// The product, the column, both units and what to do.
fn rescaled(held: &Manifest, m: &Manifest) -> Result<(), String> {
    let was = |product: &ProductDecl, column: &ColumnDecl| {
        let was = held.products.iter().find(|p| p.name == product.name)?;
        Some((was.columns.iter().find(|c| c.name == column.name)?).unit)
    };
    for product in &m.products {
        for column in &product.columns {
            let units = [was(product, column).unwrap_or(column.unit), column.unit];
            if units[0] != units[1] && units.contains(&Some(Unit::Percent)) {
                let [was, now] = units.map(|unit| unit.map_or("no unit", Unit::word));
                return Err(format!(
                    "product {}: `{}` states {now}, where the version before states {was}: a sum over it that a view holds would come out 100 times over or under, so serve the new figure as a column of another name",
                    product.name, column.name
                ));
            }
        }
    }
    Ok(())
}

/// Whether `id` is free for a written plugin on this build and launch:
/// no forkable pane's ([`builtin`]), no first-party record's, none the registry boots and none the package
/// reserves.
///
/// # Errors
/// The sentence naming what holds it.
fn free(id: &str, registry: &Registry) -> Result<(), String> {
    if builtin::builtin(id).is_some() {
        return Err(format!(
            "`id` `{id}` is one of Taji's forkable panes: give this plugin an id of its own"
        ));
    }
    if crate::plugin::first_party(id) {
        return Err(format!(
            "`id` `{id}` is a first-party provider's or venue's: give this plugin an id of its own"
        ));
    }
    if registry.boots(id) {
        return Err(format!(
            "`id` `{id}` is a plugin this build or TAJI_PLUGINS holds: give this plugin an id of its own"
        ));
    }
    if let Some(dir) = registry.reserves(id) {
        return Err(format!(
            "`id` `{id}` ships in this Taji's package, at {}: give this plugin an id of its own",
            dir.display()
        ));
    }
    Ok(())
}

/// `files`' manifest, held to the rules its files and manifest answer
/// whatever the registry holds: no part of a path, case folded, one of
/// [`KERNEL_FILES`] or [`TOOL_FILES`]; parsed, naming `id`, refused
/// anything written code may not have (decision 13) and a process
/// plugin's own rules ([`crate::plugin::process_admits`]).
///
/// # Errors
/// The parser's sentence, or one naming the member and what to change.
fn rules(id: &str, files: &Files) -> Result<Manifest, String> {
    for path in files.0.keys() {
        let named = |list: &[&str]| (path.split('/')).any(|p| list.contains(&&*p.to_lowercase()));
        if named(&KERNEL_FILES) {
            return Err(format!(
                "`{path}` is the kernel's own, laid at the check from what the version declares: leave it out"
            ));
        }
        if named(&TOOL_FILES) {
            return Err(format!(
                "`{path}` is a tool's own file, which would steer the kernel's checker or runtime: leave it out"
            ));
        }
    }
    let m = Manifest::try_parse(files.manifest())?;
    if m.id != id {
        return Err(format!(
            "`id` is `{}`; this write is to `{id}`: set `id = \"{id}\"`",
            m.id
        ));
    }
    runtime(&m)?;
    if let Some(verb) = m.verbs.first() {
        return Err(format!(
            "[[kernel.verbs]] `{}`: a written plugin adds no verb; it serves its products, read as `get/{id}.<name>`, so drop the row",
            verb.route
        ));
    }
    if let Some(i) = m.indicators.first() {
        return Err(format!(
            "[[kernel.indicators]] `{}`: a written indicator is posted to `desk/<id>/indicators/write`, so drop the row",
            i.name
        ));
    }
    if !m.skill.is_empty() {
        return Err(
            "`skill`: a written plugin's text would reach the agent with nobody reading it first, so drop `skill`".into(),
        );
    }
    if m.desk_records {
        return Err(
            "`desk_records`: the kernel keeps no folder per desk for a written plugin, so drop `desk_records`".into(),
        );
    }
    if m.notices {
        return Err(
            "`notices`: a written plugin raises no notice in Taji's window, so drop `notices`"
                .into(),
        );
    }
    if !m.grants.desks.is_empty() {
        return Err(
            "[grants] `desks`: a written plugin reads no desk's documents, which an installed plugin is granted only at your consent, so drop `desks`".into(),
        );
    }
    if let Some(field) = m.fields.first() {
        return Err(format!(
            "[[kernel.fields]] `{}`: a written plugin adds no key to the root or a desk; it serves its products, read as `get/{id}.<name>`, so drop the row",
            field.key
        ));
    }
    if let Some(node) = m.nodes.iter().find(|n| n.path.contains('{')) {
        return Err(format!(
            "[[kernel.nodes]] `{}` holds `{{`: a written plugin's node is the one value it sets, so name a path without `{{`",
            node.path
        ));
    }
    if let Some(sidecar) = m.sidecars.first() {
        return Err(format!(
            "[[sidecars]] `{}`: a written plugin runs no helper beside its process, so drop the row",
            sidecar.name
        ));
    }
    if m.orders.is_some() {
        return Err(
            "[orders]: a written plugin proposes no strategy, which only a plugin you consent to may, so drop [orders]".into(),
        );
    }
    if let Some(p) = &m.process {
        if p.start == Start::Boot {
            return Err(
                "[process] `start` `boot`: a written plugin starts at the first call that reads it, so drop `start`".into(),
            );
        }
        if p.children.is_some() {
            return Err(
                "[process.children]: a written plugin asks for no program beside its process, so drop [process.children]".into(),
            );
        }
    }
    pane::admits(&m, files)?;
    if let Some(ui) = &m.ui {
        if let Some(item) = ui.items.first() {
            return Err(format!(
                "[[ui.items]] `{}`: a written plugin adds no items; a [[ui.layers]] row on Taji's renderer draws its product, so drop [[ui.items]]",
                item.id
            ));
        }
        for layer in &ui.layers {
            if layer.renderer.starts_with("ui/") {
                let shape = (m.products.iter())
                    .find(|p| layer.product == format!("{id}.{}", p.name))
                    .and_then(|p| serde_json::to_value(p.shape).ok())
                    .and_then(|shape| shape.as_str().map(str::to_owned))
                    .unwrap_or_default();
                return Err(format!(
                    "[[ui.layers]] `{}` draws with `{}`, a renderer of its own: name Taji's renderer for a {shape} product, or taji.marks with `marks` over its columns",
                    layer.id, layer.renderer
                ));
            }
            if let Some(shader) = &layer.shader {
                return Err(format!(
                    "[[ui.layers]] `{}` declares the shader `{shader}`: drop `shader`, and Taji's renderer draws it",
                    layer.id
                ));
            }
        }
    }
    if let Some(form) = m.link.first()
        && m.sign_in.is_none()
    {
        return Err(format!(
            "[[link]] `{}` links no key without [sign_in]: declare [sign_in] for the key it types, or drop [[link]]",
            form.form
        ));
    }
    if m.sign_in.as_ref().is_some_and(|s| !s.posts.is_empty()) {
        return Err(
            "[sign_in] `posts`: a written source's key rides a `GET` or its `seal` url's `POST` alone, so drop `posts`".into(),
        );
    }
    for source in &m.sources {
        let own = |product: &str| {
            (product.strip_prefix(id))
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| m.products.iter().any(|p| p.name == name))
        };
        if let Some(read) = (source.reads.iter().flatten()).find(|r| !own(&r.product)) {
            let what = if DataProduct::ALL.iter().any(|p| p.wire() == read.product) {
                "a core hub product".to_owned()
            } else {
                format!("no [[products]] row of `{id}`'s")
            };
            return Err(format!(
                "[[sources]] `{}` reads `{}`, {what}: a written source serves its own [[products]] alone, as `{id}.<name>`",
                source.id, read.product
            ));
        }
    }
    reached(&m)?;
    package_json(files, &m)?;
    crate::plugin::process_admits(&m)?;
    Ok(m)
}

/// `m`'s `[process]` one of Python's or Bun's, `run[0]` its language's
/// script, and Python's packages declared, not locked; or none, beside a pane.
fn runtime(m: &Manifest) -> Result<(), String> {
    if m.process.is_none() && pane::declares(m) {
        return Ok(());
    }
    let decl = m
        .process
        .as_ref()
        .filter(|p| p.python.is_some() || p.bun.is_some());
    let Some(decl) = decl else {
        return Err("[process.python] or [process.bun]: a written plugin runs on one, or draws a pane alone, and this one does neither, so declare `[process]` with `run = [\"main.py\"]` and `[process.python]`, or `run = [\"main.ts\"]` and `[process.bun]`, or drop `[process]` and declare [[ui.panes]]".into());
    };
    if let Some(python) = &decl.python {
        if !decl.run[0].ends_with(".py") {
            return Err(format!(
                "[process.python] runs a `.py` script; `run[0]` is `{}`: name the script, as `run = [\"main.py\"]`",
                decl.run[0]
            ));
        }
        if let Some(lock) = &python.lock {
            return Err(format!(
                "[process.python] `lock` `{lock}`: the kernel resolves a written plugin's lock, so declare its `packages` and drop `lock`"
            ));
        }
    }
    Ok(())
}

/// Each host `m` reaches named by DNS, no wildcard and no address but, in a
/// debug build, a loopback `ip:port` (decision 14), each held to the
/// proxy's and the relay's rules.
fn reached(m: &Manifest) -> Result<(), String> {
    let signed = m.sign_in.iter().flat_map(|s| s.hosts.iter());
    let entries = (m.grants.net.hosts.iter().map(|h| ("[grants.net]", h)))
        .chain(signed.map(|h| ("[sign_in]", h)));
    for (table, entry) in entries {
        if entry.contains('*') {
            return Err(format!(
                "{table} `hosts` holds `{entry}`, a wildcard: name each host it reaches, as `api.example.com`"
            ));
        }
    }
    taji_host::addressless(m)?;
    taji_host::proxy::Hosts::parse(&m.grants.net.hosts)?;
    if let Some(s) = &m.sign_in {
        taji_host::proxy::Hosts::sign_in(&s.hosts)?;
    }
    Ok(())
}

/// A `package.json`, beside the manifest alone and, under
/// `[process.python]`, beside a pane alone, its packages the pane's; holding
/// [`PACKAGE_MEMBERS`] alone, its `dependencies` each a registry name and a
/// semver range; beside a pane, none that Taji serves every pane (`react`,
/// `react-dom`, `@taji/…`).
fn package_json(files: &Files, m: &Manifest) -> Result<(), String> {
    let python = m.process.as_ref().is_some_and(|p| p.python.is_some()) && !pane::declares(m);
    let named = (files.0.iter()).filter(|(path, _)| {
        (path.rsplit('/').next()).is_some_and(|name| name.eq_ignore_ascii_case("package.json"))
    });
    for (path, text) in named {
        if python {
            return Err(format!(
                "`{path}` declares npm packages, which a [process.python] plugin lays for a pane alone: declare its packages in [process.python] `packages` and leave `{path}` out"
            ));
        }
        if path != "package.json" {
            return Err(format!(
                "`{path}`: a written plugin's one package.json is `package.json`, beside taji-plugin.toml, so move its `dependencies` there"
            ));
        }
        let json: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| format!("`package.json` is no JSON: {e}: write it as `{{\"dependencies\": {{\"left-pad\": \"^1.3.0\"}}}}`"))?;
        let Some(members) = json.as_object() else {
            return Err("`package.json` is no JSON object: write it as `{\"dependencies\": {\"left-pad\": \"^1.3.0\"}}`".into());
        };
        if let Some(member) = members
            .keys()
            .find(|k| !PACKAGE_MEMBERS.contains(&k.as_str()))
        {
            return Err(format!(
                "`package.json` holds `{member}`: a written plugin's holds `name`, `version`, `private`, `type`, `description` and `dependencies` alone, so drop `{member}`"
            ));
        }
        let Some(dependencies) = members.get("dependencies") else {
            continue;
        };
        let Some(dependencies) = dependencies.as_object() else {
            return Err("`package.json`'s `dependencies` is no object: map each package to its range, as `{\"left-pad\": \"^1.3.0\"}`".into());
        };
        for (name, range) in dependencies {
            let served = name == "react" || name == "react-dom" || name.starts_with("@taji/");
            if served && pane::declares(m) {
                return Err(format!(
                    "Taji serves {name} to every pane: remove it from package.json"
                ));
            }
            if !npm_name(name) {
                return Err(format!(
                    "`package.json`'s `dependencies` names `{name}`, no npm registry name: name each package as npm lists it, as `left-pad` or `@scope/name`"
                ));
            }
            if !range.as_str().is_some_and(semver_range) {
                return Err(format!(
                    "`package.json`'s `dependencies` gives `{name}` {range}, no registry semver range: give one, as `^1.3.0`"
                ));
            }
        }
    }
    Ok(())
}

/// An npm registry name, `name` or `@scope/name`, each part of ASCII
/// letters, digits and `-._~`, not led by `.` or `_`; 214 bytes at most.
/// Capitals stay admitted: the registry still serves names published
/// before it refused them, as `JSONStream`.
fn npm_name(name: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with(['.', '_'])
            && (p.bytes()).all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    };
    name.len() <= 214
        && match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(s, n)| part(s) && part(n)),
            None => part(name),
        }
}

/// node-semver's range grammar: comparator sets joined by `||`, each a
/// hyphen range (`1.2 - 1.4`) or comparators (`>=1 <2`, `^1.2.0`, `~1.2`,
/// `1.x`, `*`); no tag, path, URL or protocol.
fn semver_range(range: &str) -> bool {
    range.split("||").all(|set| {
        let set = set.trim();
        match set.split_once(" - ") {
            Some((low, high)) => partial(low.trim()) && partial(high.trim()),
            None => {
                let mut rest = set;
                loop {
                    rest = rest.trim_start();
                    if rest.is_empty() {
                        return true;
                    }
                    let op = [">=", "<=", "~>", ">", "<", "=", "~", "^"]
                        .into_iter()
                        .find(|op| rest.starts_with(op));
                    rest = rest[op.map_or(0, str::len)..].trim_start();
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    if !partial(&rest[..end]) {
                        return false;
                    }
                    rest = &rest[end..];
                }
            }
        }
    })
}

/// node-semver's partial version: `v`, then one to three of a number, `x`,
/// `X` or `*` joined by `.`; a full one may carry `-pre` and `+build`.
fn partial(version: &str) -> bool {
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let (core, tail) = (version.find(['-', '+'])).map_or((version, ""), |at| version.split_at(at));
    let numbers: Vec<&str> = core.split('.').collect();
    let number = |n: &&str| {
        matches!(*n, "x" | "X" | "*")
            || (!n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && (*n == "0" || !n.starts_with('0')))
    };
    if !(1..=3).contains(&numbers.len()) || !numbers.iter().all(number) {
        return false;
    }
    if tail.is_empty() {
        return true;
    }
    let (pre, build) = match tail.strip_prefix('-') {
        Some(rest) => match rest.split_once('+') {
            Some((pre, build)) => (Some(pre), Some(build)),
            None => (Some(rest), None),
        },
        None => (None, tail.strip_prefix('+')),
    };
    let parts = |p: &str| {
        (p.split('.')).all(|part| {
            !part.is_empty() && (part.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    };
    numbers.len() == 3 && pre.is_none_or(parts) && build.is_none_or(parts)
}

/// Why a write's [`check`] stopped before its report: nothing is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// 503 `network`: [`unreached`]'s sentence.
    Network(String),
    /// 500 `checker`: why a checker, or what lays it, could not run.
    Checker(String),
}

impl Halt {
    fn reply(self) -> Reply {
        match self {
            Self::Network(why) => Reply::refusal(Code::Network, why),
            Self::Checker(why) => Reply::refusal(Code::Checker, why),
        }
    }
}

/// Decision 5's offline sentence: `id`'s write needed `host`, its registry,
/// to lay `what` (`its packages`, `the Python checkers` or `the TypeScript
/// checkers`), and could not reach it.
#[must_use]
pub fn unreached(id: &str, what: &str, host: &str) -> String {
    format!(
        "{id} needs the network once, to lay {what}: {host} could not be reached. Nothing was stored."
    )
}

/// What a write's check found, a line a step, and each checker's finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginReport")]
pub struct Report {
    /// `packages`; once it passed, a pane's `pane`, `lint` and `types`, said together; then, once each passes, the fixture steps a backend runs (`manifest`, `hello`, `rows`, `determinism`, `prefix`, `read`), a source's `manifest` and `hello`, or a pane's with no `[process]`, `manifest`.
    pub lines: Vec<ReportLine>,
    /// Every finding of a pane's transform, the linter and the type checker, at its place in the author's files.
    pub diagnostics: Vec<ReportDiagnostic>,
}

/// One step of a write's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginReportLine")]
pub struct ReportLine {
    /// Its name: `packages`, `pane`, `lint`, `types`, or a fixture step's.
    pub step: String,
    /// What the step made of the files.
    pub state: ReportState,
    /// What it found; for a failing fixture step, `<why> — <fix>`.
    pub text: String,
}

/// A step's outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "PluginReportState")]
pub enum ReportState {
    /// Passed.
    Ok,
    /// Refused: the write stores nothing.
    Fail,
    /// Not proven, and not refused: a step `strict` does not hold.
    Skip,
}

/// One finding of a checker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginDiagnostic")]
pub struct ReportDiagnostic {
    /// Its path among the author's files.
    pub file: String,
    /// From 1; 0 for a `files` finding, which names the file alone.
    pub line: u32,
    /// From 1; 0 for a `files` finding.
    pub column: u32,
    /// The checker's own name for it: ruff's code (`F401`), ty's rule (`import-not-found`), tsc's (`TS2322`), Biome's (`lint/correctness/noSelfAssign`); a pane's transform's `transform` (a syntax error), or `files` (a source not flat in `ui/`, or two that are one module).
    pub rule: String,
    /// The checker's sentence.
    pub message: String,
}

impl Report {
    fn said(&mut self, step: &str, state: ReportState, text: impl Into<String>) {
        self.lines.push(ReportLine {
            step: step.into(),
            state,
            text: text.into(),
        });
    }

    /// The first failing step's 422 `reason`, `<step>: <why>`, and its `fix`.
    fn failed(&self) -> Option<(String, String)> {
        let line = self.lines.iter().find(|l| l.state == ReportState::Fail)?;
        let (why, fix) = match (line.text.rsplit_once(" — "), line.step.as_str()) {
            (Some((why, fix)), _) => (why, fix),
            (None, "packages") => (
                line.text.as_str(),
                "declare packages the registry holds, at versions in range, each with a binary wheel or package for this machine",
            ),
            (None, "pane" | "lint" | "types") => (
                line.text.as_str(),
                "change each file at the line its diagnostic names",
            ),
            (None, _) => (
                line.text.as_str(),
                "make the code and its fixtures pass this step, as its line says",
            ),
        };
        Some((format!("{}: {why}", line.step), fix.into()))
    }

    /// `plugin_check`'s line kept as a step's; a figure, judged by no step, is not.
    fn kept(&mut self, line: &crate::plugin_check::Line) {
        use crate::plugin_check::State;
        let state = match line.state {
            State::Pass => ReportState::Ok,
            State::Fail => ReportState::Fail,
            State::Skip => ReportState::Skip,
            State::Figure => return,
        };
        self.said(&line.step, state, line.text.clone());
    }
}

/// What a version declares for one environment: Python's packages (a
/// source's `certifi` among them), or `package.json`'s `dependencies`.
#[derive(Debug, PartialEq, Eq)]
enum Declared {
    Python(Vec<String>),
    Npm(BTreeMap<String, String>),
}

impl Declared {
    /// `dir`'s, whose manifest is `m`, an environment each: Python's where it
    /// runs on Python, then npm's where it runs on Bun or draws a pane.
    fn of(m: &Manifest, dir: &Path) -> Vec<Self> {
        let python = m.process.as_ref().is_some_and(|p| p.python.is_some());
        let mut all = Vec::new();
        if python {
            all.push(Self::Python(python::packages(m)));
        }
        if python && !pane::declares(m) {
            return all;
        }
        let package: Option<serde_json::Value> = std::fs::read(dir.join("package.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let dependencies = (package.as_ref())
            .and_then(|p| p["dependencies"].as_object())
            .into_iter()
            .flatten()
            .filter_map(|(name, range)| Some((name.clone(), range.as_str()?.to_string())))
            .collect();
        all.push(Self::Npm(dependencies));
        all
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Python(packages) => packages.is_empty(),
            Self::Npm(dependencies) => dependencies.is_empty(),
        }
    }

    /// The lock the kernel writes beside the author's files.
    fn lock(&self) -> &'static str {
        match self {
            Self::Python(_) => LOCKS[0],
            Self::Npm(_) => LOCKS[1],
        }
    }

    /// `head`'s lock where `head` declares the same, beside its files.
    fn heads_lock(&self, head: &Path) -> Option<Vec<u8>> {
        let text = std::fs::read_to_string(head.join(MANIFEST)).ok()?;
        let m = Manifest::try_parse(&text).ok()?;
        (Self::of(&m, head).contains(self))
            .then(|| std::fs::read(head.join(self.lock()).as_path()).ok())
            .flatten()
    }
}

/// A directory of the kernel's own, removed with its parent where that then
/// holds nothing but its runs' `run/` ([`crate::install::vacated`]), when
/// dropped unless [kept](Self::keep).
struct Scratch(Option<PathBuf>);

impl Scratch {
    fn path(&self) -> &Path {
        self.0
            .as_deref()
            .expect("a scratch is held until kept or dropped")
    }

    /// Its path, no longer removed.
    fn keep(mut self) -> PathBuf {
        self.0.take().expect("a scratch is kept once")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(&dir);
            if let Some(home) = dir.parent() {
                crate::install::vacated(home);
            }
        }
    }
}

/// A write's check on an id, marked on the registry until dropped: the id's
/// products' readiness reads `checking` meanwhile (Fault1), each change
/// framed.
pub(crate) struct Checking<'a> {
    registry: &'a Registry,
    id: String,
}

impl<'a> Checking<'a> {
    /// `id` checking version `n`.
    pub(crate) fn on(registry: &'a Registry, id: &str, n: u32) -> Self {
        registry.checking(id, Some(n));
        Self {
            registry,
            id: id.to_string(),
        }
    }
}

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        self.registry.checking(&self.id, None);
    }
}

/// `dir`'s version of a written plugin, whose manifest is `m`, checked as
/// its write is (decisions 5, 8, 9): `lint` and `types` together once
/// `packages` passed, the fixture steps once both pass. `packages`, for
/// Python's environment where it runs on Python and npm's where it runs on
/// Bun or draws a pane, both for a pane beside a Python backend: the
/// language's checkers' environment laid; the lock of what it declares
/// resolved, or `head`'s, the head version's directory,
/// where that declares the same; that lock written into `dir`, and its
/// environment laid, linked from `dir` as `node_modules` for npm.
/// `lint` and `types`: each environment's checkers ([`lint::python`],
/// [`lint::typescript`]) over `dir` against it, their findings as one; beside
/// them, a pane's `pane`, its sources bundled with npm's packages
/// ([`pane::transformed`]) and, once every step passed, kept in `dir`'s
/// `.pane/`. The plugin's own lay, resolve and
/// checkers are kept in `<state>/plugins/<id>/run`, a lay of the checkers'
/// environment in `<state>/run` ([`Runs`]). Then `plugin_check`'s report on
/// `dir`, `strict`, over the kernel's fixtures laid on its own: a backend's
/// fixture steps through `read`, a source's (`net.hosts` or `[sign_in]`) `hello` alone.
/// Registry runs reach their registry through `host.resolve`, each under
/// the sandbox gate for a process with a proxy, asked only where one runs;
/// the rest reaches no network, under the gate for a process without.
/// Blocking: the caller's thread is the check's.
///
/// # Errors
/// [`Halt::Network`] where a registry was not reached; [`Halt::Checker`]
/// where the runtime, a sandbox gate (its sentence), a checker or its lay failed, naming why.
pub fn check(host: &Host, m: &Manifest, dir: &Path, head: Option<&Path>) -> Result<Report, Halt> {
    let mut report = Report {
        lines: Vec::new(),
        diagnostics: Vec::new(),
    };
    let work = beside(dir, "work").map_err(Halt::Checker)?;
    let runs = Runs::new(
        Arc::new(Log::new(work.path().join("log"))),
        host.state.join("plugins").join(&m.id).join("run"),
    );
    let Some(envs) = packages(host, m, dir, head, work.path(), &runs, &mut report)? else {
        return Ok(report);
    };
    let npm = (envs.iter()).find(|e| matches!(e.declared, Declared::Npm(_)));
    let (gate, runs) = (&(host.gate)(false), &runs);
    // The transform and each language's checkers at once, as a write's budget needs; `.pane/` after, as the checkers' copy walks `dir`.
    let (found, transformed) = std::thread::scope(|s| {
        let transformed = pane::declares(m).then(|| {
            let own = npm.and_then(|e| e.own.as_deref());
            s.spawn(move || pane::transformed(dir, own, gate, runs))
        });
        let checked: Vec<_> = (envs.iter())
            .map(|e| {
                s.spawn(move || match e.declared {
                    Declared::Python(_) => {
                        host.python.as_ref().map_err(Clone::clone).and_then(|rt| {
                            lint::python(rt, &e.checkers, e.own.as_deref(), dir, gate, runs)
                        })
                    }
                    Declared::Npm(_) => {
                        lint::typescript(&e.checkers, e.own.as_deref(), dir, gate, runs)
                    }
                })
            })
            .collect();
        fn joined<T>(t: std::thread::ScopedJoinHandle<'_, T>) -> T {
            t.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        }
        let found: Result<Vec<_>, String> = (checked.into_iter().map(joined))
            .collect::<Result<Vec<Vec<_>>, _>>()
            .map(|all| all.into_iter().flatten().collect());
        (found, transformed.map(joined))
    });
    let found = found.map_err(Halt::Checker)?;
    let (bundle, found): (_, Vec<_>) = match transformed.transpose().map_err(Halt::Checker)? {
        Some((bundle, errors)) => (Some(bundle), errors.into_iter().chain(found).collect()),
        None => (None, found),
    };
    let steps = bundle.as_ref().map(|_| Step::Pane).into_iter();
    for step in steps.chain([Step::Lint, Step::Types]) {
        match found.iter().find(|d| d.step == step) {
            None => report.said(step.name(), ReportState::Ok, ""),
            Some(d) => report.said(
                step.name(),
                ReportState::Fail,
                format!(
                    "{}:{}:{} {}: {}",
                    d.file, d.line, d.column, d.rule, d.message
                ),
            ),
        }
    }
    report.diagnostics = (found.into_iter())
        .map(|d| ReportDiagnostic {
            file: d.file,
            line: d.line,
            column: d.column,
            rule: d.rule,
            message: d.message,
        })
        .collect();
    if !report.diagnostics.is_empty() {
        return Ok(report);
    }
    if let Some(bundle) = bundle.flatten() {
        pane::keep(dir, &bundle).map_err(Halt::Checker)?;
    }
    let with = match fixture_steps(m, dir, work.path().join("out"), host.state.clone()) {
        Ok(with) => with,
        Err(line) => {
            report.kept(&crate::plugin_check::Line::said(&line));
            return Ok(report);
        }
    };
    for line in &crate::plugin_check::report(dir, &with).lines {
        report.kept(line);
    }
    Ok(report)
}

/// What [`check`] runs `plugin_check` on for `dir`'s version, whose manifest
/// is `m`: `strict`, under `Kind::Written`, writing under `out` and laying
/// under `state`; a backend on the kernel's fixtures over its own, a source
/// (`net.hosts` or `[sign_in]`) on `hello` alone, a pane with no `[process]`
/// on `manifest` alone.
///
/// # Errors
/// The `rows` line where `m` reads a product no fixture holds.
fn fixture_steps(
    m: &Manifest,
    dir: &Path,
    out: PathBuf,
    state: PathBuf,
) -> Result<crate::plugin_check::With, String> {
    let source = m.reaches();
    let fixtures = if source || m.process.is_none() {
        None
    } else {
        Some(crate::plugin_check::with(dir, m)?)
    };
    Ok(crate::plugin_check::With {
        fixtures,
        strict: true,
        upto: if source {
            crate::plugin_check::Upto::Hello
        } else {
            crate::plugin_check::Upto::Read
        },
        // Numbered at its store, after this check.
        kind: taji_host::Kind::Written { version: 0 },
        out: Some(out),
        state: Some(state),
    })
}

/// One environment a check laid: what the version declares for it, its
/// language's checkers, and the version's own where it declares any.
struct Env {
    declared: Declared,
    checkers: PathBuf,
    own: Option<PathBuf>,
}

/// The check's `packages` step: each environment's checkers and the
/// version's own, laid, each lock written into `dir` (module doc of
/// [`check`]), the version's runs in `runs`; one line, each environment's
/// said after its declaration's name where there are two. `None` where the
/// step failed, its line said in `report`.
fn packages(
    host: &Host,
    m: &Manifest,
    dir: &Path,
    head: Option<&Path>,
    work: &Path,
    runs: &Runs,
    report: &mut Report,
) -> Result<Option<Vec<Env>>, Halt> {
    let all = Declared::of(m, dir);
    let two = all.len() > 1;
    let (mut envs, mut said) = (Vec::new(), Vec::new());
    for declared in all {
        let name = match declared {
            _ if !two => "",
            Declared::Python(_) => "[process.python] `packages`: ",
            Declared::Npm(_) => "`package.json`: ",
        };
        match laid(host, &m.id, declared, dir, head, work, runs)? {
            Ok((env, text)) => {
                said.push(format!("{name}{text}"));
                envs.push(env);
            }
            Err(why) => {
                report.said("packages", ReportState::Fail, format!("{name}{why}"));
                return Ok(None);
            }
        }
    }
    report.said("packages", ReportState::Ok, said.join("; "));
    Ok(Some(envs))
}

/// One environment of [`packages`]: `declared`'s checkers laid, then its
/// lock resolved, or `head`'s where that declares the same, written into
/// `dir` and laid, linked from `dir` as `node_modules` for npm; and what the
/// step says of it. `Err` the step's failing line.
fn laid(
    host: &Host,
    id: &str,
    declared: Declared,
    dir: &Path,
    head: Option<&Path>,
    work: &Path,
    runs: &Runs,
) -> Result<Result<(Env, &'static str), String>, Halt> {
    // Asked where a registry run is about to happen, as each runs behind a proxy.
    let networked = || (host.gate)(true);
    let checkers_runs = Runs::new(runs.log().clone(), host.state.join("run"));
    let runtime = || {
        host.python
            .as_ref()
            .map_err(|why| Halt::Checker(why.clone()))
    };
    let (resolve, state) = (host.resolve, host.state.as_path());
    // `lock` written to `lock_file` and its environment laid in `runs`, the checkers' as the version's.
    let lay = |lock_file: &Path, lock: &[u8], runs: &Runs| -> Result<Result<PathBuf, Fail>, Halt> {
        std::fs::write(lock_file, lock)
            .map_err(|e| Halt::Checker(format!("{}: {e}", lock_file.display())))?;
        Ok(match &declared {
            Declared::Python(_) => crate::block_on(python::environment(
                runtime()?,
                lock_file,
                state,
                resolve,
                networked,
                runs,
            )),
            Declared::Npm(_) => {
                crate::block_on(npm::environment(lock_file, state, resolve, networked, runs))
            }
        })
    };
    let (what, lock) = match &declared {
        Declared::Python(_) => ("the Python checkers", taji_python::CHECKERS),
        Declared::Npm(_) => ("the TypeScript checkers", lint::TYPESCRIPT_CHECKERS),
    };
    let checkers_lock = work.join(format!("checkers-{}", declared.lock()));
    let checkers = match lay(&checkers_lock, lock.as_bytes(), &checkers_runs)? {
        Ok(checkers) => checkers,
        Err(fail) => {
            let why = tool(id, what, fail)?;
            return Err(Halt::Checker(format!("{what} were not laid: {why}")));
        }
    };
    if declared.is_empty() {
        return Ok(Ok((
            Env {
                declared,
                checkers,
                own: None,
            },
            "none declared",
        )));
    }
    let (bytes, said) = match head.and_then(|head| declared.heads_lock(head)) {
        Some(bytes) => (
            Ok(bytes),
            "the head's lock, resolved for the same declaration",
        ),
        None => {
            let backend = networked().map_err(Halt::Checker)?;
            let resolved = match &declared {
                Declared::Python(packages) => crate::block_on(python::resolve(
                    runtime()?,
                    packages,
                    work,
                    resolve,
                    backend,
                    runs,
                )),
                Declared::Npm(dependencies) => {
                    crate::block_on(npm::resolve(dependencies, work, resolve, backend, runs))
                }
            };
            (resolved, "resolved")
        }
    };
    let laid = match bytes {
        Ok(bytes) => lay(&dir.join(declared.lock()), &bytes, runs)?,
        Err(fail) => Err(fail),
    };
    let own = match laid {
        Ok(own) => own,
        Err(fail) => return Ok(Err(tool(id, "its packages", fail)?)),
    };
    if let Declared::Npm(_) = declared {
        npm::link(dir, &own).map_err(|e| Halt::Checker(format!("{}: {e}", dir.display())))?;
    }
    Ok(Ok((
        Env {
            declared,
            checkers,
            own: Some(own),
        },
        said,
    )))
}

/// A registry run's [`Fail::Tool`] line; [`Halt::Network`] for `id`'s lay of
/// `what` where its registry was not reached.
fn tool(id: &str, what: &str, fail: Fail) -> Result<String, Halt> {
    match fail {
        Fail::Unreached { host, .. } => Err(Halt::Network(unreached(id, what, &host))),
        Fail::Tool(why) => Ok(why),
        Fail::Gate(why) => Err(Halt::Checker(why)),
    }
}

/// A new `<prefix>-<random>` beside `dir`, a [`Scratch`].
fn beside(dir: &Path, prefix: &'static str) -> Result<Scratch, String> {
    let at = dir.with_file_name(format!(
        "{prefix}-{}",
        taji_types::ids::mint(prefix).simple()
    ));
    std::fs::create_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(Scratch(Some(at)))
}

/// One above every number `written` records and every numbered directory
/// in `home`; `None` past `u32::MAX`.
fn next(home: &Path, written: Option<&Written>) -> Option<u32> {
    let laid = (std::fs::read_dir(home).into_iter().flatten().flatten())
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    let recorded = written
        .into_iter()
        .flat_map(|w| w.versions.iter().map(|v| v.n));
    laid.chain(recorded).max().unwrap_or(0).checked_add(1)
}

/// Where a write's files stand before its check: the head's own, or laid to be checked.
enum Laid {
    /// The head, numbered so, whose files they are: nothing to store.
    Head(u32),
    /// `check-<random>/`, holding them.
    Check(Scratch),
}

impl Installed {
    /// `files`, whose manifest is `m`, stored as `id`'s next version and
    /// recorded, unchecked; answers its number, or the head's where the
    /// files are the head's. The caller holds `busy` for `id`.
    ///
    /// # Errors
    /// [`Self::laid`]'s; [`Self::kept`]'s.
    #[cfg(test)]
    pub fn store(
        &self,
        id: &str,
        files: &Files,
        m: &Manifest,
        note: &str,
        from: Option<&str>,
    ) -> Result<u32, Reply> {
        match self.laid(id, files, from)? {
            Laid::Head(n) => Ok(n),
            Laid::Check(check) => self.kept(id, check, files, m, note, from),
        }
    }

    /// `files`, taken `from`, laid in `<state dir>/plugins/<id>/check-<random>/`,
    /// unless they are the head's and `from` is none or the Taji pane version
    /// the fork was last taken from: a re-base of the head's files still
    /// stores a version recording its `from`.
    ///
    /// # Errors
    /// [`Self::writable`]'s; [`Self::scratch`]'s.
    fn laid(&self, id: &str, files: &Files, from: Option<&str>) -> Result<Laid, Reply> {
        self.writable(id)?;
        let w = self.written(id);
        let head = (w.as_ref()).and_then(|w| w.versions.last().map(|v| (v.n, v.sha256.clone())));
        let taken = (w.as_ref())
            .and_then(|w| w.upstream())
            .map(|(_, up)| up.from);
        if let Some((n, sha256)) = head
            && sha256 == files.sha256()
            && (from.is_none() || from == taken.as_deref())
        {
            return Ok(Laid::Head(n));
        }
        self.scratch(id, files).map(Laid::Check)
    }

    /// Whether a write may store under `id`.
    ///
    /// # Errors
    /// [`Self::readable`]'s; 409 `manifest` for an installed plugin's id.
    fn writable(&self, id: &str) -> Result<(), Reply> {
        self.readable()?;
        if lock(&self.records)
            .get(id)
            .is_some_and(|r| r.written.is_none())
        {
            return Err(Reply::refusal(
                Code::Manifest,
                format!("`id` `{id}` is an installed plugin's: give this plugin an id of its own"),
            ));
        }
        Ok(())
    }

    /// `files` laid in `<state dir>/plugins/<id>/check-<random>/`.
    ///
    /// # Errors
    /// 500 `io`, nothing laid.
    fn scratch(&self, id: &str, files: &Files) -> Result<Scratch, Reply> {
        let home = self.host.state.join("plugins").join(id);
        let check = Scratch(Some(
            home.join(format!("check-{}", taji_types::ids::mint("check").simple())),
        ));
        files
            .lay(check.path())
            .map_err(|e| Reply::refusal(Code::Io, format!("{}: {e}", check.path().display())))?;
        Ok(check)
    }

    /// The number `id`'s next stored version takes ([`next`]).
    ///
    /// # Errors
    /// 500 `io` past [`u32::MAX`].
    fn numbered(&self, id: &str) -> Result<u32, Reply> {
        let written = lock(&self.records).get(id).and_then(|r| r.written.clone());
        let home = self.host.state.join("plugins").join(id);
        next(&home, written.as_ref()).ok_or_else(|| {
            Reply::refusal(
                Code::Io,
                format!("{}: no version number follows {}", home.display(), u32::MAX),
            )
        })
    }

    /// `check`, holding `files` whose manifest is `m`, renamed to `id`'s
    /// next version and recorded; answers its number. A new id is recorded
    /// enabled, following its head, none seated. Stores of other ids may run beside it.
    ///
    /// # Errors
    /// 500 `io`, nothing stored.
    fn kept(
        &self,
        id: &str,
        check: Scratch,
        files: &Files,
        m: &Manifest,
        note: &str,
        from: Option<&str>,
    ) -> Result<u32, Reply> {
        let n = self.numbered(id)?;
        let dir = self.host.state.join("plugins").join(id).join(n.to_string());
        std::fs::rename(check.path(), &dir)
            .map_err(|e| Reply::refusal(Code::Io, format!("{}: {e}", dir.display())))?;
        check.keep();
        let sha256 = files.sha256();
        let version = Version {
            n,
            sha256: sha256.clone(),
            note: note.to_string(),
            at_utc: taji_types::clock::now().as_second(),
            hosts: hosts(m),
            from: from.map(str::to_string),
        };
        let record = lock(&self.records).get(id).cloned();
        let mut r = record.unwrap_or_else(|| Record {
            version: String::new(),
            publisher: String::new(),
            sha256: String::new(),
            lines: Vec::new(),
            enabled: true,
            written: None,
            bundled: false,
        });
        r.version = n.to_string();
        r.sha256 = sha256;
        (r.written.get_or_insert_with(|| Written {
            versions: Vec::new(),
            seated: None,
            follow: true,
            served: None,
        }))
        .versions
        .push(version);
        self.keep_with(|records| {
            records.insert(id.to_string(), r);
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&dir);
        })?;
        Ok(n)
    }

    /// `id`'s version `n`, read off its directory.
    ///
    /// # Errors
    /// 404 `version` for a version `id`'s record does not hold; 500 `io`.
    pub fn version(&self, id: &str, n: u32) -> Result<Files, Reply> {
        let held = (lock(&self.records).get(id))
            .and_then(|r| r.written.as_ref())
            .is_some_and(|w| w.versions.iter().any(|v| v.n == n));
        if !held {
            return Err(no_version(id, n));
        }
        Files::read(&self.dir(id, n)).map_err(|why| Reply::refusal(Code::Io, why))
    }

    /// `<state dir>/plugins/<id>/<n>/`.
    fn dir(&self, id: &str, n: u32) -> PathBuf {
        self.host.state.join("plugins").join(id).join(n.to_string())
    }

    /// `id`'s version `n`'s files, held to those its write stored.
    ///
    /// # Errors
    /// [`Self::version`]'s; 409 `manifest` for files that are not the
    /// version's record's.
    fn stored(&self, id: &str, n: u32) -> Result<Files, Reply> {
        let files = self.version(id, n)?;
        let stored = (self.written(id).into_iter())
            .flat_map(|w| w.versions)
            .any(|v| v.n == n && v.sha256 == files.sha256());
        if !stored {
            return Err(Reply::refusal(
                Code::Manifest,
                format!(
                    "{}: its files are not those {id}@{n} was written with: write them again as a new version",
                    self.dir(id, n).display()
                ),
            ));
        }
        Ok(files)
    }

    /// `id`'s version `n`'s manifest, its files [`Self::stored`] and held
    /// to [`admit`], as a write holds them.
    ///
    /// # Errors
    /// [`Self::stored`]'s; 409 `manifest` for a manifest [`admit`] refuses.
    fn admitted(&self, id: &str, n: u32) -> Result<Manifest, Reply> {
        let files = self.stored(id, n)?;
        admit(id, &files, &self.registry).map_err(|why| Reply::refusal(Code::Manifest, why))
    }

    /// A launch's seat of written record `r`'s version `n`, its process
    /// idle, `added` against the version that last started.
    ///
    /// # Errors
    /// [`Held::Refused`] where this host or launch refuses it: the sandbox
    /// gate's sentence for a process with a network grant or without, as the
    /// version's manifest [`reaches`](Manifest::reaches), the runtime's where
    /// this host lacks it, an id [`free`] refuses, or [`Self::seat`]'s;
    /// [`Held::Stale`] where the version itself no longer loads
    /// ([`Self::stored`]'s, [`rules`]', [`Self::loaded`]'s).
    pub(crate) fn boot(&self, id: &str, r: &Record, n: u32) -> Result<(), Held> {
        let stale = |reply: Reply| Held::Stale {
            version: n,
            why: reason(&reply),
        };
        free(id, &self.registry).map_err(Held::Refused)?;
        let files = self.stored(id, n).map_err(stale)?;
        let m = rules(id, &files).map_err(|why| Held::Stale { version: n, why })?;
        (self.host.gate)(m.reaches()).map_err(Held::Refused)?;
        self.hosted(&m, &files).map_err(Held::Refused)?;
        self.runnable(&m).map_err(Held::Refused)?;
        let (dir, made) = self.loaded(id, n, m).map_err(stale)?;
        let added = r.written.as_ref().map_or_else(Vec::new, |w| w.added(n));
        (self.seat(&dir, r, made, added))
            .map(drop)
            .map_err(|reply| Held::Refused(reason(&reply)))
    }

    /// Whether this host's sandbox runs what `m` and `files` declare: one that runs no Bun
    /// ([`taji_host::sandbox::NO_BUN`]) takes no TypeScript backend and no npm package.
    ///
    /// # Errors
    /// A sentence naming what to change.
    fn hosted(&self, m: &Manifest, files: &Files) -> Result<(), String> {
        let Ok(backend) = (self.host.gate)(false) else {
            return Ok(());
        };
        if backend.runs_bun().is_ok() {
            return Ok(());
        }
        if m.process.as_ref().is_some_and(|p| p.bun.is_some()) {
            return Err("[process.bun]: Windows' process isolation runs no TypeScript backend (oven-sh/bun#48581), so write it on Python: `run = [\"main.py\"]` and `[process.python]`".into());
        }
        let package = (files.0.get("package.json"))
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        let declared = (package.as_ref())
            .and_then(|p| p["dependencies"].as_object())
            .and_then(|d| d.keys().next());
        match declared {
            Some(name) => Err(format!(
                "`package.json` declares `{name}`: Windows' process isolation lays no npm package (oven-sh/bun#48581), so drop its `dependencies`; a pane imports `react` and `@taji/plugin` without them"
            )),
            None => Ok(()),
        }
    }

    /// Whether this host has the runtime `m`'s `[process]` runs on: Taji's
    /// Python, or its Bun.
    ///
    /// # Errors
    /// That runtime's sentence where this host lacks it.
    fn runnable(&self, m: &Manifest) -> Result<(), String> {
        match m.process.as_ref() {
            Some(p) if p.python.is_some() => {
                self.host.python.as_ref().map(drop).map_err(Clone::clone)
            }
            Some(p) if p.bun.is_some() => taji_host::Bun::taji().map(drop),
            _ => Ok(()),
        }
    }

    /// `id`'s version `n`, whose manifest is `m`, idle, loaded off its
    /// directory as `Kind::Written`, and that directory.
    ///
    /// # Errors
    /// 409 `manifest`.
    fn loaded(&self, id: &str, n: u32, m: Manifest) -> Result<(PathBuf, Made), Reply> {
        let dir = self.dir(id, n);
        let made = self.made(&dir, m, taji_host::Kind::Written { version: n })?;
        Ok((dir, made))
    }

    /// `id`'s version `n`, whose manifest is `m`, started and seated as
    /// record `r`'s, `added` against the version that last started, which
    /// `r` then records it as; answers what it replaces, for the caller to
    /// stop, and `added`.
    ///
    /// # Errors
    /// [`Self::loaded`]'s; [`Self::start_and_seat`]'s, `r` unchanged.
    async fn start(
        &self,
        id: &str,
        r: &mut Record,
        n: u32,
        m: Manifest,
    ) -> Result<(Option<taji_host::Process>, Vec<String>), Reply> {
        let added = r.written.as_ref().map_or_else(Vec::new, |w| w.added(n));
        let (dir, made) = self.loaded(id, n, m)?;
        let replaced = (self.start_and_seat(id, &dir, r, made, added.clone())).await?;
        if let Some(w) = r.written.as_mut() {
            w.served = Some(n);
        }
        Ok((replaced, added))
    }

    /// `enable`'s seat of written record `r`: its seated version
    /// [`Self::start`]ed. With none seated, nothing starts.
    ///
    /// # Errors
    /// [`Self::admitted`]'s; [`Self::start`]'s.
    pub(crate) async fn resume(&self, id: &str, r: &mut Record) -> Result<(), Reply> {
        let Some(n) = r.written.as_ref().and_then(|w| w.seated) else {
            return Ok(());
        };
        let m = self.admitted(id, n)?;
        self.start(id, r, n, m).await.map(drop)
    }

    /// Each written plugin's id.
    fn written_ids(&self) -> Vec<String> {
        (lock(&self.records).iter())
            .filter(|(_, r)| r.written.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// `id`'s `written`, where it is a written plugin.
    fn written(&self, id: &str) -> Option<Written> {
        lock(&self.records).get(id)?.written.clone()
    }

    /// The written plugin version `product` (`<id>.<name>`) names off `id`'s
    /// record, as [`Registry::written`] answers it for one the registry seats:
    /// `<id>@N` seated and its hosts, its seat having started nothing. A
    /// version that no longer loads is seated in the record, not the registry.
    #[must_use]
    pub fn seated_origin(&self, product: &str) -> Option<(String, Vec<String>)> {
        let (id, _) = product.split_once('.')?;
        let w = self.written(id)?;
        let n = w.seated?;
        Some((format!("{id}@{n}"), w.hosts(Some(n))))
    }

    /// `POST /verb/plugins/<id>/write`: `files` [`check`]ed in
    /// `check-<random>/` on a thread of its own, `id` [`Checking`]
    /// meanwhile, and stored as `id`'s next
    /// version while `base` names its head (`null` for none), then seated
    /// while the record follows its head; files equal to the head's are
    /// neither checked nor stored, and answer the head. A refused check
    /// removes its directory. A seat refused after the store answers its
    /// refusal: the version stays stored and the one seated before serves.
    /// With `from`, a written plugin's head or version (`<other>@<n>`),
    /// `files` are laid over its files, as [`Self::forked`] lays them; a
    /// re-base of a fork of a Taji pane takes `files` whole.
    ///
    /// # Errors
    /// 400 `bad_args` for a note past [`MAX_NOTE`]; [`Self::forked`]'s; 400
    /// `bad_args` ([`Files::parse`]); 409 `manifest` for files or a
    /// manifest [`admit`] refuses; 409 `busy` while another act on `id` runs; 409 `base {head}`;
    /// [`Self::laid`]'s; 422 `check {fix, report}` where a step failed;
    /// [`Self::checked`]'s; [`Self::kept`]'s; [`Self::place`]'s.
    pub async fn write(
        &self,
        id: &str,
        base: Option<u32>,
        files: Vec<File>,
        note: &str,
        from: Option<&str>,
    ) -> Result<PluginWritten, Reply> {
        noted(note)?;
        let (files, from) = match from {
            Some(from) => {
                let (files, from) = self.forked(id, from, base, files)?;
                (files, Some(from))
            }
            None => (files, None),
        };
        let (files, m) = self.parsed(id, files)?;
        let Some(_busy) = self.try_busy(id) else {
            return Err(busy(id));
        };
        self.held_write(id, base, files, m, note, from.as_deref())
            .await
    }

    /// The expected answers `<id>@<n>` holds: none where `expected/` is not
    /// what a check admits, as in a version stored before one read it.
    fn expected(&self, id: &str, n: u32) -> Vec<crate::expected::PluginCase> {
        crate::expected::load_plugin_dir(&self.dir(id, n)).unwrap_or_default()
    }

    /// [`Self::expected`] of the head `n`, which a write passes over none of.
    ///
    /// # Errors
    /// 500 `io` naming the version where an `answer.json` is kept and they do not load.
    fn answers(&self, id: &str, n: u32) -> Result<Vec<crate::expected::PluginCase>, Reply> {
        let dir = self.dir(id, n);
        crate::expected::load_plugin_dir(&dir).or_else(|why| {
            let mut cases = std::fs::read_dir(dir.join("expected"))
                .into_iter()
                .flatten()
                .flatten();
            if cases.any(|case| case.path().join("answer.json").exists()) {
                let why = format!("{}: {why}", dir.display());
                return Err(Reply::refusal(Code::Io, why));
            }
            Ok(Vec::new())
        })
    }

    /// `files` held to a write's bounds and `m`, their manifest, [`admit`]ted
    /// for `id`, its `taji` range one this kernel is in: asked here alone,
    /// never of a version already stored.
    ///
    /// # Errors
    /// 400 `bad_args` ([`Files::parse`]); 409 `manifest` for files or a
    /// manifest [`admit`] refuses, or a range this kernel is outside.
    fn parsed(&self, id: &str, files: Vec<File>) -> Result<(Files, Manifest), Reply> {
        let files = Files::parse(files).map_err(|why| Reply::refusal(Code::BadArgs, why))?;
        let refused = |why| Reply::refusal(Code::Manifest, why);
        let m = admit(id, &files, &self.registry).map_err(refused)?;
        m.runs_on(taji_plugin::API).map_err(refused)?;
        self.hosted(&m, &files).map_err(refused)?;
        let head = self.written(id).and_then(|w| w.head());
        if let Some(held) = head.and_then(|n| self.stored(id, n).ok())
            && let Ok(held) = Manifest::try_parse(held.manifest())
        {
            rescaled(&held, &m).map_err(refused)?;
        }
        Ok((files, m))
    }

    /// [`Self::write`] of `files`, whose manifest is `m`, once parsed and
    /// admitted. The caller holds [`Self::busy`] for `id`.
    ///
    /// # Errors
    /// [`Self::write`]'s after its 409 `busy`.
    async fn held_write(
        &self,
        id: &str,
        base: Option<u32>,
        files: Files,
        m: Manifest,
        note: &str,
        from: Option<&str>,
    ) -> Result<PluginWritten, Reply> {
        self.readable()?;
        let head = self.written(id).and_then(|w| w.head());
        if base != head {
            return Err(stale(id, base, head));
        }
        let answers = head.map_or_else(|| Ok(Vec::new()), |head| self.answers(id, head))?;
        let hosts = hosts(&m);
        let floating = self.registry.draft(id);
        let (n, report) = self
            .stored_checked(id, head, &files, &m, note, from)
            .await?;
        let expected_changed = crate::expected::moved(&answers, &self.expected(id, n));
        let (serves, added) = self.followed(id, n, m, &expected_changed).await?;
        self.retire(floating, id, serves);
        Ok(PluginWritten {
            name: format!("{id}@{n}"),
            version: n,
            seated: serves.then_some(n),
            hosts,
            added,
            expected_changed,
            report,
        })
    }

    /// `id`'s head `n`, stored, [`Self::place`]d where the record follows its
    /// head; answers as [`Self::place`] does.
    ///
    /// # Errors
    /// [`Self::place`]'s, carrying `expected_changed` where the version, which
    /// stays stored, changed any.
    async fn followed(
        &self,
        id: &str,
        n: u32,
        m: Manifest,
        expected_changed: &[String],
    ) -> Result<(bool, Vec<String>), Reply> {
        let follow = self.written(id).is_some_and(|w| w.follow);
        let placed = if follow {
            self.place(id, n, true, m).await
        } else {
            Ok((false, Vec::new()))
        };
        if !follow || placed.is_err() {
            // Its row names the head, stored whether or not a seat followed.
            self.registry.moved();
        }
        placed.map_err(|mut refused| {
            if !expected_changed.is_empty()
                && let Ok(mut body) = serde_json::from_slice::<serde_json::Value>(&refused.body)
            {
                body["expected_changed"] = json!(expected_changed);
                refused.body = body.to_string().into_bytes();
            }
            refused
        })
    }

    /// `files`, whose manifest is `m`, [`check`]ed on `id`'s head `head`, `id`
    /// [`Checking`] meanwhile, and kept as its next version taken `from`; answers its
    /// number and the report, or the head's and none where they are its files.
    ///
    /// # Errors
    /// [`Self::laid`]'s; 422 `check {fix, report}` where a step failed;
    /// [`Self::checked`]'s; [`Self::kept`]'s.
    async fn stored_checked(
        &self,
        id: &str,
        head: Option<u32>,
        files: &Files,
        m: &Manifest,
        note: &str,
        from: Option<&str>,
    ) -> Result<(u32, Option<Report>), Reply> {
        let scratch = match self.laid(id, files, from)? {
            Laid::Head(n) => return Ok((n, None)),
            Laid::Check(scratch) => scratch,
        };
        let head = head.map(|n| self.dir(id, n));
        let checked = {
            let _checking = Checking::on(&self.registry, id, self.numbered(id)?);
            self.checked(m, scratch.path(), head).await?
        };
        if let Some((why, fix)) = checked.failed() {
            return Err(Reply::refusal_with(
                Code::Check,
                why,
                json!({ "fix": fix, "report": checked }),
            ));
        }
        Ok((self.kept(id, scratch, files, m, note, from)?, Some(checked)))
    }

    /// `m`'s version laid in `dir` [`check`]ed on a thread of its own,
    /// `head` the directory of the head it is written on.
    ///
    /// # Errors
    /// 503 `network` ([`Halt::Network`]); 500 `checker` ([`Halt::Checker`]).
    async fn checked(
        &self,
        m: &Manifest,
        dir: &Path,
        head: Option<PathBuf>,
    ) -> Result<Report, Reply> {
        let (host, m, dir) = (self.host.clone(), m.clone(), dir.to_path_buf());
        tokio::task::spawn_blocking(move || check(&host, &m, &dir, head.as_deref()))
            .await
            .unwrap_or_else(|join| std::panic::resume_unwind(join.into_panic()))
            .map_err(Halt::reply)
    }

    /// A write's `files` to `id` with `from` (`<other>` or `<other>@<n>`): those of
    /// written plugin `other`'s head, or of its version `n`, as its write
    /// stored them, or, `other` a forkable Taji pane's kind ([`builtin`]),
    /// its files for `id`, `n` its version now alone; each of `files` in
    /// place of the one its path names, or added; and the version taken,
    /// `<other>@<n>`. A `base` stands beside a Taji pane's `from` alone, on
    /// an `id` forked from that pane: the write re-bases it, `files` the
    /// whole version, nothing laid under them.
    ///
    /// # Errors
    /// 400 `bad_args` for any other `base` beside it; 403 `not_forkable` for
    /// a core pane kind with no embedded source; 404 `not_found` for an
    /// `other` neither holds; [`Self::stored`]'s.
    fn forked(
        &self,
        id: &str,
        from: &str,
        base: Option<u32>,
        files: Vec<File>,
    ) -> Result<(Vec<File>, String), Reply> {
        let (other, n) = from.split_once('@').unwrap_or((from, ""));
        let w = self.written(other);
        let b = builtin::builtin(other).filter(|_| w.is_none());
        if let Some(base) = base {
            let rebases = b.is_some_and(|b| {
                (self.written(id).and_then(|w| w.upstream())).is_some_and(|(_, up)| up.id == b.id)
            });
            if !rebases {
                return Err(Reply::refusal(
                    Code::BadArgs,
                    format!(
                        "`from` starts a new plugin, and `base` is {base}: send `base: null`, or drop `from` to write on a head"
                    ),
                ));
            }
        }
        if let Some(b) = b {
            let now = builtin::version(b);
            if !n.is_empty() && n != now {
                return Err(Reply::refusal(
                    Code::Version,
                    format!("{other} has no version {n}: its version is {other}@{now}"),
                ));
            }
            let taken = format!("{other}@{now}");
            if base.is_some() {
                return Ok((files, taken));
            }
            let files = Files(
                (builtin::files_for(b, id).into_iter())
                    .map(|f| (f.path, f.text))
                    .collect(),
            )
            .overlaid(files);
            return Ok((files, taken));
        }
        let Some(w) = w else {
            return Err(builtin::refusal(other).unwrap_or_else(|| not_written(other)));
        };
        let n = match n {
            "" => w.head().ok_or_else(|| not_written(other))?,
            n => n.parse().map_err(|_| no_version(other, n))?,
        };
        Ok((
            self.stored(other, n)?.overlaid(files),
            format!("{other}@{n}"),
        ))
    }

    /// `POST /verb/plugins/<id>/edit`: `edits` applied in order, on a
    /// thread of their own, to the files of `id`'s head, numbered `base`,
    /// then those [`Self::write`]n on it: all or none, `id` held throughout.
    ///
    /// # Errors
    /// 400 `bad_args` for a note past [`MAX_NOTE`]; 409 `busy` while another
    /// act on `id` runs; 409 `base {head}` for a
    /// `base` that is not its head; [`Self::stored`]'s; [`Files::edited`]'s,
    /// nothing written; [`Self::write`]'s.
    pub async fn edit(
        &self,
        id: &str,
        base: u32,
        edits: Vec<Edit>,
        note: &str,
    ) -> Result<PluginWritten, Reply> {
        noted(note)?;
        let Some(_busy) = self.try_busy(id) else {
            return Err(busy(id));
        };
        let head = self.written(id).and_then(|w| w.head());
        if head != Some(base) {
            return Err(stale(id, Some(base), head));
        }
        let (stored, name) = (self.stored(id, base)?, format!("{id}@{base}"));
        let files = tokio::task::spawn_blocking(move || stored.edited(&name, edits))
            .await
            .unwrap_or_else(|join| std::panic::resume_unwind(join.into_panic()))?;
        let (files, m) = self.parsed(id, files)?;
        self.held_write(id, Some(base), files, m, note, None).await
    }

    /// `POST /verb/plugins/<id>/check`: `files` [`check`]ed as a write to
    /// `id` on its head checks them, in `check-<random>/`, removed after;
    /// nothing is stored, and the id's products stay as they read.
    ///
    /// # Errors
    /// 400 `bad_args` ([`Files::parse`]); 409 `manifest` for files or a
    /// manifest [`admit`] refuses, or an installed plugin's id; 409 `busy`
    /// while another act on `id` runs; [`Self::readable`]'s; [`Self::scratch`]'s;
    /// [`Self::checked`]'s.
    pub async fn check_files(&self, id: &str, files: Vec<File>) -> Result<PluginChecked, Reply> {
        let (files, m) = self.parsed(id, files)?;
        let Some(_busy) = self.try_busy(id) else {
            return Err(busy(id));
        };
        self.writable(id)?;
        let scratch = self.scratch(id, &files)?;
        let head = (self.written(id).and_then(|w| w.head())).map(|n| self.dir(id, n));
        let report = self.checked(&m, scratch.path(), head).await?;
        Ok(PluginChecked {
            ok: report.failed().is_none(),
            report,
        })
    }

    /// `POST /verb/plugins/<id>/seat`: version `n` seated and `follow`
    /// recorded; answers `id`'s `GET /read/plugins` row.
    ///
    /// # Errors
    /// [`Self::admitted`]'s; [`Self::place`]'s.
    pub async fn seat_version(&self, id: &str, n: u32, follow: bool) -> Result<Listed, Reply> {
        let _busy = self.busy(id).await;
        let m = self.admitted(id, n)?;
        self.place(id, n, follow, m).await?;
        Ok(self.row(id))
    }

    /// `id`'s version `n`, whose manifest is `m`, recorded seated with
    /// `follow`, and, while the plugin is enabled, started and seated in
    /// place of the version it replaces, which is then stopped; answers
    /// whether it serves, and the hosts it reaches that the version that
    /// last started did not, which its row lists until the next seat: none
    /// where it starts nothing.
    /// Framed `changed plugins` by the seat, or, where none starts
    /// (disabled, or the version already serving), here. The caller holds
    /// [`Self::busy`] for `id`.
    ///
    /// # Errors
    /// [`Self::record`]'s; [`Self::start`]'s, nothing changed; 500 `io` when
    /// the record cannot be written, the version seated.
    async fn place(
        &self,
        id: &str,
        n: u32,
        follow: bool,
        m: Manifest,
    ) -> Result<(bool, Vec<String>), Reply> {
        let mut r = self.record(id)?;
        let live = r.written.as_ref().is_some_and(|w| w.seated == Some(n)) && self.seated(id);
        let seats = r.enabled && !live;
        if let Some(w) = r.written.as_mut() {
            w.seated = Some(n);
            w.follow = follow;
        }
        // Marked before it starts, so a throw of its first read is past the seat,
        // and seated once it started, so a refused start leaves the faults standing.
        let mark = self.health.mark(id);
        let (replaced, added) = if seats {
            self.start(id, &mut r, n, m).await?
        } else {
            (None, Vec::new())
        };
        self.health.seat_at(id, mark);
        let enabled = r.enabled;
        let kept = self.keep_with(|records| {
            records.insert(id.to_string(), r);
        });
        self.registry.framed(format!("plugins/{id}/health"));
        self.registry.layouts_framed();
        if let Some(old) = replaced {
            old.stop().await;
        }
        if !seats {
            // No seat framed it, and its row names what the record now holds.
            self.registry.moved();
        }
        kept?;
        Ok((enabled, added))
    }

    /// `GET /read/plugins/<id>/versions`.
    ///
    /// # Errors
    /// 404 `not_found` for an id no written plugin holds.
    pub fn versions(&self, id: &str) -> Result<PluginVersions, Reply> {
        let w = self.written(id).ok_or_else(|| not_written(id))?;
        let head = w.head();
        let mut prev: Option<Vec<crate::expected::PluginCase>> = None;
        let versions = (w.versions.into_iter())
            .map(|v| {
                let cases = self.expected(id, v.n);
                let expected_changed = match &prev {
                    Some(before) => crate::expected::moved(before, &cases),
                    None => Vec::new(),
                };
                prev = Some(cases);
                PluginVersion {
                    version: v.n,
                    sha256: v.sha256,
                    note: v.note,
                    at_utc: v.at_utc,
                    hosts: v.hosts,
                    from: v.from,
                    expected_changed,
                }
            })
            .collect();
        Ok(PluginVersions {
            head,
            seated: w.seated,
            follow: w.follow,
            versions,
        })
    }

    /// `GET /read/plugins/<id>/upstream`.
    ///
    /// # Errors
    /// 404 `not_found` for an id no written plugin holds, or one no `write
    /// {from}` took from a Taji pane; [`Self::stored`]'s.
    pub fn upstream(&self, id: &str) -> Result<PluginUpstream, Reply> {
        let w = self.written(id).ok_or_else(|| not_written(id))?;
        let (n, upstream) = w.upstream().ok_or_else(|| {
            Reply::refusal(Code::NotFound, format!("{id} is not a fork of a Taji pane"))
        })?;
        let mut changed = Vec::new();
        if upstream.diverged {
            let mut was = self.stored(id, n)?.0;
            let b = builtin::builtin(&upstream.id).expect("its upstream is a built-in");
            let mut now: BTreeMap<String, String> = (builtin::files_for(b, id).into_iter())
                .map(|f| (f.path, f.text))
                .collect();
            let paths: std::collections::BTreeSet<String> =
                was.keys().chain(now.keys()).cloned().collect();
            for path in paths {
                let (was, now) = (was.remove(&path), now.remove(&path));
                if was != now {
                    changed.push(UpstreamChange { path, was, now });
                }
            }
        }
        Ok(PluginUpstream { upstream, changed })
    }

    /// `GET /read/plugins/<id>/<n>/files`: [`Self::version`] and the lock
    /// beside it.
    ///
    /// # Errors
    /// [`Self::version`]'s; 500 `io` for a lock that cannot be read.
    pub fn files(&self, id: &str, n: u32) -> Result<PluginFiles, Reply> {
        let files = self.version(id, n)?;
        let dir = self.dir(id, n);
        let lock = (LOCKS.iter())
            .map(|name| (name, dir.join(name)))
            .find(|(_, at)| at.is_file())
            .map(|(name, at)| {
                std::fs::read_to_string(&at)
                    .map(|text| File {
                        path: (*name).to_string(),
                        text,
                    })
                    .map_err(|e| Reply::refusal(Code::Io, format!("{}: {e}", at.display())))
            })
            .transpose()?;
        Ok(PluginFiles {
            files: (files.0.into_iter())
                .map(|(path, text)| File { path, text })
                .collect(),
            lock,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> File {
        File {
            path: path.into(),
            text: text.into(),
        }
    }

    fn manifest(hosts: &str) -> String {
        format!(
            r#"id = "mine"
name = "Mine"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[grants.net]
hosts = [{hosts}]
"#
        )
    }

    fn files(main: &str) -> Files {
        Files::parse(vec![
            file("taji-plugin.toml", &manifest("")),
            file("main.py", main),
        ])
        .expect("files parse")
    }

    fn store(installed: &Installed, files: &Files) -> u32 {
        let m = Manifest::try_parse(files.manifest()).expect("manifest parses");
        installed
            .store("mine", files, &m, "a note", None)
            .expect("stored")
    }

    fn written(installed: &Installed) -> Written {
        (lock(&installed.records).get("mine").cloned())
            .and_then(|r| r.written)
            .expect("a written record")
    }

    /// The entries of `<state>/plugins/mine/`, by name.
    fn laid(state: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(state.join("plugins/mine"))
            .expect("the plugin's directory")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn two_stores_read_back_by_number() {
        let state = tempfile::tempdir().unwrap();
        let installed = Installed::idle(state.path());
        let one = files("print(1)\n");
        let two = Files::parse(vec![
            file(
                "taji-plugin.toml",
                &manifest(r#""b.example.com", "a.example.com", "b.example.com""#),
            ),
            file("main.py", "print(2)\n"),
            file("./lib/util.py", "X = 2\n"),
        ])
        .unwrap();
        assert_eq!(store(&installed, &one), 1);
        assert_eq!(store(&installed, &two), 2);
        assert_eq!(laid(state.path()), ["1", "2"]);

        let reopened = Installed::idle(state.path());
        assert_eq!(reopened.version("mine", 1).unwrap(), one);
        assert_eq!(reopened.version("mine", 2).unwrap(), two);
        let w = written(&reopened);
        let numbers: Vec<u32> = w.versions.iter().map(|v| v.n).collect();
        assert_eq!(numbers, [1, 2]);
        assert_eq!(w.versions[1].sha256, two.sha256());
        assert_eq!(w.versions[1].note, "a note");
        assert_eq!(w.versions[1].hosts, ["a.example.com", "b.example.com"]);
        assert!(w.versions[0].hosts.is_empty());
        assert_eq!((w.seated, w.follow), (None, true));
        let r = lock(&reopened.records).get("mine").cloned().unwrap();
        assert_eq!((r.version.as_str(), r.sha256), ("2", two.sha256()));
        assert!(r.enabled);

        assert_eq!(reopened.version("mine", 3).unwrap_err().status, 404);
    }

    #[test]
    fn identical_files_store_nothing() {
        let state = tempfile::tempdir().unwrap();
        let installed = Installed::idle(state.path());
        assert_eq!(store(&installed, &files("print(1)\n")), 1);
        let before = std::fs::read(state.path().join("plugins.json")).unwrap();
        assert_eq!(store(&installed, &files("print(1)\n")), 1);
        assert_eq!(laid(state.path()), ["1"]);
        assert_eq!(written(&installed).versions.len(), 1);
        assert_eq!(
            std::fs::read(state.path().join("plugins.json")).unwrap(),
            before
        );
    }

    #[test]
    fn a_planted_unrecorded_7_makes_the_next_version_8() {
        let state = tempfile::tempdir().unwrap();
        let planted = state.path().join("plugins/mine/7");
        std::fs::create_dir_all(&planted).unwrap();
        std::fs::write(planted.join("main.py"), "print(7)\n").unwrap();
        let installed = Installed::idle(state.path());
        assert_eq!(
            laid(state.path()),
            ["7"],
            "the boot leaves a numbered directory"
        );
        assert_eq!(store(&installed, &files("print(8)\n")), 8);
        let reopened = Installed::idle(state.path());
        assert_eq!(laid(state.path()), ["7", "8"]);
        assert_eq!(reopened.version("mine", 8).unwrap(), files("print(8)\n"));
        assert_eq!(
            reopened.version("mine", 7).unwrap_err().status,
            404,
            "an unrecorded directory is no version"
        );
    }

    /// What a kill mid-check leaves is the kernel's own scratch, removed at
    /// boot: a check's, its work's and its lint's directories, an unrecorded
    /// id's directory left empty, and a registry run's scratch and unfinished
    /// lay under each runtime's environments. A numbered directory and a laid
    /// environment stay.
    #[test]
    fn a_crashed_checks_scratch_is_removed_at_boot() {
        let state = tempfile::tempdir().unwrap();
        let made = |path: &str| {
            let at = state.path().join(path);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("main.py"), "print(1)\n").unwrap();
        };
        for path in [
            "plugins/mine/7",
            "plugins/mine/check-0a1b",
            "plugins/mine/work-0a1b",
            "plugins/mine/lint-0a1b",
            "plugins/other/check-2c3d",
            "python/envs/0a1b",
            "python/envs/2c3d.tmp",
            "python/envs/run-41-0",
            "bun/envs/4e5f",
            "bun/envs/6a7b.tmp",
            "bun/envs/run-41-1",
        ] {
            made(path);
        }
        let _ = Installed::idle(state.path());
        assert_eq!(laid(state.path()), ["7"]);
        let left = |path: &str| {
            let mut names: Vec<String> = (std::fs::read_dir(state.path().join(path)).unwrap())
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(
            left("plugins"),
            ["mine"],
            "an unrecorded id's scratch alone"
        );
        assert_eq!(left("python/envs"), ["0a1b"]);
        assert_eq!(left("bun/envs"), ["4e5f"]);
    }

    /// `<state>/plugins/<id>/run/` holding `log` in each name.
    fn ran(state: &Path, id: &str, logs: &[&str]) {
        let run = state.join("plugins").join(id).join("run");
        std::fs::create_dir_all(&run).unwrap();
        for log in logs {
            std::fs::write(run.join(log), "started pid 41\n").unwrap();
        }
    }

    #[test]
    fn a_new_ids_check_dropped_leaves_no_directory_nor_its_runs_logs() {
        let state = tempfile::tempdir().unwrap();
        ran(state.path(), "mine", &["tsc.log", "biome.log"]);
        let check = state.path().join("plugins/mine/check-0a1b");
        std::fs::create_dir_all(&check).unwrap();
        drop(Scratch(Some(check)));
        assert!(
            !state.path().join("plugins/mine").exists(),
            "a refused check leaves no directory"
        );
    }

    #[test]
    fn a_held_ids_check_dropped_leaves_its_versions_and_runs_logs() {
        let state = tempfile::tempdir().unwrap();
        ran(state.path(), "mine", &["tsc.log"]);
        std::fs::create_dir_all(state.path().join("plugins/mine/1")).unwrap();
        let check = state.path().join("plugins/mine/check-0a1b");
        std::fs::create_dir_all(&check).unwrap();
        drop(Scratch(Some(check)));
        assert_eq!(laid(state.path()), ["1", "run"]);
        assert!(state.path().join("plugins/mine/run/tsc.log").exists());
    }

    /// An unrecorded id's directory holding nothing but its runs' logs is
    /// removed at boot; one holding more, a bundled plugin's own log or a
    /// numbered version, stays with its logs.
    #[test]
    fn an_unrecorded_ids_runs_logs_alone_are_removed_at_boot() {
        let state = tempfile::tempdir().unwrap();
        ran(state.path(), "gone", &["ruff.log", "uv.log"]);
        ran(state.path(), "mine", &["tsc.log"]);
        std::fs::create_dir_all(state.path().join("plugins/mine/7")).unwrap();
        ran(state.path(), "bundled", &["sidecar-helper.log"]);
        std::fs::write(state.path().join("plugins/bundled/log"), "hello\n").unwrap();
        let _ = Installed::idle(state.path());
        assert!(!state.path().join("plugins/gone").exists());
        assert_eq!(laid(state.path()), ["7", "run"]);
        assert!(
            (state.path())
                .join("plugins/bundled/run/sidecar-helper.log")
                .exists()
        );
    }

    /// A compiled-in plugin's home holds its sidecars' logs alone, and the
    /// last session's is read after a crash: no boot removes it.
    #[test]
    fn a_compiled_in_ids_sidecar_logs_stay_at_boot() {
        let state = tempfile::tempdir().unwrap();
        ran(
            state.path(),
            "helped",
            &["sidecar-helper.log", "sidecar-helper.1"],
        );
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = crate::plugin::Registry::default();
        let helped = "id = \"helped\"\nname = \"Helped\"\nversion = \"0.0.1\"\n";
        registry.add(crate::plugin::tests::of(helped), &wake, None);
        let _ = Installed::idle_on(state.path(), Arc::new(registry));
        let run = state.path().join("plugins/helped/run");
        assert!(run.join("sidecar-helper.log").exists());
        assert!(run.join("sidecar-helper.1").exists());
    }

    #[test]
    fn stores_of_different_ids_side_by_side_keep_every_record() {
        let state = tempfile::tempdir().unwrap();
        let installed = Installed::idle(state.path());
        let one = files("print(1)\n");
        let m = Manifest::try_parse(one.manifest()).unwrap();
        let ids: Vec<String> = (0..16).map(|i| format!("p{i:02}")).collect();
        let start = std::sync::Barrier::new(ids.len());
        std::thread::scope(|s| {
            for id in &ids {
                let (installed, one, m, start) = (&installed, &one, &m, &start);
                s.spawn(move || {
                    start.wait();
                    installed.store(id, one, m, "a note", None).expect("stored");
                });
            }
        });
        let held: Vec<String> = lock(&installed.records).keys().cloned().collect();
        assert_eq!(held, ids);
        let reopened = Installed::idle(state.path());
        let kept: Vec<String> = lock(&reopened.records).keys().cloned().collect();
        assert_eq!(kept, ids);
    }

    #[test]
    fn a_planted_last_number_refuses_the_next_version() {
        let state = tempfile::tempdir().unwrap();
        let last = u32::MAX.to_string();
        std::fs::create_dir_all(state.path().join("plugins/mine").join(&last)).unwrap();
        let installed = Installed::idle(state.path());
        let one = files("print(1)\n");
        let m = Manifest::try_parse(one.manifest()).unwrap();
        let refused = installed
            .store("mine", &one, &m, "a note", None)
            .unwrap_err();
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!((refused.status, &body["error"]), (500, &"io".into()));
        assert_eq!(
            refused.reason(),
            format!(
                "{}: no version number follows {last}",
                state.path().join("plugins").join("mine").display()
            )
        );
        assert_eq!(laid(state.path()), [last], "nothing stored");
        assert!(lock(&installed.records).is_empty());
    }

    #[test]
    fn a_version_without_its_manifest_reads_as_io() {
        let state = tempfile::tempdir().unwrap();
        let installed = Installed::idle(state.path());
        assert_eq!(store(&installed, &files("print(1)\n")), 1);
        let dir = state.path().join("plugins").join("mine").join("1");
        std::fs::remove_file(dir.join(MANIFEST)).unwrap();
        let refused = installed.version("mine", 1).unwrap_err();
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!((refused.status, &body["error"]), (500, &"io".into()));
        assert_eq!(
            refused.reason(),
            format!("{}: holds no {MANIFEST}", dir.display())
        );
    }

    /// A pane beside a Python backend lays two environments: Python's
    /// packages, then the pane's `package.json`; with no pane, Python's alone.
    #[test]
    fn a_pane_beside_a_python_backend_declares_both_environments() {
        let dir = tempfile::tempdir().unwrap();
        let package = r#"{"dependencies": {"d3-format": "3.1.0"}}"#;
        std::fs::write(dir.path().join("package.json"), package).unwrap();
        let declared = |pane: &str| {
            let toml = format!(
                "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n\n[process.python]\npackages = [\"polars\"]\n{pane}"
            );
            Declared::of(&Manifest::try_parse(&toml).unwrap(), dir.path())
        };
        let python = || Declared::Python(vec!["polars".into()]);
        let d3 = BTreeMap::from([("d3-format".to_string(), "3.1.0".to_string())]);
        assert_eq!(
            declared("\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n"),
            [python(), Declared::Npm(d3)]
        );
        assert_eq!(declared(""), [python()]);
    }

    #[test]
    fn a_version_reads_back_the_authors_files_alone() {
        let state = tempfile::tempdir().unwrap();
        let installed = Installed::idle(state.path());
        let one = files("print(1)\n");
        assert_eq!(store(&installed, &one), 1);
        let dir = state.path().join("plugins/mine/1");
        for name in ["requirements.lock", "bun.lock", "bun.lockb"] {
            std::fs::write(dir.join(name), "the kernel's\n").unwrap();
        }
        std::fs::create_dir(dir.join("node_modules")).unwrap();
        std::fs::write(dir.join("node_modules/x.js"), "").unwrap();
        let read = installed.version("mine", 1).unwrap();
        assert_eq!(read, one);
        assert_eq!(read.sha256(), written(&installed).versions[0].sha256);
    }

    #[test]
    fn a_store_over_an_installed_plugins_id_is_refused_and_keeps_its_package() {
        let state = tempfile::tempdir().unwrap();
        let sha = "ab".repeat(32);
        let installed = Installed::idle(state.path());
        let record = Record {
            version: "1.0.0".into(),
            publisher: "a publisher".into(),
            sha256: sha.clone(),
            lines: vec!["Reads bars.".into()],
            enabled: true,
            written: None,
            bundled: false,
        };
        installed
            .keep_with(|records| {
                records.insert("mine".into(), record.clone());
            })
            .unwrap();
        let package = state.path().join("plugins/mine/package-abababababab");
        std::fs::create_dir_all(&package).unwrap();
        let one = files("print(1)\n");
        let m = Manifest::try_parse(one.manifest()).unwrap();
        let refused = installed
            .store("mine", &one, &m, "a note", None)
            .unwrap_err();
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!((refused.status, &body["error"]), (409, &"manifest".into()));
        assert_eq!(
            refused.reason(),
            "`id` `mine` is an installed plugin's: give this plugin an id of its own"
        );
        let reopened = Installed::idle(state.path());
        assert_eq!(lock(&reopened.records).get("mine"), Some(&record));
        assert!(package.is_dir(), "the installed package stays");
        assert_eq!(
            laid(state.path()),
            ["package-abababababab"],
            "nothing stored"
        );
    }

    /// [`rules`], which a boot holds a stored version to.
    #[test]
    fn every_releases_manifest_is_admitted() {
        for (release, dir) in crate::made::releases() {
            for tool in ["pane", "python", "typescript"] {
                let files = Files::read(&dir.join(tool)).unwrap();
                let id = Manifest::try_parse(files.manifest()).map(|m| m.id);
                let admitted = id.and_then(|id| rules(&id, &files));
                assert_eq!(admitted.err(), None, "made/{release}/{tool}");
            }
        }
    }

    #[test]
    fn a_record_without_written_reads_none() {
        let r: Record = serde_json::from_str(
            r#"{"version": "1.0.0", "publisher": "p", "sha256": "ab", "lines": [], "enabled": true}"#,
        )
        .unwrap();
        assert_eq!(r.written, None);
    }

    #[test]
    fn the_digest_is_over_paths_lengths_and_bytes_in_path_order() {
        let of = |pairs: &[(&str, &str)]| {
            let mut all = vec![file("taji-plugin.toml", "id = \"mine\"\n")];
            all.extend(pairs.iter().map(|(p, t)| file(p, t)));
            Files::parse(all).unwrap().sha256()
        };
        let base = of(&[("a.py", "xy"), ("b.py", "")]);
        assert_eq!(
            base, "67ecb587bfbe677e330713156b064348aa97ec3e9726e1ad0f678ddfa50008ab",
            "plugins.json keeps it, so its encoding stays"
        );
        assert_eq!(base, of(&[("b.py", ""), ("a.py", "xy")]), "order sent");
        assert_eq!(base, of(&[("./a.py", "xy"), ("b.py", "")]), "spelling");
        assert_ne!(base, of(&[("a.py", "x"), ("b.py", "y")]), "a byte moved");
        assert_ne!(base, of(&[("a.py", "xy"), ("c.py", "")]), "a path");
        assert_ne!(
            of(&[("a", "b.pyX")]),
            of(&[("ab.py", "X")]),
            "a byte moved from a text into a path"
        );
    }

    #[test]
    fn an_unreached_registry_words_the_sentence_naming_the_host_and_what_was_to_be_laid() {
        let unreached = Fail::Unreached {
            host: "pypi.org".into(),
            why: "\"pypi.org\" did not resolve: no network".into(),
        };
        assert_eq!(
            tool("mine", "its packages", unreached),
            Err(Halt::Network(
                "mine needs the network once, to lay its packages: pypi.org could not be reached. Nothing was stored.".into()
            ))
        );
        let said = "No solution found when resolving dependencies";
        assert_eq!(
            tool("mine", "its packages", Fail::Tool(said.into())),
            Ok(said.into()),
            "a registry that answers is no network fault"
        );
    }

    /// The routes, on a kernel whose registry seats what a write stores.
    #[cfg(unix)]
    pub(crate) mod heavy_routes {
        use std::path::{Path, PathBuf};
        use std::sync::{Arc, OnceLock};

        use serde_json::{Value, json};
        use taji_host::lint;
        use taji_host::supervise::Log;

        use super::{File, Files, MANIFEST, Manifest, builtin, file};
        use crate::install::tests::Rig;
        use crate::install::{Held, Record, lock};
        use crate::wire::Reply;
        /// `id`'s script: one fixed `<id>.level` row, served by `read` and
        /// pushed to each sub, which it then ends as a played feed: a
        /// backend whose check passes on the kernel's `bars`.
        fn level(id: &str) -> String {
            format!(
                r#"import {{ plugin }} from "@taji/process";

const p = plugin();
const row = {{ ts_utc: 1700000000, level: 1 }};
p.read("{id}.level", async () => [row]);
p.stream(async (sub) => {{
  p.push(sub.sub, [row]);
  p.end(sub.sub, 503, "the fixtures are played");
}});
p.run();
"#
            )
        }

        /// `id`'s manifest, a `[process.bun]` plugin running `main.ts` and
        /// declaring `<id>.level`, reading `reads`, each one of its needs, `extra` among its
        /// top-level keys. No `[[sources]]` row: a source's id is held once
        /// per process, which every test's would share.
        fn manifest_reading(id: &str, reads: &str, extra: &str) -> String {
            let needs: Vec<String> = (reads.split(", ").filter(|read| !read.is_empty()))
                .map(|read| format!("{{ product = {read}, span = \"history\" }}"))
                .collect();
            let needs = needs.join(", ");
            format!(
                r#"id = "{id}"
name = "Mine"
version = "0.1.0"
taji = ">=0.4, <0.5"
{extra}
[process]
run = ["main.ts"]

[process.bun]

[grants]
reads = [{reads}]

[[products]]
name = "level"
description = "One fixed level."
shape = "values"
needs = [{needs}]
columns = [{{ name = "ts_utc", type = "int" }}, {{ name = "level", type = "float" }}]
"#
            )
        }

        /// [`manifest_reading`] the kernel's `bars`.
        pub(crate) fn manifest(id: &str, extra: &str) -> String {
            manifest_reading(id, "\"bars\"", extra)
        }

        /// `id`'s manifest, `main.ts` and one file reading `text`, in path order.
        fn sent(id: &str, text: &str) -> Vec<File> {
            vec![
                file("main.ts", &level(id)),
                file("notes.md", text),
                file(MANIFEST, &manifest(id, "")),
            ]
        }

        /// The TypeScript checkers, laid once for every test on this machine,
        /// under the temp dir, as a write's `packages` step lays them, and
        /// named among `state`'s environments, where that step finds them laid.
        pub(crate) fn typescript_checkers(state: &Path) {
            static LAID: OnceLock<PathBuf> = OnceLock::new();
            let laid = LAID.get_or_init(|| {
                let root = std::env::temp_dir().join("taji-written-checkers");
                std::fs::create_dir_all(&root).unwrap();
                // One lay across test processes.
                let one = std::fs::File::create(root.join("lay.lock")).unwrap();
                one.lock().unwrap();
                let lock = root.join("checkers.lock");
                std::fs::write(&lock, lint::TYPESCRIPT_CHECKERS).unwrap();
                let runs = taji_host::registry::Runs::new(
                    Arc::new(Log::new(root.join("log"))),
                    root.join("run"),
                );
                crate::block_on(taji_host::npm::environment(
                    &lock,
                    &root,
                    taji_host::proxy::system,
                    || Ok(taji_host::Backend::Unsandboxed),
                    &runs,
                ))
                .unwrap_or_else(|fail| panic!("{fail}"))
            });
            let envs = state.join("bun/envs");
            std::fs::create_dir_all(&envs).unwrap();
            std::os::unix::fs::symlink(laid, envs.join(laid.file_name().unwrap())).unwrap();
        }

        /// A rig whose host finds the TypeScript checkers laid.
        fn checked() -> Rig {
            let rig = Rig::new();
            typescript_checkers(&rig.state());
            rig
        }

        /// `id`'s `files` stored unchecked as its next version, as a write
        /// stores a version that passed its check, and seated: what a seat,
        /// a boot or a read takes.
        pub(crate) fn stored(rig: &Rig, id: &str, files: Vec<File>) -> u32 {
            let files = Files::parse(files).unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            let n = rig.installed.store(id, &files, &m, "a note", None).unwrap();
            seat(rig, id, n, true).unwrap();
            n
        }

        /// `<step> <state>` of each line of a write's report.
        fn steps(answer: &Value) -> Vec<String> {
            (answer["report"]["lines"].as_array().unwrap().iter())
                .map(|l| {
                    format!(
                        "{} {}",
                        l["step"].as_str().unwrap(),
                        l["state"].as_str().unwrap()
                    )
                })
                .collect()
        }

        /// A write's answer without its report.
        fn answered(mut written: Value) -> Value {
            written.as_object_mut().unwrap().remove("report");
            written
        }

        fn write(rig: &Rig, id: &str, base: Option<u32>, files: Vec<File>) -> Result<Value, Reply> {
            (rig.rt
                .block_on(rig.installed.write(id, base, files, "a note", None)))
            .map(crate::wire::to_wire)
        }

        fn seat(rig: &Rig, id: &str, n: u32, follow: bool) -> Result<Value, Reply> {
            (rig.rt.block_on(rig.installed.seat_version(id, n, follow))).map(crate::wire::to_wire)
        }

        fn versions(rig: &Rig, id: &str) -> Value {
            crate::wire::to_wire(rig.installed.versions(id).expect("a written plugin"))
        }

        /// `(status, error, the body)` of a refusal.
        fn refused(r: Result<Value, Reply>) -> (u16, String, Value) {
            let reply = r.expect_err("a refusal");
            let body: Value = serde_json::from_slice(&reply.body).unwrap();
            (reply.status, body["error"].as_str().unwrap().into(), body)
        }

        /// The version the registry seats under `id`, by its manifest's
        /// words, `None` with none seated.
        fn serving(rig: &Rig, id: &str) -> Option<String> {
            (rig.registry.manifests().into_iter())
                .find(|m| m.id == id)
                .map(|m| m.about.unwrap_or_default())
        }

        /// `id`'s files: [`manifest`] with `extra`, and `main.ts` serving its level.
        pub(crate) fn plugin(id: &str, extra: &str) -> Vec<File> {
            vec![
                file("main.ts", &level(id)),
                file(MANIFEST, &manifest(id, extra)),
            ]
        }

        /// `mine` with `about` set to `words`, so the version a seat
        /// placed shows in the registry.
        fn described(words: &str) -> Vec<File> {
            plugin("mine", &format!("about = \"{words}\"\n"))
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_write_stores_and_seats_each_head_while_it_follows() {
            let rig = checked();
            let one = write(&rig, "mine", None, described("one")).unwrap();
            assert_eq!(
                steps(&one),
                [
                    "packages ok",
                    "lint ok",
                    "types ok",
                    "manifest ok",
                    "hello ok",
                    "rows ok",
                    "determinism ok",
                    "prefix ok",
                    "read skip"
                ],
                "{one}"
            );
            assert_eq!(
                answered(one),
                json!({ "name": "mine@1", "version": 1, "seated": 1, "hosts": [], "added": [], "expected_changed": [] })
            );
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            assert_eq!(rig.row("mine").unwrap()["enabled"], true);
            let two = write(&rig, "mine", Some(1), described("two")).unwrap();
            assert_eq!(
                (&two["name"], &two["seated"]),
                (&json!("mine@2"), &json!(2))
            );
            assert_eq!(serving(&rig, "mine").as_deref(), Some("two"));
            let read = versions(&rig, "mine");
            assert_eq!(
                (&read["head"], &read["seated"], &read["follow"]),
                (&json!(2), &json!(2), &json!(true))
            );
            let numbers: Vec<&Value> = read["versions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| &v["version"])
                .collect();
            assert_eq!(numbers, [&json!(1), &json!(2)]);
            assert_eq!(read["versions"][1]["note"], "a note");

            let again = write(&rig, "mine", Some(2), described("two")).unwrap();
            assert_eq!(
                answered(again.clone()),
                answered(two),
                "the head's files store nothing and answer the head"
            );
            assert_eq!(again["report"], Value::Null, "nor are they checked again");
            assert_eq!(
                versions(&rig, "mine")["versions"].as_array().unwrap().len(),
                2
            );
        }

        #[test]
        fn a_base_that_is_not_the_head_is_409_with_the_head_and_stores_nothing() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "one"));
            for base in [None, Some(2)] {
                let (status, error, body) = refused(write(&rig, "mine", base, sent("mine", "two")));
                assert_eq!(
                    (status, error.as_str(), &body["head"]),
                    (409, "base", &json!(1))
                );
            }
            assert_eq!(
                refused(write(&rig, "mine", Some(2), sent("mine", "two"))).2["reason"],
                "mine's head is 1, not 2: read its versions and write on its head"
            );
            let (_, error, body) = refused(write(&rig, "other", Some(1), sent("other", "one")));
            assert_eq!((error.as_str(), &body["head"]), ("base", &Value::Null));
            assert_eq!(versions(&rig, "mine")["head"], 1);
            assert!(rig.installed.versions("other").is_err());
        }

        /// Offline, each write fails its check's `packages` step after its runs started.
        #[test]
        fn a_failed_first_write_leaves_no_run_and_a_held_ids_keeps_its_own() {
            let rig = Rig::new();
            let home = rig.state().join("plugins/mine");
            assert_eq!(
                refused(write(&rig, "mine", None, sent("mine", "one"))).0,
                503
            );
            assert!(!home.exists(), "a failed first write leaves nothing");
            stored(&rig, "mine", sent("mine", "one"));
            std::fs::create_dir_all(home.join("run")).unwrap();
            std::fs::write(home.join("run/tsc.log"), "started pid 41\n").unwrap();
            assert_eq!(
                refused(write(&rig, "mine", Some(1), sent("mine", "two"))).0,
                503
            );
            assert!(home.join("1").is_dir() && home.join("run/tsc.log").exists());
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_first_write_its_check_refuses_leaves_no_run() {
            let rig = checked();
            let broken = vec![
                file("main.ts", "const n: number = \"one\";\n"),
                file(MANIFEST, &manifest("mine", "")),
            ];
            let (status, error, _) = refused(write(&rig, "mine", None, broken));
            assert_eq!((status, error.as_str()), (422, "check"));
            assert!(!rig.state().join("plugins/mine").exists());
        }

        /// Offline, a write not held by `busy` reaches its check and answers 503.
        #[test]
        fn a_write_while_its_id_is_busy_is_409_and_another_ids_is_not() {
            let rig = Rig::new();
            let held = rig.installed.try_busy("mine").unwrap();
            let (status, error, _) = refused(write(&rig, "mine", None, sent("mine", "one")));
            assert_eq!((status, error.as_str()), (409, "busy"));
            assert!(rig.installed.versions("mine").is_err(), "nothing stored");
            let checks = |id: &str| refused(write(&rig, id, None, sent(id, "one"))).0;
            assert_eq!(checks("other"), 503);
            drop(held);
            assert_eq!(checks("mine"), 503);
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_pinned_plugin_stores_a_write_and_answers_seated_null() {
            let rig = checked();
            stored(&rig, "mine", described("one"));
            seat(&rig, "mine", 1, false).unwrap();
            let two = write(&rig, "mine", Some(1), described("two")).unwrap();
            assert_eq!((&two["version"], &two["seated"]), (&json!(2), &Value::Null));
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            let read = versions(&rig, "mine");
            assert_eq!(
                (&read["head"], &read["seated"], &read["follow"]),
                (&json!(2), &json!(1), &json!(false))
            );
        }

        /// `id`'s `files` stored as its next version and not seated, as a
        /// write to a plugin that does not follow its head stores it.
        fn kept(rig: &Rig, id: &str, files: Vec<File>) -> u32 {
            let files = Files::parse(files).unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            rig.installed.store(id, &files, &m, "a note", None).unwrap()
        }

        #[test]
        fn a_pin_holds_its_version_and_a_seat_that_follows_takes_another() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            let row = seat(&rig, "mine", 1, false).unwrap();
            assert_eq!(
                (&row["id"], &row["enabled"]),
                (&json!("mine"), &json!(true))
            );
            kept(&rig, "mine", described("two"));
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            let read = versions(&rig, "mine");
            assert_eq!(
                (&read["head"], &read["seated"], &read["follow"]),
                (&json!(2), &json!(1), &json!(false))
            );

            seat(&rig, "mine", 2, true).unwrap();
            assert_eq!(serving(&rig, "mine").as_deref(), Some("two"));
            let read = versions(&rig, "mine");
            assert_eq!(
                (&read["seated"], &read["follow"]),
                (&json!(2), &json!(true))
            );
            let (status, error, body) = refused(seat(&rig, "mine", 3, true));
            assert_eq!((status, error.as_str()), (404, "version"));
            assert_eq!(body["reason"], "mine has no version 3");
            assert_eq!(refused(seat(&rig, "none", 1, true)).1, "version");
        }

        #[test]
        fn a_seat_that_starts_nothing_still_frames_the_record_it_changed() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            rig.moved();
            seat(&rig, "mine", 1, false).unwrap();
            assert_eq!(rig.moved(), 1, "the live version pinned");
            rig.life("disable", "mine").unwrap();
            rig.moved();
            seat(&rig, "mine", 1, true).unwrap();
            assert_eq!(rig.moved(), 1, "a disabled plugin's version seated");
        }

        /// A seat frames each product's read, so a pane over one reads the
        /// version seated, its throw included, with no read from outside.
        #[test]
        fn a_seat_frames_its_products_reads() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            kept(&rig, "mine", described("two"));
            rig.framed();
            seat(&rig, "mine", 2, true).unwrap();
            let framed = rig.framed();
            assert!(framed.iter().any(|p| p == "get/mine.level"), "{framed:?}");
            rig.life("disable", "mine").unwrap();
            let framed = rig.framed();
            assert!(framed.iter().any(|p| p == "get/mine.level"), "{framed:?}");
        }

        /// Show as table (Fault2): a written product's rows, served once,
        /// are served by `store_only=1` once the next version throws,
        /// stamped when they were served; a read never served is 409.
        #[test]
        fn heavy_store_only_serves_a_written_products_last_rows_past_a_throw() {
            use arrow::array::AsArray;
            use arrow::datatypes::Float64Type;
            use taji_brokerage::{DataProduct, Get, Policy};

            const ID: &str = "keptrows";
            const SOURCE: &str = "[[sources]]\nid = \"keptrows\"\nreads = [{ class = \"index\", product = \"keptrows.level\", span = \"history\" }]\n";
            const THROWS: &str = "import { plugin } from \"@taji/process\";\n\nconst p = plugin();\np.read(\"keptrows.level\", async () => {\n  throw new Error(\"no level here\");\n});\np.run();\n";
            let rig = Rig::new();
            let config = crate::trading::config::for_accounts(&[], rig.state(), None);
            let hub = taji_trading::hub::Hub::boot(
                &config,
                rig.rt.handle().clone(),
                rig.registry.vendors(),
            );
            stored(&rig, ID, plugin(ID, SOURCE));
            let product = DataProduct::of_wire("keptrows.level").expect("registered");
            let now = taji_types::clock::now().as_second();
            let read = || {
                let ask = Get::new(product, vec![crate::it("index:$TOY")], now);
                rig.rt.block_on(hub.get(&ask, &Policy::default(), now))
            };
            assert!(matches!(read(), Ok(Ok(_))), "version 1 serves its row");
            let throws = vec![
                file("main.ts", THROWS),
                file(MANIFEST, &manifest(ID, SOURCE)),
            ];
            assert_eq!(stored(&rig, ID, throws), 2);
            assert!(!matches!(read(), Ok(Ok(_))), "version 2 throws");

            let held =
                |query: &str| crate::wire::data::served_own(product, query, &rig.state(), now);
            let reply = held("symbols=index:$TOY&store_only=1");
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
            let level = batch.column_by_name("level").expect("its column");
            assert_eq!(level.as_primitive::<Float64Type>().values(), &[1.0]);
            assert_eq!(
                batch.schema().metadata()["source"],
                r#"{"index:$TOY":"store"}"#
            );
            // `level`'s row is at 1700000000, knowable when it was served.
            let rows = |query: &str| {
                let reply = held(query);
                assert_eq!(reply.status, 200, "{query}");
                (taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream")).num_rows()
            };
            assert_eq!(rows("symbols=index:$TOY&store_only=1&at=1700000060"), 0);
            assert_eq!(rows("symbols=index:$TOY&store_only=1&from=1700000001"), 0);
            assert_eq!(rows("symbols=index:$TOY&store_only=1&to=1700000000"), 0);
            assert_eq!(
                rows("symbols=index:$TOY&store_only=1&from=1700000000&to=1700000001"),
                1
            );
            // Knowable when it was served, so an `at` after that serves it.
            assert_eq!(
                rows(&format!("symbols=index:$TOY&store_only=1&at={}", now + 60)),
                1
            );
            let never = held("symbols=index:$NONE&store_only=1");
            let body: Value = serde_json::from_slice(&never.body).unwrap();
            assert_eq!(
                (never.status, &body["error"]),
                (409, &json!("fetch_first")),
                "{body}"
            );
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_write_to_a_disabled_plugin_stores_and_seats_nothing() {
            let rig = checked();
            stored(&rig, "mine", described("one"));
            rig.life("disable", "mine").unwrap();
            rig.moved();
            let two = write(&rig, "mine", Some(1), described("two")).unwrap();
            assert_eq!(
                rig.moved(),
                1,
                "a disabled plugin's write frames its record"
            );
            assert_eq!((&two["version"], &two["seated"]), (&json!(2), &Value::Null));
            assert_eq!(serving(&rig, "mine"), None);
            seat(&rig, "mine", 1, true).unwrap();
            assert_eq!(
                serving(&rig, "mine"),
                None,
                "the seat starts nothing the trader stopped"
            );
            assert_eq!(rig.row("mine").unwrap()["reason"], "disabled");
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_seat_refused_after_the_store_answers_its_refusal_and_keeps_the_version() {
            let rig = checked();
            // It passes its check in `check-<random>/`, and throws before its hello in `1/`.
            let starts =
                "if (!import.meta.url.includes(\"/check-\")) throw new Error(\"no start\");\n";
            let files = vec![
                file(MANIFEST, &manifest("mine", "")),
                file("main.ts", &format!("{starts}{}", level("mine"))),
            ];
            rig.moved();
            let (status, error, _) = refused(write(&rig, "mine", None, files.clone()));
            assert_eq!((status, error.as_str()), (502, "start"));
            assert_eq!(rig.moved(), 1, "its row lists the stored head");
            let read = versions(&rig, "mine");
            assert_eq!((&read["head"], &read["seated"]), (&json!(1), &Value::Null));
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(
                refused(write(&rig, "mine", Some(1), files)).1,
                "start",
                "the head's files seat again"
            );
        }

        /// The reason of a refused write, which must be 422 `check`, and
        /// `<state>/plugins/mine` not there: nothing stored and nothing left.
        fn unchecked(rig: &Rig, files: Vec<File>) -> (String, Value) {
            let (status, error, body) = refused(write(rig, "mine", None, files));
            assert_eq!((status, error.as_str()), (422, "check"), "{body}");
            assert!(
                !rig.state().join("plugins/mine").exists(),
                "a refused check leaves no directory: {body}"
            );
            assert!(rig.installed.versions("mine").is_err(), "nothing stored");
            (body["reason"].as_str().unwrap().to_string(), body)
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_type_error_and_a_lint_error_are_each_422_with_file_and_line_and_leave_no_directory() {
            let rig = checked();
            let below = u32::try_from(level("mine").lines().count()).unwrap();
            for (added, at, step, rule) in [
                (
                    "export const level: number = \"one\";\n",
                    below + 1,
                    "types",
                    "TS2322",
                ),
                (
                    "export let same = 1;\nsame = same;\n",
                    below + 2,
                    "lint",
                    "lint/correctness/noSelfAssign",
                ),
            ] {
                let files = vec![
                    file(MANIFEST, &manifest("mine", "")),
                    file("main.ts", &format!("{}{added}", level("mine"))),
                ];
                let (reason, body) = unchecked(&rig, files);
                let found = &body["report"]["diagnostics"][0];
                assert_eq!(
                    (&found["file"], &found["line"], &found["rule"]),
                    (&json!("main.ts"), &json!(at), &json!(rule)),
                    "{body}"
                );
                assert!(
                    reason.starts_with(&format!("{step}: main.ts:{at}:")),
                    "{body}"
                );
                assert_eq!(
                    body["fix"],
                    "change each file at the line its diagnostic names"
                );
            }
        }

        /// ruff refuses a syntax error under its own kebab-case code; it is
        /// still the linter's finding.
        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_python_syntax_error_is_said_under_lint() {
            let rig = Rig::on(crate::python::runtime(), taji_host::proxy::system);
            let python = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n\n[process.python]\n";
            let files = vec![file("main.py", "def f(:\n"), file(MANIFEST, python)];
            let (reason, body) = unchecked(&rig, files);
            assert!(
                reason.starts_with("lint: main.py:1:7 invalid-syntax: "),
                "{body}"
            );
            assert_eq!(steps(&body)[..2], ["packages ok", "lint fail"], "{body}");
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_package_that_does_not_exist_is_422_naming_packages() {
            let rig = Rig::on(Err("no Python in a test".into()), taji_host::proxy::system);
            typescript_checkers(&rig.state());
            let mut files = plugin("mine", "");
            let absent = r#"{"dependencies": {"taji-written-check-no-such-package": "^1.0.0"}}"#;
            files.push(file("package.json", absent));
            let (reason, body) = unchecked(&rig, files);
            assert!(reason.starts_with("packages: "), "{body}");
            assert_eq!(steps(&body), ["packages fail"]);
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_write_whose_declaration_equals_the_heads_resolves_nothing_and_holds_its_lock() {
            let mut rig = Rig::on(Err("no Python in a test".into()), taji_host::proxy::system);
            typescript_checkers(&rig.state());
            let declared = file(
                "package.json",
                r#"{"dependencies": {"is-number": "7.0.0"}}"#,
            );
            let version = |words: &str| {
                let mut files = described(words);
                files.push(declared.clone());
                files
            };
            let one = write(&rig, "mine", None, version("one")).unwrap();
            assert_eq!(
                one["report"]["lines"][0],
                json!({ "step": "packages", "state": "ok", "text": "resolved" })
            );
            // Any resolve or lay from here on is 503.
            rig.reboot_resolving(crate::install::offline);
            let two = write(&rig, "mine", Some(1), version("two")).unwrap();
            assert_eq!(
                two["report"]["lines"][0]["text"],
                "the head's lock, resolved for the same declaration",
                "{two}"
            );
            assert_eq!(serving(&rig, "mine").as_deref(), Some("two"));
            let lock = |n: u32| {
                crate::wire::to_wire(rig.installed.files("mine", n).unwrap())["lock"].clone()
            };
            assert_eq!(lock(1)["path"], "bun.lock");
            assert_eq!(lock(2), lock(1));
            let linked = rig.state().join("plugins/mine/2/node_modules/is-number");
            assert!(linked.is_dir(), "its link names the environment laid");
        }

        #[test]
        fn a_writes_check_frames_its_id_checking_then_not() {
            let rig = Rig::new();
            rig.moved();
            let (status, _, _) = refused(write(&rig, "mine", None, plugin("mine", "")));
            assert_eq!(status, 503);
            assert_eq!(
                rig.told(),
                (0, 2),
                "its check began and ended, reseating nothing"
            );
            assert_eq!(rig.registry.checks("mine"), None);
        }

        /// A backend whose checkers are laid and which declares no package
        /// runs no registry run: its write asks no sandbox with a proxy.
        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_write_laying_nothing_on_a_host_without_the_network_sandbox_stores_and_seats() {
            let mut rig = checked();
            rig.reboot_on(Arc::new(shut));
            let one = write(&rig, "mine", None, described("one")).unwrap();
            assert_eq!(steps(&one)[..3], ["packages ok", "lint ok", "types ok"]);
            assert_eq!(one["seated"], 1, "{one}");
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
        }

        /// One whose checkers must be laid asks it, and is refused with its sentence.
        #[test]
        fn a_write_that_must_lay_on_a_host_without_the_network_sandbox_is_500_with_its_sentence() {
            let mut rig = Rig::new();
            rig.reboot_on(Arc::new(shut));
            let (status, error, body) = refused(write(&rig, "mine", None, plugin("mine", "")));
            assert_eq!(
                (status, error.as_str(), &body["reason"]),
                (500, "checker", &json!(SHUT))
            );
            assert!(!rig.state().join("plugins/mine").exists());
            assert!(rig.installed.versions("mine").is_err());
        }

        #[test]
        fn with_no_checkers_laid_and_no_network_a_typescript_write_is_503_naming_npm() {
            let rig = Rig::new();
            let (status, error, body) = refused(write(&rig, "mine", None, plugin("mine", "")));
            assert_eq!((status, error.as_str()), (503, "network"), "{body}");
            assert_eq!(
                body["reason"],
                "mine needs the network once, to lay the TypeScript checkers: registry.npmjs.org could not be reached. Nothing was stored."
            );
            assert!(!rig.state().join("plugins/mine").exists());
            assert!(rig.installed.versions("mine").is_err());
        }

        #[test]
        #[ignore = "runs Python: python_gate.sh"]
        fn with_no_checkers_laid_and_no_network_a_python_write_is_503_naming_pypi() {
            let rig = Rig::on(crate::python::runtime(), crate::install::offline);
            let python = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n\n[process.python]\n";
            let files = vec![
                file("main.py", "import taji\n\ntaji.plugin().run()\n"),
                file(MANIFEST, python),
            ];
            let (status, error, body) = refused(write(&rig, "mine", None, files));
            assert_eq!((status, error.as_str()), (503, "network"), "{body}");
            assert_eq!(
                body["reason"],
                "mine needs the network once, to lay the Python checkers: pypi.org could not be reached. Nothing was stored."
            );
            assert!(!rig.state().join("plugins/mine").exists());
            assert!(rig.installed.versions("mine").is_err());
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_backend_whose_fixture_cannot_be_halved_is_422_naming_prefix() {
            let rig = checked();
            let one = "{\"item\": \"equity:TOY\"}\n{\"knowable_utc\": 1700000000, \"rows\": []}\n";
            let files = vec![
                file("fixtures/quotes.jsonl", one),
                file("main.ts", &level("mine")),
                file(MANIFEST, &manifest_reading("mine", "\"quotes\"", "")),
            ];
            let (reason, body) = unchecked(&rig, files);
            assert!(reason.starts_with("prefix: nothing compared"), "{body}");
            assert!(steps(&body).contains(&"prefix fail".to_string()), "{body}");
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_backend_reading_a_product_with_no_fixture_is_422_naming_it() {
            let rig = checked();
            let files = vec![
                file("main.ts", &level("mine")),
                file(MANIFEST, &manifest_reading("mine", "\"quotes\"", "")),
            ];
            let (reason, body) = unchecked(&rig, files);
            assert_eq!(
                (reason.as_str(), &body["fix"]),
                (
                    "rows: `quotes` is a product taji-plugin.toml reads, and no fixture holds it: the kernel's are bars and chains",
                    &json!("write fixtures/quotes.jsonl, or stop reading `quotes`")
                )
            );
        }

        #[test]
        fn a_backend_drawn_by_a_layer_runs_no_fixture_step_past_read() {
            let tmp = tempfile::tempdir().unwrap();
            let layer = "[[ui.layers]]\nid = \"mine.walls\"\nlabel = \"Walls\"\nproduct = \"mine.level\"\nrenderer = \"taji.levels\"\n";
            let files = Files::parse(plugin("mine", layer)).unwrap();
            let dir = tmp.path().join("check");
            files.lay(&dir).unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            let with = crate::written::fixture_steps(
                &m,
                &dir,
                tmp.path().join("out"),
                tmp.path().join("state"),
            )
            .unwrap();
            let said = crate::plugin_check::report(&dir, &with).lines;
            let steps: Vec<&str> = said.iter().map(|l| l.step.as_str()).collect();
            assert_eq!(
                steps,
                ["manifest", "hello", "rows", "determinism", "prefix", "read"],
                "{said:?}"
            );
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_source_passes_on_hello_alone() {
            let rig = checked();
            let written = write(&rig, "mine", None, reaching(r#""a.example.com""#)).unwrap();
            assert_eq!(
                steps(&written),
                [
                    "packages ok",
                    "lint ok",
                    "types ok",
                    "manifest ok",
                    "hello ok"
                ],
                "{written}"
            );
            assert_eq!(written["seated"], 1);
        }

        #[test]
        fn a_manifest_admit_refuses_is_409_manifest() {
            let rig = Rig::new();
            let (status, error, body) = refused(write(&rig, "mine", None, sent("other", "")));
            assert_eq!((status, error.as_str()), (409, "manifest"));
            assert_eq!(
                body["reason"],
                "`id` is `other`; this write is to `mine`: set `id = \"mine\"`"
            );
            let (_, error, body) = refused(write(
                &rig,
                "mine",
                None,
                plugin("mine", "claims = [\"desk\"]\n"),
            ));
            assert_eq!(error, "manifest");
            assert_eq!(
                body["reason"],
                "plugin mine: claims `desk`, which the kernel serves"
            );
            assert_eq!(
                refused(write(&rig, "mine", None, vec![file(MANIFEST, "id = ")])).1,
                "manifest"
            );
            assert_eq!(
                refused(write(&rig, "mine", None, vec![file("a.py", "")])).1,
                "bad_args"
            );
            for path in [".npmrc", "tsconfig.json"] {
                let mut files = sent("mine", "");
                files.push(file(path, ""));
                let (status, error, body) = refused(write(&rig, "mine", None, files));
                assert_eq!((status, error.as_str()), (409, "manifest"), "{body}");
            }
            assert!(rig.installed.versions("mine").is_err(), "nothing stored");

            let level = |unit: &str| {
                let text = manifest("mine", "").replace(
                    "name = \"level\", type = \"float\"",
                    &format!("name = \"level\", type = \"float\"{unit}"),
                );
                Files::parse(vec![file("main.ts", ""), file(MANIFEST, &text)]).unwrap()
            };
            let one = level("");
            let m = Manifest::try_parse(one.manifest()).unwrap();
            (rig.installed.store("mine", &one, &m, "", None)).unwrap();
            let parsed = |unit: &str| {
                let files = level(unit).0.into_iter();
                let files = files.map(|(path, text)| File { path, text });
                (rig.installed.parsed("mine", files.collect())).map(drop)
            };
            assert_eq!(parsed(", unit = \"ratio\"").map_err(|r| r.status), Ok(()));
            let refusal =
                parsed(", unit = \"percent\"").expect_err("a sum over it is 100 times under");
            let body: Value = serde_json::from_slice(&refusal.body).unwrap();
            assert_eq!(body["error"], "manifest");
            assert_eq!(
                body["reason"],
                "product level: `level` states percent, where the version before states no unit: a sum over it that a view holds would come out 100 times over or under, so serve the new figure as a column of another name"
            );
        }

        /// `mine` reaching `hosts`, a TOML array's items.
        fn reaching(hosts: &str) -> Vec<File> {
            plugin("mine", &format!("[grants.net]\nhosts = [{hosts}]\n"))
        }

        #[test]
        fn a_written_plugin_is_listed_as_one_with_the_hosts_its_seat_added() {
            let rig = Rig::new();
            stored(&rig, "mine", reaching(r#""a.example.com""#));
            let row = rig.row("mine").unwrap();
            assert_eq!(
                (&row["source"], row.get("publisher"), &row["enabled"]),
                (&json!("written"), None, &json!(true))
            );
            assert_eq!(
                row["written"],
                json!({ "head": 1, "seated": 1, "follow": true, "hosts": ["a.example.com"], "added": [], "upstream": null })
            );

            let both = r#""b.example.com", "a.example.com""#;
            stored(&rig, "mine", reaching(both));
            assert_eq!(
                rig.row("mine").unwrap()["written"],
                json!({ "head": 2, "seated": 2, "follow": true, "hosts": ["a.example.com", "b.example.com"], "added": ["b.example.com"], "upstream": null })
            );

            seat(&rig, "mine", 2, false).unwrap();
            let pinned = rig.row("mine").unwrap();
            assert_eq!(
                pinned["written"]["added"],
                json!(["b.example.com"]),
                "a pin of the version serving seats nothing, so what its seat added stands"
            );
            assert_eq!(
                pinned["written"]["follow"],
                json!(false),
                "a pin of the version serving seats nothing, yet its row says it no longer follows"
            );
            seat(&rig, "mine", 1, false).unwrap();
            kept(&rig, "mine", reaching(r#""c.example.com""#));
            assert_eq!(
                rig.row("mine").unwrap()["written"],
                json!({ "head": 3, "seated": 1, "follow": false, "hosts": ["a.example.com"], "added": [], "upstream": null }),
                "a pinned plugin's row names the head stored past it"
            );

            rig.life("disable", "mine").unwrap();
            let row = rig.row("mine").unwrap();
            assert_eq!(
                (&row["source"], &row["enabled"], row.get("publisher")),
                (&json!("written"), &json!(false), None)
            );
            assert_eq!(
                row["written"],
                json!({ "head": 3, "seated": 1, "follow": false, "hosts": ["a.example.com"], "added": [], "upstream": null })
            );
        }

        /// `mine`'s process id while it runs, off its pid file.
        fn pid(rig: &Rig) -> String {
            let file = std::fs::read_to_string(rig.state().join("plugins/mine/pid")).unwrap();
            file.split(' ').next().unwrap().to_string()
        }

        fn alive(pid: &str) -> bool {
            std::process::Command::new("kill")
                .args(["-0", pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        }

        /// `mine`'s record as `plugins.json` holds it.
        fn record(rig: &Rig) -> Record {
            lock(&rig.installed.records).get("mine").cloned().unwrap()
        }

        #[test]
        fn the_boot_seats_an_enabled_written_plugins_seated_version_and_no_disabled_one() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            stored(&rig, "mine", described("two"));
            seat(&rig, "mine", 1, false).unwrap();
            rig.reboot();
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            let row = rig.row("mine").unwrap();
            assert_eq!(
                (&row["enabled"], &row["source"], &row["written"]),
                (
                    &json!(true),
                    &json!("written"),
                    &json!({ "head": 2, "seated": 1, "follow": false, "hosts": [], "added": [], "upstream": null })
                )
            );
            rig.life("disable", "mine").unwrap();
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(rig.row("mine").unwrap()["reason"], "disabled");
        }

        #[test]
        fn disable_stops_a_written_plugin_and_enable_starts_its_seated_version() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            let first = pid(&rig);
            assert!(alive(&first), "its seat started it");
            let row = rig.life("disable", "mine").unwrap();
            assert_eq!(
                (&row["enabled"], &row["reason"]),
                (&json!(false), &json!("disabled"))
            );
            assert_eq!(serving(&rig, "mine"), None);
            assert!(!alive(&first), "disable stops its process");

            stored(&rig, "mine", described("two"));
            assert_eq!(
                serving(&rig, "mine"),
                None,
                "a disabled plugin's seat starts nothing"
            );
            let row = rig.life("enable", "mine").unwrap();
            assert_eq!(
                (&row["enabled"], &row["written"]["seated"]),
                (&json!(true), &json!(2))
            );
            assert_eq!(serving(&rig, "mine").as_deref(), Some("two"));
            assert!(alive(&pid(&rig)), "enable starts it");
            assert_eq!(record(&rig).written.unwrap().served, Some(2));
            assert!(record(&rig).enabled);
        }

        #[test]
        fn added_is_against_the_version_that_last_started() {
            let mut rig = Rig::new();
            stored(&rig, "mine", reaching(r#""a.example.com""#));
            rig.life("disable", "mine").unwrap();
            stored(
                &rig,
                "mine",
                reaching(r#""a.example.com", "b.example.com""#),
            );
            let three = r#""a.example.com", "b.example.com", "c.example.com""#;
            stored(&rig, "mine", reaching(three));
            assert_eq!(
                record(&rig).written.unwrap().served,
                Some(1),
                "a seat that starts nothing"
            );

            let row = rig.life("enable", "mine").unwrap();
            assert_eq!(
                row["written"]["added"],
                json!(["b.example.com", "c.example.com"]),
                "against version 1, the last to start"
            );
            assert_eq!(record(&rig).written.unwrap().served, Some(3));

            rig.life("disable", "mine").unwrap();
            let four = r#""a.example.com", "b.example.com", "c.example.com", "d.example.com""#;
            stored(&rig, "mine", reaching(four));
            // Enabled on disk with version 4 seated and never started.
            (rig.installed)
                .keep_with(|records| records.get_mut("mine").unwrap().enabled = true)
                .unwrap();
            rig.reboot();
            assert_eq!(
                rig.row("mine").unwrap()["written"]["added"],
                json!(["d.example.com"]),
                "the boot's seat, against version 3"
            );
            assert_eq!(
                record(&rig).written.unwrap().served,
                Some(3),
                "the boot's seat starts nothing"
            );
        }

        #[test]
        fn uninstall_of_a_written_plugin_is_400_and_changes_nothing() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            let (status, error, body) = refused(rig.life("uninstall", "mine"));
            assert_eq!((status, error.as_str()), (400, "bad_args"));
            assert_eq!(
                body["reason"],
                "mine is a plugin written on this machine, which uninstall does not remove: disable it to stop it"
            );
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            assert!(rig.state().join("plugins/mine/1").is_dir());
            assert_eq!(versions(&rig, "mine")["head"], 1);
        }

        /// `mine`'s version `n`'s manifest rewritten by `edit` on disk; with
        /// `stored`, its record's `sha256` made the new files', as though
        /// its write had stored them.
        fn edited(rig: &Rig, n: u32, edit: impl Fn(String) -> String, stored: bool) {
            let dir = rig.state().join(format!("plugins/mine/{n}"));
            let text = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
            std::fs::write(dir.join(MANIFEST), edit(text)).unwrap();
            if stored {
                let sha256 = crate::written::Files::read(&dir).unwrap().sha256();
                (rig.installed)
                    .keep_with(|records| {
                        let w = records.get_mut("mine").unwrap().written.as_mut().unwrap();
                        w.versions.iter_mut().find(|v| v.n == n).unwrap().sha256 = sha256;
                    })
                    .unwrap();
            }
        }

        /// A verb, which a write refuses and a load does not.
        fn verb(text: String) -> String {
            format!(
                "{text}\n[[kernel.verbs]]\nroute = \"mine/say\"\ndescription = \"Says hi.\"\nschema = {{ type = \"object\" }}\nscopes = [\"local\"]\n"
            )
        }

        /// `mine`'s held refusal at boot, which must be [`Held::Stale`] of
        /// version 1: its `why`.
        fn stale(rig: &Rig) -> String {
            let held = lock(&rig.installed.refused).get("mine").cloned();
            let Some(Held::Stale { version: 1, why }) = held else {
                panic!("held stale at 1: {held:?}");
            };
            why
        }

        #[test]
        fn a_version_whose_files_are_not_its_writes_is_not_seated_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            edited(&rig, 1, verb, false);
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            let dir = rig.state().join("plugins/mine/1");
            assert_eq!(
                stale(&rig),
                format!(
                    "{}: its files are not those mine@1 was written with: write them again as a new version",
                    dir.display()
                )
            );
        }

        #[test]
        fn a_version_the_write_would_refuse_is_not_seated_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            edited(&rig, 1, verb, true);
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(
                stale(&rig),
                "[[kernel.verbs]] `mine/say`: a written plugin adds no verb; it serves its products, read as `get/mine.<name>`, so drop the row"
            );
        }

        /// Data5: a stored version granting a read no need names is held at
        /// launch with the sentence a write of it is refused (409 `manifest`), not seated.
        #[test]
        fn a_stored_written_version_past_its_needs_is_held_at_launch() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            let past =
                |text: String| text.replace("reads = [\"bars\"]", "reads = [\"bars\", \"chains\"]");
            let why = "grants: reads `chains`, which no need names: state a need for it, a `needs` row of the [[products]] or [[kernel.indicators]] row that reads it, a [[ui.panes]] `reads` route `/get/chains` or a [[ui.layers]] `product`, or drop it from [grants] reads";
            let files: Vec<File> = (described("two").into_iter())
                .map(|f| match f.path.as_str() {
                    MANIFEST => file(MANIFEST, &past(f.text.clone())),
                    _ => f,
                })
                .collect();
            let files = Files::parse(files).unwrap();
            assert_eq!(
                crate::written::admit("mine", &files, &rig.registry).map(drop),
                Err(why.to_owned()),
                "a write's rule"
            );
            edited(&rig, 1, past, true);
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(stale(&rig), why);
        }

        #[test]
        fn seat_and_enable_of_a_version_whose_files_changed_are_409_manifest() {
            let rig = Rig::new();
            stored(&rig, "mine", described("one"));
            stored(&rig, "mine", described("two"));
            edited(&rig, 1, verb, false);
            let (status, error, _) = refused(seat(&rig, "mine", 1, true));
            assert_eq!((status, error.as_str()), (409, "manifest"));
            assert_eq!(serving(&rig, "mine").as_deref(), Some("two"));
            assert_eq!(versions(&rig, "mine")["seated"], 2);

            rig.life("disable", "mine").unwrap();
            edited(&rig, 2, verb, true);
            let (status, error, body) = refused(rig.life("enable", "mine"));
            assert_eq!((status, error.as_str()), (409, "manifest"));
            assert_eq!(
                body["reason"],
                "[[kernel.verbs]] `mine/say`: a written plugin adds no verb; it serves its products, read as `get/mine.<name>`, so drop the row"
            );
            assert_eq!(serving(&rig, "mine"), None);
        }

        #[test]
        fn a_seated_version_that_no_longer_loads_is_held_stale_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            let toml = rig.state().join("plugins/mine/1").join(MANIFEST);
            edited(
                &rig,
                1,
                |text| text.replace("\"main.ts\"", "\"gone.ts\""),
                true,
            );
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            let held = lock(&rig.installed.refused).get("mine").cloned();
            let Some(Held::Stale { version, why }) = held else {
                panic!("held stale: {held:?}");
            };
            assert_eq!(version, 1);
            let row = rig.row("mine").unwrap();
            assert_eq!(
                (&row["enabled"], &row["reason"]),
                (
                    &json!(false),
                    &json!(format!("mine@1 no longer loads: {why}"))
                )
            );
            assert!(record(&rig).enabled, "held, not disabled");
            assert_eq!(versions(&rig, "mine")["seated"], 1);
            assert!(toml.is_file(), "its version stays");
        }

        /// A `taji` range this kernel is outside, as a later API leaves one stored under an earlier.
        fn earlier(text: String) -> String {
            text.replace(">=0.4, <0.5", ">=0.1, <0.2")
        }

        #[test]
        fn a_stored_version_is_never_asked_its_range_again_and_a_write_is() {
            let pane = || {
                vec![
                    file(
                        MANIFEST,
                        "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\nabout = \"one\"\ntaji = \">=0.4, <0.5\"\n\n[ui]\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n",
                    ),
                    file("ui/plugin.tsx", ""),
                ]
            };
            for files in [described("one"), pane()] {
                let mut rig = Rig::new();
                let parsed = Files::parse(files.clone()).unwrap();
                let m = Manifest::try_parse(parsed.manifest()).unwrap();
                (rig.installed.store("mine", &parsed, &m, "", None)).unwrap();
                let dir = rig.state().join("plugins/mine/1/.pane");
                std::fs::create_dir(&dir).unwrap();
                std::fs::write(dir.join("plugin.js"), "").unwrap();
                edited(&rig, 1, earlier, true);
                seat(&rig, "mine", 1, true).expect("seated on what its write asked");
                rig.reboot();
                assert_eq!(serving(&rig, "mine").as_deref(), Some("one"), "launched");
                assert_eq!(lock(&rig.installed.refused).get("mine"), None);

                let sent = (files.into_iter())
                    .map(|f| file(&f.path, &earlier(f.text.clone())))
                    .collect();
                let (status, error, body) = refused(write(&rig, "mine", Some(1), sent));
                assert_eq!((status, error.as_str()), (409, "manifest"));
                assert_eq!(
                    body["reason"],
                    format!(
                        "its taji-plugin.toml asks for taji `>=0.1, <0.2`; this kernel speaks {}",
                        taji_plugin::API
                    )
                );
            }
        }

        /// `mine`'s held refusal at boot, which must be [`Held::Refused`]:
        /// its sentence, which its row reads as it is.
        fn refused_at_boot(rig: &Rig) -> String {
            let held = lock(&rig.installed.refused).get("mine").cloned();
            let Some(Held::Refused(why)) = held else {
                panic!("held refused: {held:?}");
            };
            assert_eq!(rig.row("mine").unwrap()["reason"], json!(why));
            why
        }

        #[test]
        fn a_written_plugin_on_a_host_without_a_sandbox_is_refused_with_the_gates_sentence_at_boot()
        {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            rig.reboot_on(std::sync::Arc::new(|_| {
                Err("no sandbox on this host".into())
            }));
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(refused_at_boot(&rig), "no sandbox on this host");
            assert_eq!(versions(&rig, "mine")["seated"], 1);
        }

        /// The sentence of a host whose sandbox holds a process with no
        /// network and refuses one with a proxy, as stock Ubuntu does from a
        /// terminal without `slirp4netns`.
        const SHUT: &str = "a plugin with network access: no sandbox: needs `slirp4netns`";

        /// That host's sandbox gate.
        fn shut(network: bool) -> taji_host::Gate {
            if network {
                Err(SHUT.into())
            } else {
                Ok(taji_host::Backend::Unsandboxed)
            }
        }

        /// Windows' sandbox gate.
        fn container(_: bool) -> taji_host::Gate {
            Ok(taji_host::Backend::ProcessContainer)
        }

        #[test]
        fn windows_container_refuses_a_typescript_backend_and_an_npm_package_at_the_write() {
            let mut rig = Rig::new();
            rig.reboot_on(Arc::new(container));
            let (status, error, body) = refused(write(&rig, "mine", None, described("one")));
            assert_eq!((status, error.as_str()), (409, "manifest"));
            assert_eq!(
                body["reason"],
                "[process.bun]: Windows' process isolation runs no TypeScript backend (oven-sh/bun#48581), so write it on Python: `run = [\"main.py\"]` and `[process.python]`"
            );
            let pane = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n";
            let files = vec![
                file(MANIFEST, pane),
                file("ui/plugin.tsx", ""),
                file(
                    "package.json",
                    r#"{"dependencies": {"left-pad": "^1.3.0"}}"#,
                ),
            ];
            let (status, error, body) = refused(write(&rig, "mine", None, files));
            assert_eq!((status, error.as_str()), (409, "manifest"));
            assert_eq!(
                body["reason"],
                "`package.json` declares `left-pad`: Windows' process isolation lays no npm package (oven-sh/bun#48581), so drop its `dependencies`; a pane imports `react` and `@taji/plugin` without them"
            );
            assert!(rig.row("mine").is_none());
        }

        #[test]
        fn a_typescript_backend_written_before_is_refused_at_boot_under_windows_container() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            rig.reboot_on(Arc::new(container));
            assert_eq!(serving(&rig, "mine"), None);
            assert!(refused_at_boot(&rig).starts_with("[process.bun]: Windows'"));
            assert_eq!(versions(&rig, "mine")["seated"], 1);
        }

        #[test]
        fn a_written_plugin_reaching_a_host_is_refused_with_the_network_gates_sentence_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", reaching(r#""a.example.com""#));
            stored(&rig, "ours", plugin("ours", "about = \"ours\"\n"));
            rig.reboot_on(Arc::new(shut));
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(refused_at_boot(&rig), SHUT);
            assert_eq!(versions(&rig, "mine")["seated"], 1);
            assert_eq!(serving(&rig, "ours").as_deref(), Some("ours"));
        }

        #[test]
        fn a_written_plugin_whose_runtime_this_host_lacks_is_refused_with_its_sentence_at_boot() {
            let mut rig = Rig::new();
            let python = "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n\n[process.python]\n";
            let files = Files::parse(vec![file("main.py", ""), file(MANIFEST, python)]).unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            rig.installed
                .store("mine", &files, &m, "a note", None)
                .unwrap();
            // Seated where the version's write ran on a host that had Python.
            (rig.installed)
                .keep_with(|records| {
                    records
                        .get_mut("mine")
                        .unwrap()
                        .written
                        .as_mut()
                        .unwrap()
                        .seated = Some(1);
                })
                .unwrap();
            rig.reboot();
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(refused_at_boot(&rig), "no Python in a test");
        }

        #[test]
        fn a_written_plugin_whose_id_this_launch_holds_is_refused_not_stale_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", described("one"));
            rig.reboot_with(|registry, wake| {
                let dev = "id = \"mine\"\nname = \"Dev\"\nversion = \"0.0.1\"\n";
                registry.add(crate::plugin::tests::of(dev), wake, None);
            });
            let held = lock(&rig.installed.refused).get("mine").cloned();
            assert_eq!(
                held,
                Some(Held::Refused(
                    "`id` `mine` is a plugin this build or TAJI_PLUGINS holds: give this plugin an id of its own".into()
                ))
            );
            assert_eq!(versions(&rig, "mine")["seated"], 1);
        }

        #[test]
        fn a_written_plugin_reaching_a_host_this_launch_claims_is_refused_not_stale_at_boot() {
            let mut rig = Rig::new();
            stored(&rig, "mine", reaching(r#""api.brokery.example""#));
            rig.reboot_with(|registry, wake| {
                registry.add(
                    std::sync::Arc::new(crate::plugin::tests::Brokery),
                    wake,
                    None,
                );
            });
            assert_eq!(serving(&rig, "mine"), None);
            assert_eq!(
                refused_at_boot(&rig),
                "plugin mine: `api.brokery.example` names api.brokery.example, a host of the venue brokery, which only the venue reaches"
            );
        }

        fn edit(file: &str, old: &str, new: &str) -> super::Edit {
            super::Edit {
                file: file.into(),
                old: old.into(),
                new: new.into(),
            }
        }

        fn edit_head(rig: &Rig, base: u32, edits: Vec<super::Edit>) -> Result<Value, Reply> {
            (rig.rt
                .block_on(rig.installed.edit("mine", base, edits, "a note")))
            .map(crate::wire::to_wire)
        }

        #[test]
        fn a_note_past_its_bound_is_refused_by_a_write_and_an_edit_storing_nothing() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "one"));
            let long = "n".repeat(super::MAX_NOTE + 1);
            let said = format!(
                "a note holds at most 1 KiB; this one holds {} bytes",
                long.len()
            );
            for answer in [
                rig.rt.block_on((rig.installed).write(
                    "mine",
                    Some(1),
                    sent("mine", "two"),
                    &long,
                    None,
                )),
                rig.rt.block_on(rig.installed.edit(
                    "mine",
                    1,
                    vec![edit("notes.md", "one", "two")],
                    &long,
                )),
            ] {
                let (status, error, body) = refused(answer.map(crate::wire::to_wire));
                assert_eq!((status, error.as_str()), (400, "bad_args"), "{body}");
                assert_eq!(body["reason"], said.as_str(), "{body}");
            }
            assert_eq!(versions(&rig, "mine")["head"], 1, "nothing stored");
        }

        #[test]
        fn an_edit_whose_second_old_occurs_twice_changes_nothing_and_answers_its_index() {
            let rig = Rig::new();
            let one = sent("mine", "one two two");
            stored(&rig, "mine", one.clone());
            let (status, error, body) = refused(edit_head(
                &rig,
                1,
                vec![edit("notes.md", "one", "1"), edit("notes.md", "two", "2")],
            ));
            assert_eq!(
                (status, error.as_str(), &body["index"], &body["found"]),
                (400, "edit", &json!(1), &json!(2)),
                "{body}"
            );
            assert_eq!(
                body["reason"],
                "edit 1: `old` occurs more than once in `notes.md`: quote enough around it to name one"
            );
            let (_, error, body) = refused(edit_head(&rig, 1, vec![edit("none.md", "a", "b")]));
            assert_eq!(
                (error.as_str(), &body["index"], &body["found"]),
                ("edit", &json!(0), &json!(0))
            );
            let (_, _, body) = refused(edit_head(&rig, 1, vec![edit("notes.md", "three", "3")]));
            assert_eq!(
                (&body["found"], &body["reason"]),
                (
                    &json!(0),
                    &json!(
                        "edit 0: `old` is not in `notes.md`: quote its text as mine@1's files read"
                    )
                )
            );
            let (status, error, body) = refused(edit_head(&rig, 2, vec![]));
            assert_eq!(
                (status, error.as_str(), &body["head"]),
                (409, "base", &json!(1))
            );
            let read = crate::wire::to_wire(rig.installed.files("mine", 1).unwrap());
            assert_eq!(read["files"], json!(one), "nothing applied");
            assert_eq!(versions(&rig, "mine")["head"], 1, "nothing written");
            assert!(!rig.state().join("plugins/mine/2").exists());
            // Every edit applying, the files go on to the write's check, here offline.
            let (status, ..) = refused(edit_head(&rig, 1, vec![edit("notes.md", "one", "1")]));
            assert_eq!(status, 503);
        }

        #[test]
        fn an_edits_overlapping_occurrences_each_count() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "aaa ééé"));
            for old in ["aa", "éé"] {
                let (_, error, body) = refused(edit_head(&rig, 1, vec![edit("notes.md", old, "")]));
                assert_eq!(
                    (error.as_str(), &body["found"]),
                    ("edit", &json!(2)),
                    "{old}"
                );
            }
        }

        /// The count stops at a second place: a long `old` matching at each
        /// of many places is not searched for again at each.
        #[test]
        fn an_edits_old_occurring_many_times_answers_found_two() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "aaaa"));
            let (_, error, body) = refused(edit_head(&rig, 1, vec![edit("notes.md", "a", "")]));
            assert_eq!(
                (error.as_str(), &body["found"], &body["reason"]),
                (
                    "edit",
                    &json!(2),
                    &json!(
                        "edit 0: `old` occurs more than once in `notes.md`: quote enough around it to name one"
                    )
                )
            );
        }

        /// Each edit is held to a write's bounds as it applies, so no edit
        /// after it searches files grown past them.
        #[test]
        fn an_edit_growing_the_files_past_a_writes_bound_is_refused_at_that_edit() {
            let rig = Rig::new();
            let one = sent("mine", "one");
            stored(&rig, "mine", one.clone());
            let grown = "x".repeat(crate::written::MAX_BYTES);
            let (status, error, body) = refused(edit_head(
                &rig,
                1,
                vec![edit("notes.md", "one", &grown), edit("none.md", "a", "b")],
            ));
            assert_eq!((status, error.as_str()), (400, "bad_args"), "{body}");
            let bytes: usize =
                one.iter().map(|f| f.text.len()).sum::<usize>() - 3 + crate::written::MAX_BYTES;
            assert_eq!(
                body["reason"],
                format!(
                    "edit 0: a write holds at most 1024 KiB of text; this edit makes mine@1's files {bytes} bytes"
                )
            );
            assert_eq!(versions(&rig, "mine")["head"], 1, "nothing written");
        }

        /// An edit waits on no other act on its id: it is 409 `busy` before
        /// any of its edits is read.
        #[test]
        fn an_edit_while_its_id_is_busy_is_409_before_its_edits_apply() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "one"));
            let held = rig.installed.try_busy("mine").unwrap();
            let (status, error, _) =
                refused(edit_head(&rig, 1, vec![edit("notes.md", "none", "")]));
            assert_eq!((status, error.as_str()), (409, "busy"));
            drop(held);
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn an_edit_writes_the_heads_files_with_its_replacements_as_the_next_version() {
            let rig = checked();
            stored(&rig, "mine", sent("mine", "one two"));
            let two = edit_head(
                &rig,
                1,
                vec![
                    edit("notes.md", "one", "1"),
                    edit("notes.md", "1 two", "1 2"),
                ],
            )
            .unwrap();
            assert_eq!(
                (&two["name"], &two["seated"]),
                (&json!("mine@2"), &json!(2))
            );
            let read = crate::wire::to_wire(rig.installed.files("mine", 2).unwrap());
            assert_eq!(read["files"], json!(sent("mine", "1 2")));
        }

        fn checks(rig: &Rig, id: &str, files: Vec<File>) -> Result<Value, Reply> {
            (rig.rt.block_on(rig.installed.check_files(id, files))).map(crate::wire::to_wire)
        }

        #[test]
        fn a_check_offline_or_while_its_id_is_busy_stores_nothing_and_leaves_no_directory() {
            let rig = Rig::new();
            let (status, error, _) = refused(checks(&rig, "mine", plugin("mine", "")));
            assert_eq!((status, error.as_str()), (503, "network"));
            let held = rig.installed.try_busy("mine").unwrap();
            let (status, error, _) = refused(checks(&rig, "mine", plugin("mine", "")));
            assert_eq!((status, error.as_str()), (409, "busy"));
            drop(held);
            assert_eq!(
                refused(checks(&rig, "mine", plugin("other", ""))).1,
                "manifest"
            );
            assert!(!rig.state().join("plugins/mine").exists());
            assert!(rig.installed.versions("mine").is_err());
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_check_of_a_failing_version_stores_nothing() {
            let rig = checked();
            stored(&rig, "mine", described("one"));
            let failing = vec![
                file(MANIFEST, &manifest("mine", "")),
                file(
                    "main.ts",
                    &format!("{}export const level: number = \"one\";\n", level("mine")),
                ),
            ];
            let answer = checks(&rig, "mine", failing).unwrap();
            assert_eq!(answer["ok"], false, "{answer}");
            assert_eq!(steps(&answer), ["packages ok", "lint ok", "types fail"]);
            assert_eq!(answer["report"]["diagnostics"][0]["rule"], "TS2322");
            let passing = checks(&rig, "mine", described("two")).unwrap();
            assert_eq!(passing["ok"], true, "{passing}");
            assert_eq!(serving(&rig, "mine").as_deref(), Some("one"));
            assert_eq!(versions(&rig, "mine")["head"], 1, "nothing stored");
            let left: Vec<String> = (std::fs::read_dir(rig.state().join("plugins/mine")).unwrap())
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| {
                    ["check-", "work-", "lint-", "2"]
                        .iter()
                        .any(|p| name.starts_with(p))
                })
                .collect();
            assert_eq!(left, Vec::<String>::new(), "no check directory is left");
            let fresh = checks(&rig, "new", plugin("new", "")).unwrap();
            assert_eq!(fresh["ok"], true, "{fresh}");
            assert!(!rig.state().join("plugins/new").exists());
        }

        fn fork(rig: &Rig, id: &str, from: &str, files: Vec<File>) -> Result<Value, Reply> {
            (rig.rt
                .block_on(rig.installed.write(id, None, files, "a note", Some(from))))
            .map(crate::wire::to_wire)
        }

        /// `ours`' own manifest and script: what a fork of `mine` sends.
        fn ours() -> Vec<File> {
            vec![
                file("main.ts", &level("ours")),
                file(MANIFEST, &manifest("ours", "")),
            ]
        }

        #[test]
        fn a_fork_takes_the_other_plugins_files_under_those_it_sends() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "one"));
            stored(&rig, "mine", sent("mine", "two"));
            let files = |from: &str| {
                let (forked, _) = rig.installed.forked("ours", from, None, ours()).unwrap();
                crate::wire::to_wire(Files::parse(forked).unwrap().0)
            };
            let mut want = sent("ours", "two");
            want.sort_by(|a, b| a.path.cmp(&b.path));
            let mut want: serde_json::Map<String, Value> = (want.into_iter())
                .map(|f| (f.path, json!(f.text)))
                .collect();
            assert_eq!(files("mine"), Value::Object(want.clone()), "the head's");
            want["notes.md"] = json!("one");
            assert_eq!(files("mine@1"), Value::Object(want));
            let mut respelled = ours();
            respelled[1].path = "./taji-plugin.toml".into();
            assert_eq!(
                rig.installed
                    .forked("ours", "mine", None, respelled)
                    .unwrap()
                    .0
                    .len(),
                3,
                "a path naming the same file, spelled otherwise, takes its place"
            );
            let refusal = |from: &str, base: Option<u32>| {
                let reply = rig
                    .installed
                    .forked("ours", from, base, ours())
                    .unwrap_err();
                let body: Value = serde_json::from_slice(&reply.body).unwrap();
                (reply.status, body["error"].as_str().unwrap().to_string())
            };
            assert_eq!(refusal("mine", Some(2)), (400, "bad_args".into()));
            assert_eq!(refusal("none", None), (404, "not_found".into()));
            assert_eq!(refusal("mine@3", None), (404, "version".into()));
            assert_eq!(refusal("mine@x", None), (404, "version".into()));
            let (status, error, body) = refused(fork(&rig, "mine", "mine", sent("mine", "")));
            assert_eq!(
                (status, error.as_str(), &body["head"]),
                (409, "base", &json!(2))
            );
        }

        /// M8 Decision 5: a fork names the version it was taken from, the
        /// head's number where `from` names none; any other version, none.
        #[test]
        fn a_fork_records_its_lineage() {
            let rig = Rig::new();
            stored(&rig, "mine", sent("mine", "one"));
            stored(&rig, "mine", sent("mine", "two"));
            for (from, lineage) in [("mine", "mine@2"), ("mine@1", "mine@1")] {
                let (files, taken) = rig.installed.forked("ours", from, None, ours()).unwrap();
                assert_eq!(taken, lineage);
                let files = Files::parse(files).unwrap();
                let m = Manifest::try_parse(files.manifest()).unwrap();
                (rig.installed
                    .store("ours", &files, &m, "a note", Some(&taken)))
                .unwrap();
            }
            let ours = versions(&rig, "ours");
            let lineage: Vec<&Value> = (ours["versions"].as_array().unwrap().iter())
                .map(|v| &v["from"])
                .collect();
            assert_eq!(lineage, [&json!("mine@2"), &json!("mine@1")], "{ours}");
            let mine = versions(&rig, "mine");
            assert_eq!(mine["versions"][1]["from"], Value::Null, "{mine}");
        }

        /// M12 D5, D8: `from` naming a forkable pane lays its files, the id
        /// filled, and names its version; a core kind it cannot fork is 403.
        #[test]
        fn a_fork_of_the_chain_lays_its_files_with_the_id_filled_and_records_its_version() {
            let rig = Rig::new();
            let chain = builtin::builtin("chain").unwrap();
            let now = format!("chain@{}", builtin::version(chain));
            for from in ["chain", now.as_str()] {
                let (files, taken) = rig
                    .installed
                    .forked("mine", from, None, Vec::new())
                    .unwrap();
                assert_eq!(taken, now);
                let files = Files::parse(files).unwrap();
                assert_eq!(
                    files,
                    Files::parse(builtin::files_for(chain, "mine")).unwrap()
                );
                super::super::admit("mine", &files, &rig.registry).expect("admitted on this build");
            }
            let refusal = |from: &str, base: Option<u32>| {
                let reply = (rig.installed.forked("mine", from, base, Vec::new())).unwrap_err();
                let body: Value = serde_json::from_slice(&reply.body).unwrap();
                (
                    reply.status,
                    body["error"].as_str().unwrap().to_string(),
                    reply.reason(),
                )
            };
            assert_eq!(
                refusal("chain@0123456789ab", None),
                (
                    404,
                    "version".into(),
                    format!("chain has no version 0123456789ab: its version is {now}")
                )
            );
            assert_eq!(refusal("ticket", None).0, 403);
            assert_eq!(refusal("watchlist", None).1, "not_forkable");
            assert_eq!(refusal("none", None).1, "not_found");
            assert_eq!(
                refusal("chain", Some(1)).1,
                "bad_args",
                "a new id takes no base"
            );
            stored(&rig, "plain", sent("plain", "one"));
            assert_eq!(
                (rig.installed.forked("plain", "chain", Some(1), Vec::new()))
                    .unwrap_err()
                    .status,
                400,
                "a plugin not forked from the chain is not re-based on it"
            );
        }

        #[test]
        fn chain_is_not_free_for_a_written_plugin() {
            let rig = Rig::new();
            let files = builtin::files_for(builtin::builtin("chain").unwrap(), "chain");
            assert_eq!(
                super::super::admit("chain", &Files::parse(files).unwrap(), &rig.registry)
                    .unwrap_err(),
                "`id` `chain` is one of Taji's forkable panes: give this plugin an id of its own"
            );
        }

        /// `id`'s files, as a write `from` `taken` lays and stores them unchecked.
        fn stored_from(rig: &Rig, id: &str, files: Vec<File>, taken: &str) -> u32 {
            let files = Files::parse(files).unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            (rig.installed.store(id, &files, &m, "a note", Some(taken))).unwrap()
        }

        /// Lead ruling: a write `from` the chain on a fork of it re-bases it,
        /// its upstream the built-in's version now.
        #[test]
        fn a_write_from_the_chain_on_its_fork_re_bases_it() {
            let rig = Rig::new();
            let chain = builtin::builtin("chain").unwrap();
            let now = format!("chain@{}", builtin::version(chain));
            stored_from(
                &rig,
                "mine",
                builtin::files_for(chain, "mine"),
                "chain@0123456789ab",
            );
            assert_eq!(
                rig.row("mine").unwrap()["written"]["upstream"]["diverged"],
                true
            );
            let mut sent = builtin::files_for(chain, "mine");
            sent.retain(|f| f.path != "ui/strip.tsx");
            sent.push(file("ui/mine.ts", "export const mine = 1;\n"));
            let (files, taken) =
                (rig.installed.forked("mine", "chain", Some(1), sent.clone())).unwrap();
            assert_eq!(taken, now);
            assert_eq!(files, sent, "a re-base's version is the files sent, whole");
            assert_eq!(stored_from(&rig, "mine", files, &taken), 2);
            assert_eq!(
                rig.row("mine").unwrap()["written"]["upstream"],
                json!({ "id": "chain", "title": "Option chain", "from": now, "now": now, "diverged": false })
            );
            let read = crate::wire::to_wire(rig.installed.upstream("mine").unwrap());
            assert_eq!(read["changed"], json!([]));
        }

        /// M12 D9: a fork whose recorded version is not the built-in's reads
        /// diverged, with each path whose text differs from the built-in's now.
        #[test]
        fn a_fork_of_an_older_chain_reads_diverged_with_its_changed_paths() {
            let rig = Rig::new();
            let chain = builtin::builtin("chain").unwrap();
            let now = format!("chain@{}", builtin::version(chain));
            let mut then = builtin::files_for(chain, "mine");
            then.retain(|f| f.path != "ui/chain.css");
            then[2].text.push_str("// then\n");
            let was = then[2].clone();
            then.push(file("ui/gone.ts", "export {};\n"));
            stored_from(&rig, "mine", then, "chain@0123456789ab");
            stored(&rig, "plain", sent("plain", "one"));
            let row = rig.row("mine").unwrap();
            assert_eq!(
                row["written"]["upstream"],
                json!({ "id": "chain", "title": "Option chain", "from": "chain@0123456789ab", "now": now, "diverged": true }),
                "{row}"
            );
            assert_eq!(
                rig.row("plain").unwrap()["written"]["upstream"],
                Value::Null
            );
            let read = crate::wire::to_wire(rig.installed.upstream("mine").unwrap());
            let css = (chain.files.iter())
                .find(|(p, _)| *p == "ui/chain.css")
                .unwrap()
                .1;
            let filled = builtin::files_for(chain, "mine");
            assert_eq!(
                read["changed"],
                json!([
                    { "path": "ui/chain.css", "was": null, "now": css },
                    { "path": was.path, "was": was.text, "now": filled[2].text },
                    { "path": "ui/gone.ts", "was": "export {};\n", "now": null },
                ])
            );
            assert_eq!(read["diverged"], true);
            let refused = rig.installed.upstream("plain").unwrap_err();
            assert_eq!(
                (refused.status, refused.reason()),
                (404, "plain is not a fork of a Taji pane".into())
            );
        }

        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_fork_starts_at_version_1_with_the_other_plugins_files() {
            let rig = checked();
            stored(&rig, "mine", sent("mine", "one"));
            let one = fork(&rig, "ours", "mine", ours()).unwrap();
            assert_eq!(
                answered(one),
                json!({ "name": "ours@1", "version": 1, "seated": 1, "hosts": [], "added": [], "expected_changed": [] })
            );
            let read = crate::wire::to_wire(rig.installed.files("ours", 1).unwrap());
            assert_eq!(read["files"], json!(sent("ours", "one")));
            assert_eq!(versions(&rig, "ours")["versions"][0]["from"], "mine@1");
            assert_eq!(versions(&rig, "mine")["head"], 1, "the other is untouched");
        }

        /// M12 E1: a re-base whose files are the head's still stores a
        /// version recording the chain now, so the fork reads not diverged.
        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_re_base_whose_files_are_the_heads_records_the_chain_now() {
            let rig = checked();
            let chain = builtin::builtin("chain").unwrap();
            let now = format!("chain@{}", builtin::version(chain));
            let files = builtin::files_for(chain, "mine");
            fork(&rig, "mine", "chain", Vec::new()).expect("forked");
            // Taji's chain has moved on since `mine@1` was taken.
            (lock(&rig.installed.records)
                .get_mut("mine")
                .unwrap()
                .written
                .as_mut())
            .unwrap()
            .versions[0]
                .from = Some("chain@0123456789ab".into());
            let written = (rig.rt.block_on(rig.installed.write(
                "mine",
                Some(1),
                files,
                "a note",
                Some("chain"),
            )))
            .map(crate::wire::to_wire)
            .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
            assert_eq!(written["version"], 2, "{written}");
            assert_eq!(versions(&rig, "mine")["versions"][1]["from"], now);
            assert_eq!(
                rig.row("mine").unwrap()["written"]["upstream"]["diverged"],
                false
            );
        }

        /// M12: the chain's fork passes the real checker as embedded and is seated.
        #[test]
        #[ignore = "lays from a registry: needs the network"]
        fn a_fork_of_the_chain_passes_its_check_and_is_seated() {
            let rig = checked();
            let one = fork(&rig, "mine", "chain", Vec::new())
                .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
            assert_eq!(
                steps(&one),
                [
                    "packages ok",
                    "pane ok",
                    "lint ok",
                    "types ok",
                    "manifest ok"
                ]
            );
            assert_eq!(
                answered(one),
                json!({ "name": "mine@1", "version": 1, "seated": 1, "hosts": [], "added": [], "expected_changed": [] })
            );
            let chain = builtin::builtin("chain").unwrap();
            assert_eq!(
                versions(&rig, "mine")["versions"][0]["from"],
                format!("chain@{}", builtin::version(chain))
            );
            let modules = rig.state().join("plugins/mine/1/.pane");
            for name in ["plugin.js", "plugin.js.map", "pane.css"] {
                assert!(modules.join(name).is_file(), "{name}");
            }
            assert!(serving(&rig, "mine").is_some(), "seated");
        }

        #[test]
        fn a_versions_files_read_back_with_its_lock_null_until_one_is_laid() {
            let rig = Rig::new();
            let one = sent("mine", "one");
            stored(&rig, "mine", one.clone());
            let read = crate::wire::to_wire(rig.installed.files("mine", 1).unwrap());
            assert_eq!(read, json!({ "files": one, "lock": null }));
            let lock = "polars==2.2.0 \\\n    --hash=sha256:ab\n";
            std::fs::write(rig.state().join("plugins/mine/1/requirements.lock"), lock).unwrap();
            let read = crate::wire::to_wire(rig.installed.files("mine", 1).unwrap());
            assert_eq!(
                read["lock"],
                json!({ "path": "requirements.lock", "text": lock })
            );
            assert_eq!(read["files"], json!(one), "the lock is not the author's");
            let refused = rig.installed.files("mine", 2).unwrap_err();
            assert_eq!(
                (refused.status, refused.reason()),
                (404, "mine has no version 2".into())
            );
            let none = rig.installed.versions("none").unwrap_err();
            assert_eq!(
                (none.status, none.reason()),
                (404, "none is not a written plugin".into())
            );
        }

        #[test]
        fn versions_tell_which_changed_an_expected_answer() {
            let rig = Rig::new();
            let with_expected = |about: &str, expected: Option<(i64, &str)>| {
                let mut files = described(about);
                if let Some((val, body)) = expected {
                    files.push(file(
                        "expected/two-prints/answer.json",
                        &json!({
                            "product": "levels",
                            "symbol": "equity:TOY",
                            "words": {},
                            "from": 1_768_435_200,
                            "to": 1_769_904_000,
                            "by": "trader",
                            "said": "1,500 short on 30 January",
                            "rows": [{"ts_utc": 1_769_731_200, "short_interest": val}]
                        })
                        .to_string(),
                    ));
                    files.push(file("expected/two-prints/bodies/short_interest.csv", body));
                }
                files
            };
            let v1 = with_expected(
                "v1",
                Some((1500, "settlement_date,short_interest\n2026-01-30,1500\n")),
            );
            let v2 = with_expected(
                "v2",
                Some((1500, "settlement_date,short_interest\n2026-01-30,1500\n")),
            );
            let v3 = with_expected(
                "v3",
                Some((3000, "settlement_date,short_interest\n2026-01-30,3000\n")),
            );
            let mut v4 = with_expected("v4", None);
            v4[0] = file("main.ts", "throw new Error(\"no start\");\n");

            stored(&rig, "mine", v1);
            stored(&rig, "mine", v2);
            stored(&rig, "mine", v3.clone());

            // Identical files on head store nothing and answer empty expected_changed on PluginWritten.
            let again = write(&rig, "mine", Some(3), v3).unwrap();
            assert_eq!(again["expected_changed"], json!([]));

            let dropped = "two-prints (the trader said so): case was dropped".to_owned();
            assert_eq!(kept(&rig, "mine", v4.clone()), 4);
            let m = Files::parse(v4).unwrap();
            let m = Manifest::try_parse(m.manifest()).unwrap();
            for changed in [vec![dropped.clone()], vec![]] {
                let seat = (rig.installed).followed("mine", 4, m.clone(), &changed);
                let (status, error, body) =
                    refused(rig.rt.block_on(seat).map(crate::wire::to_wire));
                assert_eq!((status, error.as_str()), (502, "start"));
                assert_eq!(
                    body.get("expected_changed"),
                    (!changed.is_empty()).then_some(&json!(changed)),
                    "a seat refused after the store tells what the version changed"
                );
            }

            let read = versions(&rig, "mine");
            let list = read["versions"].as_array().unwrap();
            assert_eq!(list.len(), 4);
            assert_eq!(list[0]["expected_changed"], json!([]));
            assert_eq!(list[1]["expected_changed"], json!([]));
            assert_eq!(
                list[2]["expected_changed"],
                json!([
                    "two-prints (the trader said so): `short_interest` at 2026-01-30 was 1500, now 3000; inputs changed"
                ])
            );
            assert_eq!(list[3]["expected_changed"], json!([dropped]));

            // A head whose answers do not load refuses a write, naming them; an `expected/` of none is no answer.
            let mut later = with_expected("later", Some((3000, "a\n")));
            for f in &mut later {
                if f.path.ends_with("answer.json") {
                    f.text = f.text.replacen('{', "{\"since\": 1, ", 1);
                }
            }
            assert_eq!(kept(&rig, "mine", later), 5);
            let (status, error, body) = refused(write(&rig, "mine", Some(5), described("v6")));
            assert_eq!((status, error.as_str()), (500, "io"), "{body}");
            let why = body["reason"].as_str().unwrap();
            for said in ["/mine/5: two-prints: answer.json: ", "`since`"] {
                assert!(why.contains(said), "{why}");
            }
            assert_eq!(rig.installed.answers("mine", 3).unwrap().len(), 1);
            let mut notes = described("notes");
            notes.push(file("expected/notes.txt", "none kept"));
            let n = kept(&rig, "mine", notes);
            assert_eq!(rig.installed.answers("mine", n).unwrap(), []);

            // plugins.json must gain no member on Version so older kernels can still read it.
            let record_json = std::fs::read_to_string(rig.state().join("plugins.json")).unwrap();
            assert!(!record_json.contains("expected_changed"), "{record_json}");
        }
    }

    #[test]
    fn a_write_past_its_bounds_or_out_of_its_directory_is_refused() {
        let toml = || file("taji-plugin.toml", "");
        let refused = |rest: Vec<File>| {
            let mut all = vec![toml()];
            all.extend(rest);
            Files::parse(all).unwrap_err()
        };
        let many = (0..MAX_FILES)
            .map(|i| file(&format!("{i}.py"), ""))
            .collect();
        assert_eq!(
            refused(many),
            "a write holds at most 96 files; this one holds 97"
        );
        let big = "x".repeat(MAX_BYTES + 1);
        assert_eq!(
            refused(vec![file("a.py", &big)]),
            "a write holds at most 1024 KiB of text; this one holds 1048577 bytes"
        );
        assert_eq!(
            refused(vec![file("/etc/a.py", "")]),
            "`/etc/a.py` is absolute"
        );
        assert_eq!(
            refused(vec![file("lib/../../a.py", "")]),
            "`lib/../../a.py` climbs out with `..`"
        );
        assert_eq!(
            refused(vec![file("a.py", ""), file("A.py", "")]),
            "`A.py` is in the write twice, or as `a.py`"
        );
        assert_eq!(
            refused(vec![file("lib", ""), file("lib/a.py", "")]),
            "`lib/a.py` lies under the file `lib`"
        );
        assert_eq!(
            refused(vec![file("lib/a.py", ""), file("Lib", "")]),
            "`Lib` is a file and `lib/a.py` lies under it"
        );
        assert_eq!(
            Files::parse(vec![file("main.py", "")]).unwrap_err(),
            "a write holds `taji-plugin.toml`; this one does not"
        );
    }

    /// [`admit`], one test per refusal.
    mod admits {
        use std::sync::Arc;

        use taji_plugin::Manifest;

        use super::{File, Files, KERNEL_FILES, MANIFEST, TOOL_FILES, admit, file};
        use crate::plugin::{PluginSource, Registry};

        const HEAD: &str =
            "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n";
        const PYTHON: &str = "\n[process]\nrun = [\"main.py\"]\n\n[process.python]\n";
        const BUN: &str = "\n[process]\nrun = [\"main.ts\"]\n\n[process.bun]\n";
        /// Its own product `mine.levels`, served by its source `mine`.
        const LEVELS: &str = "\n[[sources]]\nid = \"mine\"\nreads = [{ class = \"equity\", product = \"mine.levels\", span = \"history\" }]\n\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\nshape = \"values\"\nneeds = [{ product = \"bars\", span = \"history\" }]\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\", unit = \"price\" }]\n";
        const LAYER: &str = "\n[[ui.layers]]\nid = \"mine.walls\"\nlabel = \"Walls\"\nproduct = \"mine.levels\"\nrenderer = \"taji.levels\"\n";
        const LINK: &str = "\n[[link]]\nform = \"mine\"\nkind = \"fields\"\ngroup = \"Data\"\ntitle = \"Mine\"\nlede = \"Type your key.\"\nnext = \"Type it\"\nrisk = \"No money.\"\nact = \"Link\"\nbrief = { why = \"Why.\", reads = \"Reads.\", never = \"Never.\", need = \"Need.\" }\nfields = [{ name = \"key\", label = \"Key\", kind = \"secret\" }]\n";

        /// `[sign_in]`, a key for `hosts`, `extra` among its keys.
        fn sign_in(hosts: &str, extra: &str) -> String {
            format!("\n[sign_in]\nkind = \"key\"\nhosts = [{hosts}]\n{extra}")
        }

        /// `toml` beside `main.py`, `main.ts` and `more`, admitted as `mine`
        /// by `registry`.
        fn admitted_by(
            toml: &str,
            more: &[(&str, &str)],
            registry: &Registry,
        ) -> Result<Manifest, String> {
            let mut all: Vec<File> = vec![
                file(MANIFEST, toml),
                file("main.py", ""),
                file("main.ts", ""),
            ];
            all.extend(more.iter().map(|(path, text)| file(path, text)));
            admit("mine", &Files::parse(all).expect("files parse"), registry)
        }

        fn admitted(toml: &str, more: &[(&str, &str)]) -> Result<Manifest, String> {
            let (wake, _) = crate::data::wake_lanes();
            admitted_by(toml, more, &Registry::new(&wake, None))
        }

        /// A Python backend: `head` among its top-level keys, then `tables`.
        fn python(head: &str, tables: &str) -> String {
            format!("{HEAD}{head}{PYTHON}{tables}")
        }

        /// A TypeScript backend: `tables` after its process.
        fn bun(tables: &str) -> String {
            format!("{HEAD}{BUN}{tables}")
        }

        fn refused(toml: &str) -> String {
            admitted(toml, &[]).expect_err("refused")
        }

        /// The refusal of a TypeScript backend holding `package.json` as `text`.
        fn package(text: &str) -> String {
            admitted(&bun(""), &[("package.json", text)]).expect_err("refused")
        }

        #[test]
        fn a_backend_with_a_layer_on_tajis_renderer_is_admitted() {
            let toml = python(
                "",
                &format!("\n[grants]\nreads = [\"bars\"]\n{LEVELS}{LAYER}"),
            );
            let m = admitted(&toml, &[]).expect("admitted");
            assert_eq!(m.ui.expect("its [ui]").layers[0].renderer, "taji.levels");
            let package = r#"{"name": "mine", "version": "1.0.0", "private": true, "type": "module", "description": "Mine.", "dependencies": {"left-pad": "^1.3.0", "JSONStream": "^1.3.5", "@scope/name": ">=1.2 <2 || 3.x", "pinned": "1.0.0-beta.2+b7", "any": "*", "span": "1.2.0 - 1.4"}}"#;
            admitted(&bun(LEVELS), &[("package.json", package)]).expect("a TypeScript one too");
        }

        const ZONES: &str = r#"
[[sources]]
id = "mine"
reads = [{ class = "equity", product = "mine.zones", span = "history" }]

[[products]]
name = "zones"
description = "Each hour's range and which way it closed."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "until_utc", type = "int", nullable = true },
  { name = "low", type = "decimal", unit = "price" },
  { name = "high", type = "decimal", unit = "price" },
  { name = "mid", type = "decimal", unit = "price" },
  { name = "bias", type = "int" },
  { name = "width", type = "decimal", unit = "price" },
]

[[ui.layers]]
id = "mine.zones"
label = "Zones"
product = "mine.zones"
renderer = "taji.marks"
slot = "behind"
marks = [
  { mark = "rect", x2 = "until_utc", y = "low", y2 = "high", side = "bias" },
  { mark = "circle", y = "mid", tone = "ink", r = 3 },
  { mark = "label", y = "high", text = "width" },
]
"#;

        #[test]
        fn a_backend_with_a_marks_layer_over_its_columns_is_admitted() {
            let toml = python("", &format!("\n[grants]\nreads = [\"bars\"]\n{ZONES}"));
            let m = admitted(&toml, &[]).expect("admitted");
            assert_eq!(m.ui.expect("its [ui]").layers[0].marks.len(), 3);
            assert_eq!(
                refused(&toml.replace("y2 = \"high\"", "y2 = \"top\"")),
                "taji-plugin.toml: [[ui.layers]] `mine.zones` mark 1 (rect): `y2` names `top`, no column of product `mine.zones`: it serves ts_utc, until_utc, low, high, mid, bias, width; a figure a mark needs is a column the product serves"
            );
        }

        #[test]
        fn a_file_named_for_a_tool_or_the_kernel_is_refused() {
            let refused = |path: &str| admitted(&python("", ""), &[(path, "")]).unwrap_err();
            for path in TOOL_FILES.into_iter().chain([
                "lib/Biome.json",
                "PyProject.toml",
                "lib/.biome.json",
                ".Biome.jsonc",
                "jsconfig.json",
                "lib/JSConfig.json",
            ]) {
                assert_eq!(
                    refused(path),
                    format!(
                        "`{path}` is a tool's own file, which would steer the kernel's checker or runtime: leave it out"
                    ),
                );
            }
            for path in KERNEL_FILES.into_iter().chain([
                ".pane/x.js",
                "Requirements.lock",
                "node_modules/x/index.js",
                "lib/Node_Modules/x.ts",
            ]) {
                assert_eq!(
                    refused(path),
                    format!(
                        "`{path}` is the kernel's own, laid at the check from what the version declares: leave it out"
                    ),
                );
            }
        }

        #[test]
        fn a_manifest_that_does_not_parse_is_refused_with_the_parsers_sentence() {
            assert!(refused("id = ").starts_with("taji-plugin.toml: "));
        }

        #[test]
        fn another_id_is_refused() {
            assert_eq!(
                refused(&python("", "").replace("\"mine\"", "\"yours\"")),
                "`id` is `yours`; this write is to `mine`: set `id = \"mine\"`"
            );
        }

        #[test]
        fn a_first_party_id_is_refused() {
            let toml = python("", "").replace("\"mine\"", "\"alpaca\"");
            let files = Files::parse(vec![file(MANIFEST, &toml), file("main.py", "")]).unwrap();
            let (wake, _) = crate::data::wake_lanes();
            assert_eq!(
                admit("alpaca", &files, &Registry::new(&wake, None)).unwrap_err(),
                "`id` `alpaca` is a first-party provider's or venue's: give this plugin an id of its own"
            );
        }

        #[test]
        fn a_built_plugins_id_is_refused() {
            let (wake, _) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            let built = "id = \"mine\"\nname = \"Built\"\nversion = \"0.0.1\"\n";
            registry.add(crate::plugin::tests::of(built), &wake, None);
            assert_eq!(
                admitted_by(&python("", ""), &[], &registry).unwrap_err(),
                "`id` `mine` is a plugin this build or TAJI_PLUGINS holds: give this plugin an id of its own"
            );
        }

        /// Decision 11: an id the package's own `plugins/` holds is reserved
        /// whether or not the package's copy loaded.
        #[test]
        fn a_packaged_id_is_refused_whatever_taji_bundled_names() {
            let package = tempfile::tempdir().unwrap();
            std::fs::create_dir(package.path().join("mine")).unwrap();
            std::fs::write(
                package.path().join("mine").join(MANIFEST),
                "id = \"mine\"\nname = \"Shipped\"\nversion = \"0.0.1\"\n",
            )
            .unwrap();
            let (wake, _) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            registry.reserve(package.path());
            assert_eq!(
                admitted_by(&python("", ""), &[], &registry).unwrap_err(),
                format!(
                    "`id` `mine` ships in this Taji's package, at {}: give this plugin an id of its own",
                    package.path().join("mine").display()
                )
            );
        }

        #[test]
        fn a_dev_plugins_id_is_refused() {
            let (wake, _) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            let dev = Manifest::parse(&python("", ""));
            registry.refuse(dev, "refused at boot".into(), PluginSource::Dev);
            assert_eq!(
                admitted_by(&python("", ""), &[], &registry).unwrap_err(),
                "`id` `mine` is a plugin this build or TAJI_PLUGINS holds: give this plugin an id of its own"
            );
        }

        #[test]
        fn a_verb_is_refused() {
            let verb = "\n[[kernel.verbs]]\nroute = \"mine/go\"\ndescription = \"Goes.\"\nschema = { type = \"object\" }\n";
            assert_eq!(
                refused(&python("", verb)),
                "[[kernel.verbs]] `mine/go`: a written plugin adds no verb; it serves its products, read as `get/mine.<name>`, so drop the row"
            );
        }

        #[test]
        fn a_python_lock_is_refused() {
            assert_eq!(
                refused(&python("", "lock = \"requirements.txt\"\n")),
                "[process.python] `lock` `requirements.txt`: the kernel resolves a written plugin's lock, so declare its `packages` and drop `lock`"
            );
        }

        #[test]
        fn a_link_without_sign_in_is_refused() {
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{LINK}"))),
                "[[link]] `mine` links no key without [sign_in]: declare [sign_in] for the key it types, or drop [[link]]"
            );
            let keyed = format!("{LEVELS}{LINK}{}", sign_in("\"api.example.com\"", ""));
            admitted(&python("", &keyed), &[]).expect("with [sign_in]");
        }

        #[test]
        fn an_indicator_is_refused() {
            let row = "\n[[kernel.indicators]]\nname = \"mine_ratio\"\nsource = \"indicators/mine_ratio.rs\"\n";
            assert_eq!(
                refused(&python("", row)),
                "[[kernel.indicators]] `mine_ratio`: a written indicator is posted to `desk/<id>/indicators/write`, so drop the row"
            );
        }

        #[test]
        fn a_skill_is_refused() {
            assert_eq!(
                refused(&python("skill = [\"SKILL.md\"]\n", "")),
                "`skill`: a written plugin's text would reach the agent with nobody reading it first, so drop `skill`"
            );
        }

        #[test]
        fn a_written_plugin_declaring_desk_records_is_refused() {
            assert_eq!(
                refused(&python("desk_records = true\n", "")),
                "`desk_records`: the kernel keeps no folder per desk for a written plugin, so drop `desk_records`"
            );
            admitted(&python("desk_records = false\n", ""), &[]).expect("false is its absence");
        }

        #[test]
        fn a_written_plugin_declaring_orders_is_refused() {
            let orders = "\n[orders]\nclasses = [\"equity\"]\nkinds = [\"limit\"]\nreprice = false\nruns = [\"process\"]\n";
            assert_eq!(
                refused(&python("", orders)),
                "[orders]: a written plugin proposes no strategy, which only a plugin you consent to may, so drop [orders]"
            );
        }

        #[test]
        fn a_written_plugin_declaring_notices_is_refused() {
            assert_eq!(
                refused(&python("notices = true\n", "")),
                "`notices`: a written plugin raises no notice in Taji's window, so drop `notices`"
            );
            admitted(&python("notices = false\n", ""), &[]).expect("false is its absence");
        }

        #[test]
        fn a_written_plugin_granted_desk_documents_is_refused() {
            let grants = |desks: &str| {
                format!("\n[grants]\nreads = [\"bars\"]\ndesks = [{desks}]\n{LEVELS}")
            };
            assert_eq!(
                refused(&python("", &grants("\"documents\""))),
                "[grants] `desks`: a written plugin reads no desk's documents, which an installed plugin is granted only at your consent, so drop `desks`"
            );
            admitted(&python("", &grants("")), &[]).expect("empty is its absence");
        }

        #[test]
        fn a_written_plugin_declaring_fields_is_refused() {
            let row = "\n[[kernel.fields]]\nnode = \"desk/{desk}\"\nkey = \"mine\"\n";
            assert_eq!(
                refused(&python("", row)),
                "[[kernel.fields]] `mine`: a written plugin adds no key to the root or a desk; it serves its products, read as `get/mine.<name>`, so drop the row"
            );
        }

        #[test]
        fn a_written_plugin_declaring_a_bound_node_is_refused() {
            let node = |path: &str| {
                format!("\n[[kernel.nodes]]\npath = \"{path}\"\ndescription = \"Levels.\"\n")
            };
            assert_eq!(
                refused(&python("", &node("desk/{desk}/mine/levels"))),
                "[[kernel.nodes]] `desk/{desk}/mine/levels` holds `{`: a written plugin's node is the one value it sets, so name a path without `{`"
            );
            admitted(&python("", &node("mine/levels")), &[]).expect("an unbound node");
        }

        #[test]
        fn a_written_plugin_declaring_sidecars_is_refused() {
            let row = "\n[[sidecars]]\nname = \"feed\"\nrun = [\"feed.py\"]\n";
            assert_eq!(
                refused(&python("", row)),
                "[[sidecars]] `feed`: a written plugin runs no helper beside its process, so drop the row"
            );
        }

        #[test]
        fn a_written_plugin_declaring_start_boot_is_refused() {
            let boot =
                python("", "").replace("[\"main.py\"]\n", "[\"main.py\"]\nstart = \"boot\"\n");
            assert_eq!(
                refused(&boot),
                "[process] `start` `boot`: a written plugin starts at the first call that reads it, so drop `start`"
            );
            let call =
                python("", "").replace("[\"main.py\"]\n", "[\"main.py\"]\nstart = \"call\"\n");
            admitted(&call, &[]).expect("`call` is when every written plugin starts");
        }

        #[test]
        fn a_written_plugin_declaring_children_is_refused() {
            assert_eq!(
                refused(&python("", "\n[process.children]\nmax = 2\n")),
                "[process.children]: a written plugin asks for no program beside its process, so drop [process.children]"
            );
        }

        const PANE: &str = "\n[[ui.panes]]\nkind = \"mine.board\"\nlabel = \"Board\"\n";
        const ENTRY: (&str, &str) = ("ui/plugin.tsx", "");

        #[test]
        fn a_pane_alone_or_beside_a_backend_is_admitted() {
            let m = admitted(&format!("{HEAD}{PANE}"), &[ENTRY]).expect("a pane alone");
            assert!(m.process.is_none());
            admitted(&bun(PANE), &[ENTRY]).expect("beside a TypeScript backend");
            admitted(&python("", PANE), &[ENTRY]).expect("beside a Python backend");
        }

        #[test]
        fn a_panes_dependency_taji_serves_is_refused_and_a_backends_admitted() {
            for name in ["react", "react-dom", "@taji/plugin", "@taji/kit"] {
                let package = format!(r#"{{"dependencies": {{"{name}": "^1.0.0"}}}}"#);
                let more = [ENTRY, ("package.json", package.as_str())];
                for toml in [format!("{HEAD}{PANE}"), bun(PANE), python("", PANE)] {
                    assert_eq!(
                        admitted(&toml, &more).unwrap_err(),
                        format!("Taji serves {name} to every pane: remove it from package.json")
                    );
                }
                admitted(&bun(""), &more[1..]).expect("a backend's");
            }
            let package = r#"{"dependencies": {"d3-scale": "^4.0.2", "react-is": "^19.0.0"}}"#;
            for toml in [format!("{HEAD}{PANE}"), python("", PANE)] {
                admitted(&toml, &[ENTRY, ("package.json", package)])
                    .expect("a pane's other packages");
            }
        }

        #[test]
        fn a_pane_without_its_entry_is_refused_naming_it() {
            assert_eq!(
                refused(&format!("{HEAD}{PANE}")),
                "[[ui.panes]] `mine.board` is drawn by `ui/plugin.tsx`, which this write does not hold: write it, its default export `definePlugin(...)`"
            );
        }

        #[test]
        fn a_packed_panes_file_is_refused_naming_it() {
            for path in ["ui/index.js", "ui/index.css", "UI/Index.js"] {
                assert_eq!(
                    admitted(&format!("{HEAD}{PANE}"), &[ENTRY, (path, "")]).unwrap_err(),
                    format!(
                        "`{path}` is a packed pane's file: a written pane is `ui/plugin.tsx`, which the kernel transforms, so leave it out"
                    ),
                );
            }
            assert!(
                admitted(&bun(""), &[("ui/index.js", "")]).is_err(),
                "with no pane too"
            );
        }

        #[test]
        fn a_menu_item_is_refused() {
            let item = "\n[[ui.items]]\nslot = \"chart.menu@1\"\nid = \"mine.mark\"\nlabel = \"Mark\"\norder = 0\n";
            assert_eq!(
                refused(&python("", item)),
                "[[ui.items]] `mine.mark`: a written plugin adds no items; a [[ui.layers]] row on Taji's renderer draws its product, so drop [[ui.items]]"
            );
        }

        #[test]
        fn a_layer_on_a_renderer_of_its_own_is_refused() {
            let layer = LAYER.replace("taji.levels", "ui/walls.js");
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{layer}"))),
                "[[ui.layers]] `mine.walls` draws with `ui/walls.js`, a renderer of its own: name Taji's renderer for a values product, or taji.marks with `marks` over its columns"
            );
        }

        #[test]
        fn a_layer_with_a_shader_is_refused() {
            let layer = format!("{LAYER}slot = \"foot\"\nshader = \"ui/walls.wgsl\"\n")
                .replace("taji.levels", "taji.columns");
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{layer}"))),
                "[[ui.layers]] `mine.walls` declares the shader `ui/walls.wgsl`: drop `shader`, and Taji's renderer draws it"
            );
        }

        #[test]
        fn a_run_that_is_not_its_languages_script_is_refused() {
            assert_eq!(
                refused(&python("", "").replace("main.py", "main")),
                "[process.python] runs a `.py` script; `run[0]` is `main`: name the script, as `run = [\"main.py\"]`"
            );
            assert!(
                refused(&bun("").replace("main.ts", "main.js")).contains(
                    "[process.bun] runs a `.ts` script; `run[0]` is `main.js`: name the script, as `run = [\"main.ts\"]`"
                )
            );
        }

        #[test]
        fn neither_runtime_is_refused() {
            let neither = "[process.python] or [process.bun]: a written plugin runs on one, or draws a pane alone, and this one does neither, so declare `[process]` with `run = [\"main.py\"]` and `[process.python]`, or `run = [\"main.ts\"]` and `[process.bun]`, or drop `[process]` and declare [[ui.panes]]";
            let bare = format!("{HEAD}\n[process]\nrun = [\"main.py\"]\n");
            assert_eq!(refused(&bare), neither);
            assert_eq!(refused(HEAD), neither, "no [process] at all");
        }

        #[test]
        fn both_runtimes_are_refused() {
            assert!(
                refused(&format!("{}\n[process.bun]\n", python("", "")))
                    .contains("holds both `python` and `bun`")
            );
        }

        #[test]
        fn a_package_that_is_no_requirement_by_name_is_refused() {
            assert!(
                refused(&python(
                    "",
                    "packages = [\"x @ https://example.com/x.whl\"]\n"
                ))
                .contains("`packages[0]` is `x @ https://example.com/x.whl`, a URL")
            );
        }

        #[test]
        fn sign_in_posts_is_refused() {
            let posts = sign_in(
                "\"api.example.com\"",
                "posts = [\"https://api.example.com/orders\"]\n",
            );
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{posts}"))),
                "[sign_in] `posts`: a written source's key rides a `GET` or its `seal` url's `POST` alone, so drop `posts`"
            );
        }

        #[test]
        fn a_seal_of_a_typed_field_is_refused() {
            let seal = sign_in(
                "\"api.example.com\"",
                "seal = [{ url = \"https://api.example.com/token\", fields = [\"/key\"] }]\n",
            );
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{seal}"))),
                "taji-plugin.toml: sign_in: a seal may not replace key"
            );
        }

        #[test]
        fn a_core_product_in_sources_is_refused() {
            let quotes = LEVELS.replace(
                "{ class = \"equity\", product = \"mine.levels\", span = \"history\" }",
                "{ class = \"equity\", product = \"mine.levels\", span = \"history\" }, { class = \"equity\", product = \"quotes\", span = \"live\", delay_s = 0 }",
            );
            assert_eq!(
                refused(&python("", &quotes)),
                "[[sources]] `mine` reads `quotes`, a core hub product: a written source serves its own [[products]] alone, as `mine.<name>`"
            );
        }

        #[test]
        fn a_source_reading_a_product_of_no_row_of_its_own_is_refused() {
            for product in ["mine.level", "other.levels"] {
                let read = LEVELS.replacen(
                    "product = \"mine.levels\"",
                    &format!("product = \"{product}\""),
                    1,
                );
                assert_eq!(
                    refused(&python("", &read)),
                    format!(
                        "[[sources]] `mine` reads `{product}`, no [[products]] row of `mine`'s: a written source serves its own [[products]] alone, as `mine.<name>`"
                    )
                );
            }
        }

        #[test]
        fn a_wildcard_host_is_refused() {
            assert_eq!(
                refused(&python("", "\n[grants.net]\nhosts = [\"*.example.com\"]\n")),
                "[grants.net] `hosts` holds `*.example.com`, a wildcard: name each host it reaches, as `api.example.com`"
            );
            assert_eq!(
                refused(&python(
                    "",
                    &format!("{LEVELS}{}", sign_in("\"*.example.com\"", ""))
                )),
                "taji-plugin.toml: sign_in: hosts takes no *.suffix"
            );
        }

        #[test]
        fn an_address_is_refused() {
            assert_eq!(
                refused(&python(
                    "",
                    "\n[grants.net]\nhosts = [\"203.0.113.7:443\"]\n"
                )),
                "net.hosts under [grants] in taji-plugin.toml: \"203.0.113.7:443\" is an address: a plugin written on this machine names each host it reaches by its DNS name, as \"api.example.com\""
            );
            let private = sign_in("\"10.0.0.7:8080\"", "");
            assert_eq!(
                refused(&python("", &format!("{LEVELS}{private}"))),
                "taji-plugin.toml: sign_in: 10.0.0.7:8080: plain http and ws reach a loopback address alone"
            );
        }

        #[test]
        fn a_host_off_the_proxys_rules_is_refused() {
            assert_eq!(
                refused(&python("", "\n[grants.net]\nhosts = [\"127.1\"]\n")),
                "net.hosts under [grants] in taji-plugin.toml: \"127.1\" is neither a DNS name, `*.` and a name, nor an \"ip:port\" literal"
            );
        }

        /// Decision 14: the stand-in vendor a debug kernel's gate reaches.
        #[cfg(debug_assertions)]
        #[test]
        fn a_debug_build_admits_a_loopback_address() {
            let keyed = format!("{LEVELS}{}", sign_in("\"127.0.0.1:9\"", ""));
            admitted(
                &python(
                    "",
                    &format!("\n[grants.net]\nhosts = [\"127.0.0.1:9\"]\n{keyed}"),
                ),
                &[],
            )
            .expect("admitted");
        }

        #[cfg(not(debug_assertions))]
        #[test]
        fn a_release_build_refuses_a_loopback_address() {
            assert_eq!(
                refused(&python("", "\n[grants.net]\nhosts = [\"127.0.0.1:9\"]\n")),
                "net.hosts under [grants] in taji-plugin.toml: \"127.0.0.1:9\" is an address: a plugin written on this machine names each host it reaches by its DNS name, as \"api.example.com\""
            );
            let keyed = format!("{LEVELS}{}", sign_in("\"127.0.0.1:9\"", ""));
            assert_eq!(
                refused(&python("", &keyed)),
                "hosts under [sign_in] in taji-plugin.toml: \"127.0.0.1:9\" is an address: a plugin written on this machine names each host it reaches by its DNS name, as \"api.example.com\""
            );
        }

        #[test]
        fn a_venues_host_is_refused() {
            let (wake, _) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            registry.add(Arc::new(crate::plugin::tests::Brokery), &wake, None);
            let toml = python("", "\n[grants.net]\nhosts = [\"api.brokery.example\"]\n");
            assert_eq!(
                admitted_by(&toml, &[], &registry).unwrap_err(),
                "plugin mine: `api.brokery.example` names api.brokery.example, a host of the venue brokery, which only the venue reaches"
            );
        }

        #[test]
        fn a_package_json_under_python_is_refused_but_beside_a_pane() {
            assert_eq!(
                admitted(&python("", ""), &[("package.json", "{}")]).unwrap_err(),
                "`package.json` declares npm packages, which a [process.python] plugin lays for a pane alone: declare its packages in [process.python] `packages` and leave `package.json` out"
            );
            admitted(&python("", PANE), &[ENTRY, ("package.json", "{}")])
                .expect("the pane's packages");
            assert_eq!(
                admitted(&python("", PANE), &[ENTRY, ("lib/package.json", "{}")]).unwrap_err(),
                "`lib/package.json`: a written plugin's one package.json is `package.json`, beside taji-plugin.toml, so move its `dependencies` there"
            );
        }

        #[test]
        fn a_package_json_but_beside_the_manifest_is_refused() {
            for path in ["lib/package.json", "Package.json"] {
                assert_eq!(
                    admitted(&bun(""), &[(path, "{}")]).unwrap_err(),
                    format!(
                        "`{path}`: a written plugin's one package.json is `package.json`, beside taji-plugin.toml, so move its `dependencies` there"
                    )
                );
            }
        }

        #[test]
        fn a_package_json_that_is_no_object_is_refused() {
            assert!(package("{").starts_with("`package.json` is no JSON: "));
            assert_eq!(
                package("[]"),
                "`package.json` is no JSON object: write it as `{\"dependencies\": {\"left-pad\": \"^1.3.0\"}}`"
            );
            assert_eq!(
                package(r#"{"dependencies": ["left-pad"]}"#),
                "`package.json`'s `dependencies` is no object: map each package to its range, as `{\"left-pad\": \"^1.3.0\"}`"
            );
        }

        #[test]
        fn a_package_json_member_of_its_own_is_refused() {
            for member in ["scripts", "devDependencies", "imports", "workspaces"] {
                assert_eq!(
                    package(&format!(r#"{{"{member}": {{}}}}"#)),
                    format!(
                        "`package.json` holds `{member}`: a written plugin's holds `name`, `version`, `private`, `type`, `description` and `dependencies` alone, so drop `{member}`"
                    )
                );
            }
        }

        #[test]
        fn a_dependency_that_is_no_registry_range_is_refused() {
            for range in [
                "file:../x",
                "link:../x",
                "workspace:*",
                "npm:left-pad@1",
                "git+https://example.com/x.git",
                "https://example.com/x.tgz",
                "example/x",
                "latest",
                "^01.2.0",
                "1.2-beta",
            ] {
                assert_eq!(
                    package(&format!(r#"{{"dependencies": {{"x": "{range}"}}}}"#)),
                    format!(
                        "`package.json`'s `dependencies` gives `x` \"{range}\", no registry semver range: give one, as `^1.3.0`"
                    )
                );
            }
            assert_eq!(
                package(r#"{"dependencies": {"x": 1}}"#),
                "`package.json`'s `dependencies` gives `x` 1, no registry semver range: give one, as `^1.3.0`"
            );
        }

        #[test]
        fn a_dependency_that_is_no_registry_name_is_refused() {
            for name in ["../x", "left pad", "a:b", "_x", ".x", "@scope", "@/x"] {
                assert_eq!(
                    package(&format!(r#"{{"dependencies": {{"{name}": "^1.0.0"}}}}"#)),
                    format!(
                        "`package.json`'s `dependencies` names `{name}`, no npm registry name: name each package as npm lists it, as `left-pad` or `@scope/name`"
                    )
                );
            }
        }

        #[test]
        fn what_the_registry_refuses_is_refused_after() {
            assert_eq!(
                refused(&python("claims = [\"desk\"]\n", "")),
                "plugin mine: claims `desk`, which the kernel serves"
            );
        }
    }
}
