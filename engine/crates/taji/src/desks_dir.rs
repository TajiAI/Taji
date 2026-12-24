//! A Desk on disk: one directory per Desk under [`desks_dir`], which the user
//! can `cd` into.
//!
//! | File | Holds | Written |
//! |---|---|---|
//! | `desk.json` | [`DeskMeta`] | the persist cadence, when its bytes change, behind the loop ([`behind`]) |
//! | `layout.json` | [`LayoutRecord`], `schemaVersion` inside | the same; one that does not decode becomes `layout.json.unread-<ms>` at the stateful boot ([`set_aside_unread`]) |
//! | `notes.jsonl` | one [`Note`] per line, oldest first, the newest [`MAX_NOTES`] | the same, whole file |
//! | `DESK.md` | the instructions, ≤ 64 KiB | [`write_file`]; absent is empty |
//! | `documents/<name>` | any bytes, ≤ 256 KiB | [`write_file`]; the user may add files by hand, a link never read |
//! | `indicators/<name>/<N>.rs` | one version of an agent-written indicator, immutable; a `<N>.ts` is an AssemblyScript version, held | `indicators/write` ([`write_version`]), never rewritten |
//! | `indicators/<name>/<N>.expected.json` | the expected answers version `N` was held to, when it has any ([`crate::expected::IndicatorAnswer`]) | [`write_indicator`], once, before its version file |
//! | `studies/<id>.json` | one study run: its spec, lineage and card ([`crate::study::run::Study`]) | [`crate::study::run::run`], once |
//! | `tables/<id>.json` | one table: its spec, columns, rows and gaps ([`crate::table::Table`]) | [`crate::study::runs::Runs`] |
//! | `playbooks/<id>/<N>.md` | one version of a saved playbook, in the shipped file form ([`crate::playbooks::Written::text`]), immutable; a flat `playbooks/<id>.md` becomes `<id>/1.md` at the stateful boot ([`unflatten`]) | `playbooks/write` ([`crate::playbooks::write`]), never rewritten |
//! | `<versioned dir>/<N>.note` | the note of version `N` of an indicator or playbook, when not empty | [`write_version`], once, after its version file |
//! | `<versioned dir>/seated` | the decimal version that runs; absent, the newest | a seat ([`seat`]); removed by the next write |
//!
//! The directory is named once, at creation, from the Desk's name ([`slug`]);
//! a rename never moves it. Every write is `taji_persist::write_atomic`
//! (`<file>.tmp`, synced, a rename, the directory synced): the rename is the
//! atomicity.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use taji_pane_layout::persist::{
    self, DeskLayoutRecord, DeskMeta, LAYOUT_SCHEMA_VERSION, LayoutRecord,
};
use taji_pane_layout::{Desk, Note};
use taji_persist::write_atomic;
use taji_types::DeskId;

use crate::behind;
use crate::expected::IndicatorAnswer;
use crate::wire::{DeskVersion, DeskVersions};

pub const DESK_JSON: &str = "desk.json";
pub const LAYOUT_JSON: &str = "layout.json";
pub const NOTES_JSONL: &str = "notes.jsonl";
pub const INSTRUCTIONS: &str = "DESK.md";
pub const DOCUMENTS: &str = "documents";
pub const INDICATORS: &str = "indicators";
pub const STUDIES: &str = "studies";
pub const TABLES: &str = "tables";
pub const PLAYBOOKS: &str = "playbooks";

pub const MAX_INSTRUCTIONS: usize = 64 * 1024;
/// A note's text, as `DESK.md`'s: more is cut.
pub const MAX_NOTE: usize = 64 * 1024;
/// The notes a Desk keeps, the newest: every persist pass and tree read copies them.
pub const MAX_NOTES: usize = 1_000;
pub const MAX_DOCUMENT: usize = 256 * 1024;
/// An agent-written indicator's source, and its tests.
pub const MAX_SCRIPT: usize = 256 * 1024;
/// One name's bytes: a filesystem's 255 less the `.tmp` [`write_atomic`]
/// writes it through first.
pub const MAX_SEGMENT: usize = 255 - ".tmp".len();

/// The files the persist cadence mirrors, in [`write_if_changed`]'s slot order.
const MIRRORED: [&str; 3] = [DESK_JSON, LAYOUT_JSON, NOTES_JSONL];

/// One Desk as [`load`] reads it: its directory and its three mirrored files.
pub type LoadedDesk = (PathBuf, DeskMeta, LayoutRecord, Vec<Note>);

/// Why [`write_file`] wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error(
        "file is DESK.md or documents/<name>, the name a plain one on Windows too: no \\ \
         or :, no trailing . or space, no device name such as CON or NUL"
    )]
    Name,
    #[error("too long")]
    TooLong,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// `<state dir>/desks`, under the one lock a kernel holds on its state dir;
/// `None` under `TAJI_STATELESS=1`, where the Desks live in memory only.
#[must_use]
pub fn desks_dir() -> Option<PathBuf> {
    (!taji_persist::stateless()).then(|| taji_persist::state_dir().join("desks"))
}

/// The directory of the Desk whose id is `desk_id` under `desks` ([`desks_dir`] in production).
///
/// # Errors
/// No desks dir (`TAJI_STATELESS=1`), or no Desk with that id.
pub fn path_of(desks: Option<&Path>, desk_id: &str) -> Result<PathBuf, String> {
    let desks = desks.ok_or("no desks directory: Taji runs stateless")?;
    load(desks)
        .into_iter()
        .find(|(_, meta, _, _)| meta.id.to_string() == desk_id)
        .map(|(path, ..)| path)
        .ok_or_else(|| format!("no desk {desk_id} under {}", desks.display()))
}

/// Every Desk under `dir` — each directory holding a `desk.json` — most
/// recently active first. A directory that does not read is logged and
/// skipped; a missing `dir` is no Desks.
#[must_use]
pub fn load(dir: &Path) -> Vec<LoadedDesk> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut desks: Vec<LoadedDesk> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| behind::is_file(&path.join(DESK_JSON)))
        .filter_map(|path| {
            let read = read_meta(&path).and_then(|meta| Ok((meta, read_layout(&path)?)));
            match read {
                Ok((meta, record)) => {
                    let notes = read_notes(&path);
                    Some((path, meta, record, notes))
                }
                Err(e) => {
                    log::warn!("desks: skipping {} ({e})", path.display());
                    None
                }
            }
        })
        .collect();
    desks.sort_by_key(|d| std::cmp::Reverse(d.1.last_active));
    // A directory copied by hand carries its source's id; the most recent wins.
    let mut seen = HashSet::new();
    desks.retain(|(path, meta, _, _)| {
        let first = seen.insert(meta.id);
        if !first {
            log::warn!(
                "desks: skipping {} (desk {} again)",
                path.display(),
                meta.id
            );
        }
        first
    });
    desks
}

/// Each Desk under `dir`'s flat playbooks into their versions
/// ([`unflatten_playbooks`]): once, at the stateful boot, before [`load`]; a
/// snapshot boot, and every other reader, writes nothing.
pub fn unflatten(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    (entries.filter_map(Result::ok))
        .map(|entry| entry.path())
        .filter(|path| behind::is_file(&path.join(DESK_JSON)))
        .for_each(|path| unflatten_playbooks(&path));
}

/// Each Desk under `dir`'s `layout.json` that does not decode, renamed
/// `layout.json.unread-<ms>` with a note on the Desk naming it, so [`load`]
/// reads the Desk with an empty layout: at the stateful boot, before [`load`],
/// which still skips the Desk of one that would not rename.
pub fn set_aside_unread(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let why = match read_meta(&path).map(|_| read_layout(&path)) {
            Ok(Err(e)) if e.kind() == io::ErrorKind::InvalidData => e,
            _ => continue,
        };
        let now = taji_types::clock::now();
        let aside = path.join(format!("{LAYOUT_JSON}.unread-{}", now.as_millisecond()));
        let note = Note {
            at_utc: now.as_second(),
            author: "layout".into(),
            text: format!(
                "This desk's panes and drawings did not read ({why}), so it opened empty; they are kept as {}",
                aside.display()
            ),
        };
        let told = fs::rename(path.join(LAYOUT_JSON), &aside).and_then(|()| {
            (fs::OpenOptions::new().create(true).append(true))
                .open(path.join(NOTES_JSONL))?
                .write_all(notes_jsonl(std::slice::from_ref(&note)).as_bytes())
        });
        match told {
            Ok(()) => log::warn!("desks: {}: {}", path.display(), note.text),
            Err(e) => log::warn!(
                "desks: {}'s layout.json did not read ({why}) and was not set aside whole ({e})",
                path.display()
            ),
        }
    }
}

/// Each Desk under `dir` that [`load`] skips over a file that does not read,
/// in a sentence naming the file; nothing of it is touched.
#[must_use]
pub fn unread(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    (entries.filter_map(Result::ok).map(|entry| entry.path()))
        .filter(|path| path.join(DESK_JSON).is_file())
        .filter_map(|path| {
            let (file, why) = match read_meta(&path).map(|_| read_layout(&path)) {
                Err(why) => (DESK_JSON, why),
                Ok(Err(why)) => (LAYOUT_JSON, why),
                Ok(Ok(_)) => return None,
            };
            Some(format!(
                "A desk did not open because {} did not read ({why}); its files are left as they \
                 are, so restore that one from a backup and start Taji again",
                path.join(file).display()
            ))
        })
        .collect()
}

/// Each flat `playbooks/<id>.md` (a Desk saved before playbook versions, or
/// restored from a copy of one) into `playbooks/<id>/`: renamed to `1.md`,
/// keeping its mtime, where that holds no version (absent, or left empty by an
/// interrupted move); else stored as the next version unless its text is the
/// head's, then removed, any seat left as it was. Safe to run twice and to
/// interrupt.
fn unflatten_playbooks(path: &Path) {
    let root = path.join(PLAYBOOKS);
    let Ok(files) = fs::read_dir(&root) else {
        return;
    };
    for file in files.filter_map(Result::ok).map(|entry| entry.path()) {
        let Some(id) = file
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".md"))
            .filter(|_| file.is_file())
        else {
            continue;
        };
        let dir = root.join(id);
        let moved = match kept(&dir, PLAYBOOK_FILES).last() {
            None => fs::create_dir_all(&dir).and_then(|()| fs::rename(&file, dir.join("1.md"))),
            Some(head) => fs::read_to_string(&file).and_then(|text| {
                if fs::read_to_string(dir.join(format!("{}.md", head.version))).ok()
                    != Some(text.clone())
                {
                    write_version(&dir, "md", 0, &text, "")?;
                }
                fs::remove_file(&file)
            }),
        };
        if let Err(e) = moved {
            log::warn!("desks: {} stays flat ({e})", file.display());
        }
    }
}

/// A new directory for `desk` under `dir`, its three mirrored files handed
/// over ([`behind`]).
///
/// # Errors
/// Whatever the filesystem answered; the directory is removed.
pub fn create(dir: &Path, desk: &Desk) -> io::Result<PathBuf> {
    let base = match slug(desk.name.as_deref().unwrap_or_default()) {
        slug if !is_segment(&slug) => desk.id.to_string(),
        slug => slug,
    };
    let hex = desk.id.0.simple().to_string();
    // A v7 id's first 8 hex are its timestamp's top bits, shared by every id
    // minted in the same ~65 s, so a third Desk of one name takes the whole id.
    let path = [
        base.clone(),
        format!("{base}-{}", &hex[..8]),
        format!("{base}-{hex}"),
    ]
    .into_iter()
    .map(|name| dir.join(name))
    .find(|path| !path.exists())
    .ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("every directory name for desk {} is taken", desk.id),
        )
    })?;
    fs::create_dir_all(&path)?;
    let (meta, record) = persist::capture(desk);
    let mirrored = mirrored(&meta, &record, &desk.notes);
    for (file, body) in MIRRORED.iter().zip(mirrored) {
        if let Err(e) = behind::put(&path.join(file), body.into_bytes()) {
            remove(&path);
            return Err(e);
        }
    }
    Ok(path)
}

/// [`MIRRORED`]'s bytes.
fn mirrored(meta: &DeskMeta, record: &LayoutRecord, notes: &[Note]) -> [String; 3] {
    [desk_json(meta), layout_json(record), notes_jsonl(notes)]
}

/// Hand over ([`behind`]) each of `desk`'s mirrored files whose bytes differ
/// from what `last` holds for it. The first sight of a Desk this run seeds
/// `last` from disk, so a restored Desk nobody touched writes nothing. One
/// whose directory is refused is logged and retried next pass.
pub fn write_if_changed(path: &Path, desk: &Desk, last: &mut HashMap<DeskId, [String; 3]>) {
    let (meta, record) = persist::capture(desk);
    let next = mirrored(&meta, &record, &desk.notes);
    let last = last.entry(desk.id).or_insert_with(|| {
        MIRRORED.map(|file| behind::read_to_string(&path.join(file)).unwrap_or_default())
    });
    for ((file, prev), next) in MIRRORED.iter().zip(last.iter_mut()).zip(next) {
        if *prev == next {
            continue;
        }
        let target = path.join(file);
        match behind::put(&target, next.as_bytes()) {
            Ok(()) => *prev = next,
            Err(e) => log::warn!("desks: {} not written ({e})", target.display()),
        }
    }
}

/// The Desk's directory and everything in it.
pub fn remove(path: &Path) {
    behind::forget(path);
    if let Err(e) = fs::remove_dir_all(path) {
        log::warn!("desks: {} not removed ({e})", path.display());
    }
}

/// `DESK.md`, or `""` when there is none.
#[must_use]
pub fn read_instructions(path: &Path) -> String {
    fs::read(path.join(INSTRUCTIONS))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// Write `DESK.md` or `documents/<name>`. Only what is written is validated:
/// a file the user added by hand lists as it is.
///
/// # Errors
/// [`WriteError::Name`] for any other `file`, [`WriteError::TooLong`] past the
/// cap, [`WriteError::Io`] for the filesystem's refusal.
pub fn write_file(path: &Path, file: &str, body: &[u8]) -> Result<(), WriteError> {
    let (target, cap) = if file == INSTRUCTIONS {
        (path.join(INSTRUCTIONS), MAX_INSTRUCTIONS)
    } else {
        let name = file.strip_prefix("documents/").ok_or(WriteError::Name)?;
        if !is_segment(name) {
            return Err(WriteError::Name);
        }
        (path.join(DOCUMENTS).join(name), MAX_DOCUMENT)
    };
    if body.len() > cap {
        return Err(WriteError::TooLong);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(&target, body)?;
    Ok(())
}

/// `[a-z0-9_-]`, 1 to 64 of them: a name that is a directory on every OS, so
/// never a device name ([`is_segment`]).
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && is_segment(name)
}

/// Whether `part` is one plain path segment on every OS Taji runs on — the one
/// rule for every name the wire joins under a desk. Not empty, `.` or `..`, at
/// most [`MAX_SEGMENT`] bytes; none of Windows' reserved characters (`\` and
/// `:` above all: a separator, a drive or a UNC root that replaces the base on
/// `Path::join`, and the `::$DATA` stream) nor a control character; no
/// trailing `.` or space, which Windows drops; and no device name (`CON`,
/// `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`) in any case or before
/// any extension.
#[must_use]
pub fn is_segment(part: &str) -> bool {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    if part.is_empty() || part.len() > MAX_SEGMENT || part == "." || part == ".." {
        return false;
    }
    if part.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
    }) || part.ends_with(['.', ' '])
    {
        return false;
    }
    let stem = part.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_lowercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !(RESERVED.contains(&stem.as_str()) || numbered("com") || numbered("lpt"))
}

/// `(name, bytes, modified UTC seconds)` per file under `documents/`, by
/// name. A link is no file, and a `documents` that is a link holds none: a
/// read follows none out of the Desk's folder.
#[must_use]
pub fn documents(path: &Path) -> Vec<(String, u64, i64)> {
    let folder = path.join(DOCUMENTS);
    if !fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut documents: Vec<(String, u64, i64)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = fs::symlink_metadata(entry.path())
                .ok()
                .filter(fs::Metadata::is_file)?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs() as i64);
            Some((
                entry.file_name().to_string_lossy().into_owned(),
                meta.len(),
                modified,
            ))
        })
        .collect();
    documents.sort_by(|a, b| a.0.cmp(&b.0));
    documents
}

/// One document by the name [`documents`] lists it under — never a path, so a
/// name cannot reach outside `documents/`: `(bytes, modified, body)`, `body`
/// `None` where it is past `bound` bytes, as listed (then it is never opened)
/// or as read ([`bounded`]).
#[must_use]
pub fn document(
    path: &Path,
    name: &str,
    bound: Option<u64>,
) -> Option<(u64, i64, Option<Vec<u8>>)> {
    let (name, bytes, modified) = documents(path).into_iter().find(|(n, _, _)| n == name)?;
    if bound.is_some_and(|bound| bytes > bound) {
        return Some((bytes, modified, None));
    }
    let file = fs::File::open(path.join(DOCUMENTS).join(name)).ok()?;
    Some((bytes, modified, bounded(file, bound).ok()?))
}

/// All of `file`, or `None` past `bound` bytes, as a file grown since its
/// listing is, reading one byte past `bound` at most.
fn bounded(file: impl io::Read, bound: Option<u64>) -> io::Result<Option<Vec<u8>>> {
    let mut body = Vec::new();
    io::Read::read_to_end(
        &mut file.take(bound.map_or(u64::MAX, |bound| bound + 1)),
        &mut body,
    )?;
    Ok(bound
        .is_none_or(|bound| body.len() as u64 <= bound)
        .then_some(body))
}

/// Lowercase, runs of anything but `[a-z0-9]` as one `-`, no `-` at either end.
#[must_use]
pub fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_string()
}

/// `desk.json`'s bytes.
#[must_use]
pub fn desk_json(meta: &DeskMeta) -> String {
    serde_json::to_string_pretty(meta).expect("invariant: DeskMeta is always printable") + "\n"
}

/// `layout.json`'s bytes: the record with its `schemaVersion` inside.
#[must_use]
pub fn layout_json(record: &LayoutRecord) -> String {
    let mut layout =
        serde_json::to_value(record).expect("invariant: LayoutRecord is always printable");
    layout["schemaVersion"] = LAYOUT_SCHEMA_VERSION.into();
    serde_json::to_string_pretty(&layout).expect("invariant: a Value is always printable") + "\n"
}

/// Holds `notes` to [`MAX_NOTES`], the oldest dropped, and each text to
/// [`MAX_NOTE`], cut at a character.
pub fn cap_notes(notes: &mut Vec<Note>) {
    notes.drain(..notes.len().saturating_sub(MAX_NOTES));
    for note in notes.iter_mut().filter(|note| note.text.len() > MAX_NOTE) {
        note.text.truncate(note.text.floor_char_boundary(MAX_NOTE));
    }
}

/// `notes.jsonl`'s bytes.
#[must_use]
pub fn notes_jsonl(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|note| {
            serde_json::to_string(note).expect("invariant: a Note is always printable") + "\n"
        })
        .collect()
}

/// `desk.json`.
///
/// # Errors
/// The file is missing, unreadable, or not a [`DeskMeta`].
pub fn read_meta(path: &Path) -> io::Result<DeskMeta> {
    serde_json::from_str(&behind::read_to_string(&path.join(DESK_JSON))?).map_err(invalid)
}

/// `layout.json` at its own `schemaVersion` (the current one when it names
/// none); a missing file is an empty Desk.
///
/// # Errors
/// The file is unreadable, not JSON, or a record this build cannot decode.
pub fn read_layout(path: &Path) -> io::Result<LayoutRecord> {
    let text = match behind::read_to_string(&path.join(LAYOUT_JSON)) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(empty_layout()),
        Err(e) => return Err(e),
    };
    let value: Value = serde_json::from_str(&text).map_err(invalid)?;
    let version = value["schemaVersion"]
        .as_i64()
        .unwrap_or(LAYOUT_SCHEMA_VERSION);
    persist::decode(version, &text).map_err(invalid)
}

/// `notes.jsonl`, oldest first; a missing file is no notes and a line that
/// does not read is logged and skipped.
#[must_use]
pub fn read_notes(path: &Path) -> Vec<Note> {
    let Ok(text) = behind::read_to_string(&path.join(NOTES_JSONL)) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            serde_json::from_str(line)
                .map_err(|e| log::warn!("desks: {} has a bad note ({e})", path.display()))
                .ok()
        })
        .collect()
}

/// A Desk with no panes.
#[must_use]
pub fn empty_layout() -> LayoutRecord {
    LayoutRecord {
        layout: DeskLayoutRecord::Empty,
        popup: None,
        panes: Vec::new(),
        annotations: std::collections::BTreeMap::new(),
        agent_pane_provenance: std::collections::BTreeMap::new(),
        chart_pane_id: None,
        sync: taji_pane_layout::Sync::default(),
        pane_views: std::collections::BTreeMap::new(),
        popup_rect: None,
        layouts: taji_pane_layout::LayoutSlot::first(),
        answers: Vec::new(),
    }
}

/// An agent-written indicator's name: `[a-z][a-z0-9_]{0,63}`.
#[must_use]
pub fn is_indicator_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// One version of an agent-written indicator as [`indicators`] reads it.
#[derive(Debug)]
pub struct Stored {
    pub name: String,
    pub n: u32,
    /// `<N>.rs`; else `<N>.ts`, an AssemblyScript version.
    pub rust: bool,
    pub source: String,
}

/// A version file's number and whether it is Rust: `<N>.rs` or `<N>.ts`,
/// `N` a u32 as it prints.
fn version(file: &str) -> Option<(u32, bool)> {
    let (stem, rust) = match file.strip_suffix(".rs") {
        Some(stem) => (stem, true),
        None => (file.strip_suffix(".ts")?, false),
    };
    let n = stem.parse::<u32>().ok().filter(|n| n.to_string() == stem)?;
    Some((n, rust))
}

/// Every version under `indicators/`, by (name, n), one per number: the
/// `<N>.rs` where a `<N>.ts` lies beside it. A name failing
/// [`is_indicator_name`], a file other than `<N>.rs` or `<N>.ts` (`N` a u32
/// as it prints), and a source that is not UTF-8 are skipped.
#[must_use]
pub fn indicators(path: &Path) -> Vec<Stored> {
    let Ok(names) = fs::read_dir(path.join(INDICATORS)) else {
        return Vec::new();
    };
    let mut stored = Vec::new();
    for dir in names.filter_map(Result::ok).map(|entry| entry.path()) {
        let Some(name) = dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| is_indicator_name(n))
        else {
            continue;
        };
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file in files.filter_map(Result::ok) {
            let file = file.file_name();
            let Some((n, rust)) = file.to_str().and_then(version) else {
                continue;
            };
            let Ok(source) = fs::read_to_string(dir.join(&file)) else {
                continue;
            };
            stored.push(Stored {
                name: name.to_string(),
                n,
                rust,
                source,
            });
        }
    }
    stored.sort_by(|a, b| (&a.name, a.n, !a.rust).cmp(&(&b.name, b.n, !b.rust)));
    stored.dedup_by(|later, kept| (&later.name, later.n) == (&kept.name, kept.n));
    stored
}

/// The pointer file of a versioned directory: the version that runs.
const SEATED: &str = "seated";

/// A file's version number: the stem before its first `.`, a u32 as it prints.
fn stem(file: &str) -> Option<u32> {
    let (stem, _) = file.split_once('.')?;
    stem.parse::<u32>().ok().filter(|n| n.to_string() == stem)
}

/// `text` as `<N>.<ext>` in `dir`, then `note` as `<N>.note` when not empty,
/// `N` above `after` and above every `<N>.*` in `dir`, so a version held on
/// disk but not in memory (one that no longer compiles, or an AssemblyScript
/// one) is never rewritten. The version written.
///
/// # Errors
/// The filesystem's refusal, or a version on disk numbered `u32::MAX`.
pub fn write_version(dir: &Path, ext: &str, after: u32, text: &str, note: &str) -> io::Result<u32> {
    let n = next_version(dir, after)?;
    put_version(dir, n, ext, text, note)?;
    Ok(n)
}

/// [`write_version`] of an indicator's Rust `source` held to `expected`, whose
/// file is written first: no version lies on disk without its answers.
///
/// # Errors
/// As [`write_version`].
pub fn write_indicator(
    dir: &Path,
    after: u32,
    source: &str,
    note: &str,
    expected: &[IndicatorAnswer],
) -> io::Result<u32> {
    let n = next_version(dir, after)?;
    if !expected.is_empty() {
        let file = crate::expected::indicator_file(expected);
        write_atomic(&expected_file(dir, n), file.as_bytes())?;
    }
    put_version(dir, n, "rs", source, note)?;
    Ok(n)
}

fn expected_file(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("{n}.expected.json"))
}

/// The expected answers version `n` of the indicator in `dir` holds.
///
/// # Errors
/// Names their file, and why it does not load.
pub fn expected(dir: &Path, n: u32) -> Result<Vec<IndicatorAnswer>, String> {
    crate::expected::load_indicator_file(&expected_file(dir, n))
}

/// The number above `after` and every `<N>.*` in `dir`, made if absent.
fn next_version(dir: &Path, after: u32) -> io::Result<u32> {
    fs::create_dir_all(dir)?;
    let on_disk = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|file| file.file_name().to_str().and_then(stem))
        .max();
    (on_disk.unwrap_or(0).max(after))
        .checked_add(1)
        .ok_or_else(|| {
            io::Error::other(format!(
                "{} has a version numbered {}",
                dir.display(),
                u32::MAX
            ))
        })
}

fn put_version(dir: &Path, n: u32, ext: &str, text: &str, note: &str) -> io::Result<()> {
    write_atomic(&dir.join(format!("{n}.{ext}")), text.as_bytes())?;
    if !note.is_empty() {
        write_atomic(&dir.join(format!("{n}.note")), note.as_bytes())?;
    }
    Ok(())
}

/// A Desk custom's version files: `<N>.rs`, or a held AssemblyScript `<N>.ts`.
pub const INDICATOR_FILES: &[&str] = &["rs", "ts"];
/// A saved playbook's version files.
pub const PLAYBOOK_FILES: &[&str] = &["md"];

/// Every version in `dir`, oldest first: one per `N` holding a `<N>.<ext>`,
/// `ext` one of `exts` (any other file is no version), its note `<N>.note`
/// (empty with none), its time the version file's modified time, which is
/// never rewritten, and `runs` and `expected_changed` (a custom's marked by
/// [`crate::customs::versions`]).
#[must_use]
pub fn kept(dir: &Path, exts: &[&str]) -> Vec<DeskVersion> {
    let Ok(files) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut kept: Vec<DeskVersion> = files
        .filter_map(Result::ok)
        .filter_map(|file| {
            let name = file.file_name();
            let name = name.to_str()?;
            let (_, ext) = name.split_once('.')?;
            let n = stem(name).filter(|_| exts.contains(&ext))?;
            let at_utc = file
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs() as i64);
            Some(DeskVersion {
                version: n,
                note: String::new(),
                at_utc,
                runs: true,
                expected_changed: Vec::new(),
            })
        })
        .collect();
    kept.sort_by_key(|k| k.version);
    kept.dedup_by_key(|k| k.version);
    for k in &mut kept {
        k.note = fs::read_to_string(dir.join(format!("{}.note", k.version))).unwrap_or_default();
    }
    kept
}

/// The version `dir`'s `seated` file names, held or not; `None` without one.
#[must_use]
pub fn seated(dir: &Path) -> Option<u32> {
    fs::read_to_string(dir.join(SEATED))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// `n` as `dir`'s `seated` file; `None` removes it, so the newest runs. No
/// version file is touched.
///
/// # Errors
/// The filesystem's refusal; an absent file to remove is none.
pub fn seat(dir: &Path, n: Option<u32>) -> io::Result<()> {
    match n {
        Some(n) => write_atomic(&dir.join(SEATED), n.to_string().as_bytes()),
        None => match fs::remove_file(dir.join(SEATED)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// `dir`'s versions, each a `<N>.<ext>` of `exts` ([`kept`]), and which of them runs.
#[must_use]
pub fn versions(dir: &Path, exts: &[&str]) -> DeskVersions {
    let versions = kept(dir, exts);
    let head = versions.last().map(|k| k.version);
    let seated = seated(dir)
        .filter(|n| versions.iter().any(|k| k.version == *n))
        .or(head);
    DeskVersions {
        head,
        seated,
        versions,
        expected_changed: Vec::new(),
    }
}

fn invalid(e: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_pane_layout::PaneLayout;

    /// A link under `documents/`, or `documents` itself as one, is no
    /// document: a read follows none out of the Desk's folder.
    #[cfg(unix)]
    #[test]
    fn a_link_in_documents_is_no_document() {
        let (desk, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(out.path().join("secret"), "s").unwrap();
        fs::create_dir(desk.path().join(DOCUMENTS)).unwrap();
        fs::write(desk.path().join(DOCUMENTS).join("a.md"), "a").unwrap();
        let link = desk.path().join(DOCUMENTS).join("x.md");
        std::os::unix::fs::symlink(out.path().join("secret"), link).unwrap();
        let names =
            |path: &Path| -> Vec<String> { documents(path).into_iter().map(|d| d.0).collect() };
        assert_eq!(names(desk.path()), ["a.md"]);
        assert_eq!(document(desk.path(), "x.md", None), None);

        let linked = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(out.path(), linked.path().join(DOCUMENTS)).unwrap();
        assert_eq!(names(linked.path()), [""; 0]);
        assert_eq!(document(linked.path(), "secret", None), None);
    }

    /// A document that grew past its bound after it was listed is no body,
    /// no more than one byte past the bound of it read; unbounded, all of it.
    #[test]
    fn a_document_grown_past_1_mib_after_its_listing_is_refused() {
        struct Counted<R>(R, usize);
        impl<R: io::Read> io::Read for &mut Counted<R> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += n;
                Ok(n)
            }
        }
        let mut grown = Counted(io::Read::take(io::repeat(7), 8 << 20), 0);
        assert_eq!(bounded(&mut grown, Some(1 << 20)).unwrap(), None);
        assert!(grown.1 <= (1 << 20) + 1, "{} bytes read", grown.1);
        let mut whole = Counted(io::Read::take(io::repeat(7), 8 << 20), 0);
        assert_eq!(
            bounded(&mut whole, None).unwrap().map(|b| b.len()),
            Some(8 << 20)
        );
    }

    fn desk(name: Option<&str>) -> Desk {
        let mut desk = Desk::new(PaneLayout::create());
        desk.name = name.map(str::to_string);
        desk
    }

    /// The Desks sit under the state dir, the one the kernel lock covers.
    #[test]
    fn the_desks_sit_under_the_state_dir() {
        assert_eq!(
            desks_dir(),
            (!taji_persist::stateless()).then(|| taji_persist::state_dir().join("desks"))
        );
    }

    /// A layout this Taji cannot read, torn or a newer Taji's, costs the Desk
    /// its panes and drawings alone: the file is kept beside itself, a note
    /// names it, and the Desk loads with the rest.
    #[test]
    fn a_layout_that_does_not_read_is_set_aside_and_its_desk_loads() {
        let newer = format!(r#"{{"schemaVersion":{}}}"#, LAYOUT_SCHEMA_VERSION + 1);
        for unread in ["{\"layout\":", "{}", &newer] {
            let dir = tempfile::tempdir().expect("a temp desks dir");
            let mut original = desk(Some("Open Drive"));
            original.notes.push(Note {
                at_utc: 1_788_465_300,
                author: "claude-code".to_string(),
                text: "AAPL held 200 today".to_string(),
            });
            let at_ten = taji_brokerage::alerts::AlertFire::EtWall {
                hour: 10,
                minute: 0,
            };
            original.watches.push(crate::watches::new(
                crate::watches::instant(at_ten, None).unwrap(),
                Default::default(),
                1_788_465_300,
            ));
            let path = create(dir.path(), &original).expect("the desk is created");
            behind::flush();
            fs::write(path.join(LAYOUT_JSON), unread).unwrap();
            fs::create_dir(path.join(INDICATORS)).unwrap();

            // Twice: a second boot finds nothing to set aside.
            set_aside_unread(dir.path());
            set_aside_unread(dir.path());

            let loaded = load(dir.path());
            let [(_, meta, record, notes)] = &loaded[..] else {
                panic!("{unread}: {} desks", loaded.len());
            };
            assert_eq!(meta.name.as_deref(), Some("Open Drive"));
            assert_eq!(meta.watches.len(), 1);
            assert_eq!(record, &empty_layout());
            assert!(path.join(INDICATORS).is_dir());
            let kept: Vec<PathBuf> = fs::read_dir(&path)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|file| file.to_string_lossy().contains("layout.json.unread-"))
                .collect();
            let [aside] = &kept[..] else {
                panic!("{unread}: {kept:?}");
            };
            assert_eq!(fs::read_to_string(aside).unwrap(), unread);
            let [first, told] = &notes[..] else {
                panic!("{unread}: {notes:?}");
            };
            assert_eq!(first.text, "AAPL held 200 today");
            assert!(told.text.contains(&aside.display().to_string()), "{told:?}");
        }
    }

    #[test]
    fn a_created_desk_loads_back() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let mut original = desk(Some("Open Drive"));
        original.notes.push(Note {
            at_utc: 1_788_465_300,
            author: "claude-code".to_string(),
            text: "AAPL held 200 today".to_string(),
        });
        let path = create(dir.path(), &original).expect("the desk is created");
        assert_eq!(path, dir.path().join("open-drive"));

        let loaded = load(dir.path());
        assert_eq!(loaded.len(), 1);
        let (at, meta, record, notes) = &loaded[0];
        let (want_meta, want_record) = persist::capture(&original);
        assert_eq!(at, &path);
        assert_eq!(meta.id, want_meta.id);
        assert_eq!(meta.name, want_meta.name);
        assert_eq!(meta.created_at, want_meta.created_at);
        assert_eq!(
            meta.last_active.timestamp(),
            want_meta.last_active.timestamp()
        );
        assert_eq!(record, &want_record);
        assert_eq!(notes, &original.notes);
    }

    #[test]
    fn a_slug_is_lowercase_words_joined_by_dashes() {
        assert_eq!(slug("  Open Drive!! "), "open-drive");
        assert_eq!(slug("RKLB/5m -- swing"), "rklb-5m-swing");
        assert_eq!(slug("!!!"), "");
    }

    #[test]
    fn a_taken_name_takes_the_ids_first_hex_and_no_name_is_the_id() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let (first, second) = (desk(Some("Same")), desk(Some("Same")));
        assert_eq!(
            create(dir.path(), &first).expect("the first"),
            dir.path().join("same")
        );
        let hex = second.id.0.simple().to_string();
        assert_eq!(
            create(dir.path(), &second).expect("the second"),
            dir.path().join(format!("same-{}", &hex[..8]))
        );
        let unnamed = desk(None);
        assert_eq!(
            create(dir.path(), &unnamed).expect("the unnamed"),
            dir.path().join(unnamed.id.to_string())
        );
        assert_eq!(load(dir.path()).len(), 3);
    }

    #[test]
    fn write_file_refuses_what_is_not_its_to_write() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        for file in [
            "../x",
            "a/b",
            "",
            "documents/",
            "documents/..",
            "documents/a/b",
        ] {
            assert!(
                matches!(write_file(dir.path(), file, b"x"), Err(WriteError::Name)),
                "{file}"
            );
        }
        let at_cap = vec![b'a'; MAX_INSTRUCTIONS];
        write_file(dir.path(), INSTRUCTIONS, &at_cap).expect("64 KiB is allowed");
        assert!(matches!(
            write_file(dir.path(), INSTRUCTIONS, &[at_cap, vec![b'a']].concat()),
            Err(WriteError::TooLong)
        ));
        write_file(dir.path(), "documents/plan.md", b"buy the open").expect("a document");
        assert_eq!(
            document(dir.path(), "plan.md", None).map(|(bytes, _, body)| (bytes, body)),
            Some((12, Some(b"buy the open".to_vec())))
        );
        assert_eq!(
            document(dir.path(), "plan.md", Some(11)).map(|(bytes, _, body)| (bytes, body)),
            Some((12, None))
        );
        assert!(document(dir.path(), "../DESK.md", None).is_none());
    }

    /// Windows reads `\` as a separator and a drive or UNC segment as a new
    /// root, and NTFS (as APFS by default) matches names case-insensitively and
    /// drops a trailing `.` or space: each of these escapes the desk or names
    /// another file there, so each is refused on every OS.
    #[test]
    fn write_file_refuses_what_windows_would_resolve_elsewhere() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        for file in [
            r"documents/..\..\x",
            r"documents/a\b",
            "documents/C:",
            "documents/C:x",
            "documents/plan.md.",
            "documents/plan.md ",
            "documents/plan.md::$DATA",
            "documents/NUL.txt",
            "documents/con",
            "documents/Com1.log",
            "documents/lpt9",
            "documents/a<b",
            "documents/a|b",
            "documents/a?b",
            "documents/a*b",
            "documents/a\"b",
            "documents/a\u{1}b",
        ] {
            assert!(
                matches!(write_file(dir.path(), file, b"x"), Err(WriteError::Name)),
                "{file:?}"
            );
        }
        // The longest name whose `.tmp` still fits a filesystem's 255 bytes.
        let long = "a".repeat(MAX_SEGMENT);
        for file in [
            "documents/plan.md".to_string(),
            "documents/q3.plan.v2.md".to_string(),
            "documents/.hidden".to_string(),
            "documents/console.md".to_string(),
            "documents/com10.log".to_string(),
            format!("documents/{long}"),
        ] {
            write_file(dir.path(), &file, b"x").unwrap_or_else(|e| panic!("{file}: {e}"));
        }
        assert!(matches!(
            write_file(dir.path(), &format!("documents/{long}a"), b"x"),
            Err(WriteError::Name)
        ));
    }

    /// Every name that becomes a directory is a segment too: a dataset named
    /// for a device, and a desk whose slug is one.
    #[test]
    fn a_device_name_is_no_dataset_and_no_desk_directory() {
        for name in ["con", "prn", "aux", "nul", "com1", "lpt9"] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(valid_name("breakout"));
        assert!(valid_name("console"));
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let con = desk(Some("Con"));
        assert_eq!(
            create(dir.path(), &con).expect("the desk"),
            dir.path().join(con.id.to_string())
        );
    }

    #[test]
    fn write_if_changed_writes_once_then_only_what_changed() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let mut live = desk(Some("Open Drive"));
        let mut last = HashMap::new();
        write_if_changed(dir.path(), &live, &mut last);
        behind::flush();
        let desk_json = dir.path().join(DESK_JSON);
        assert!(desk_json.is_file() && dir.path().join(LAYOUT_JSON).is_file());

        // Nothing changed: nothing is written, so a hand edit survives.
        fs::write(&desk_json, "sentinel").expect("a hand edit");
        write_if_changed(dir.path(), &live, &mut last);
        assert_eq!(
            fs::read_to_string(&desk_json).expect("desk.json"),
            "sentinel"
        );

        live.notes.push(Note {
            at_utc: 1,
            author: "wire".to_string(),
            text: "one".to_string(),
        });
        write_if_changed(dir.path(), &live, &mut last);
        assert_eq!(read_notes(dir.path()), live.notes);
        behind::flush();
        assert_eq!(
            fs::read_to_string(&desk_json).expect("desk.json"),
            "sentinel"
        );
    }

    #[test]
    fn a_desk_whose_desk_json_does_not_read_is_skipped() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let good = create(dir.path(), &desk(Some("good"))).expect("good");
        let bad = create(dir.path(), &desk(Some("bad"))).expect("bad");
        behind::flush();
        fs::write(bad.join(DESK_JSON), "{not json").expect("corrupt it");
        let loaded = load(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].0, good);
    }

    #[test]
    fn indicators_are_sorted_versions_and_foreign_files_are_not() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        write_version(&dir.path().join(INDICATORS).join("atr"), "rs", 0, "a", "").expect("written");
        let root = dir.path().join(INDICATORS);
        fs::create_dir_all(root.join("rsi_ts")).unwrap();
        for (file, source) in [("2.rs", "two"), ("10.ts", "ten"), ("1.rs", "one")] {
            fs::write(root.join("rsi_ts").join(file), source).unwrap();
        }
        for foreign in [
            "rsi_ts/01.rs",
            "rsi_ts/x.rs",
            "rsi_ts/3.js",
            "rsi_ts/-1.ts",
            "rsi_ts/notes.md",
            "Bad/1.rs",
            "9lives/1.ts",
        ] {
            let file = root.join(foreign);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
        }
        fs::write(root.join("stray.rs"), "x").unwrap();
        let got: Vec<(String, u32, String)> = indicators(dir.path())
            .into_iter()
            .map(|s| (s.name, s.n, s.source))
            .collect();
        let want = [
            ("atr", 1, "a"),
            ("rsi_ts", 1, "one"),
            ("rsi_ts", 2, "two"),
            ("rsi_ts", 10, "ten"),
        ]
        .map(|(name, n, s)| (name.to_string(), n, s.to_string()));
        assert_eq!(got, want);
    }

    #[test]
    fn an_assemblyscript_version_reads_beside_rust_and_the_next_write_is_above_both() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let versions = dir.path().join(INDICATORS).join("rsi");
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join("1.ts"), "old").unwrap();
        fs::write(versions.join("2.rs"), "new").unwrap();
        let got: Vec<(u32, bool, String)> = indicators(dir.path())
            .into_iter()
            .map(|s| (s.n, s.rust, s.source))
            .collect();
        assert_eq!(
            got,
            [(1, false, "old".to_string()), (2, true, "new".to_string())]
        );
        assert_eq!(
            write_version(
                &dir.path().join(INDICATORS).join("rsi"),
                "rs",
                0,
                "next",
                ""
            )
            .unwrap(),
            3
        );
        assert_eq!(fs::read_to_string(versions.join("3.rs")).unwrap(), "next");
    }

    #[test]
    fn a_write_goes_above_the_last_version_never_into_a_gap() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let versions = dir.path().join(INDICATORS).join("rsi");
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join("1.rs"), "one").unwrap();
        fs::write(versions.join("3.ts"), "three").unwrap();
        assert_eq!(
            write_version(
                &dir.path().join(INDICATORS).join("rsi"),
                "rs",
                0,
                "next",
                ""
            )
            .unwrap(),
            4
        );
        assert_eq!(fs::read_to_string(versions.join("4.rs")).unwrap(), "next");
        assert!(!versions.join("2.rs").exists());
    }

    #[test]
    fn a_number_held_as_both_rust_and_assemblyscript_reads_as_the_rust() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let versions = dir.path().join(INDICATORS).join("rsi");
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join("1.ts"), "assemblyscript").unwrap();
        fs::write(versions.join("1.rs"), "rust").unwrap();
        let got: Vec<(u32, bool, String)> = indicators(dir.path())
            .into_iter()
            .map(|s| (s.n, s.rust, s.source))
            .collect();
        assert_eq!(got, [(1, true, "rust".to_string())]);
    }

    #[test]
    fn write_version_never_rewrites_a_version_on_disk() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        assert_eq!(
            write_version(&dir.path().join(INDICATORS).join("x"), "rs", 0, "one", "").unwrap(),
            1
        );
        assert_eq!(
            write_version(&dir.path().join(INDICATORS).join("x"), "rs", 0, "two", "").unwrap(),
            2
        );
        let one = dir.path().join(INDICATORS).join("x/1.rs");
        assert_eq!(fs::read_to_string(one).unwrap(), "one");
    }

    #[test]
    fn write_version_refuses_past_the_last_version_number() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let versions = dir.path().join(INDICATORS).join("x");
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join(format!("{}.ts", u32::MAX)), "last").unwrap();
        assert!(write_version(&dir.path().join(INDICATORS).join("x"), "rs", 0, "one", "").is_err());
    }

    fn mtime_utc(file: &Path) -> i64 {
        let at = fs::metadata(file).unwrap().modified().unwrap();
        at.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    }

    #[test]
    fn a_version_never_rewrites_and_its_note_and_time_read_back() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let at = dir.path().join(PLAYBOOKS).join("swing");
        assert_eq!(write_version(&at, "md", 0, "one", "first try").unwrap(), 1);
        assert_eq!(write_version(&at, "md", 0, "two", "").unwrap(), 2);
        assert_eq!(
            write_version(&at, "md", 5, "six", "past a held 5").unwrap(),
            6
        );
        assert_eq!(fs::read_to_string(at.join("1.md")).unwrap(), "one");
        assert!(!at.join("2.note").exists());
        let note = |n: u32, note: &str| DeskVersion {
            version: n,
            note: note.to_string(),
            at_utc: mtime_utc(&at.join(format!("{n}.md"))),
            runs: true,
            expected_changed: Vec::new(),
        };
        assert_eq!(
            kept(&at, PLAYBOOK_FILES),
            [note(1, "first try"), note(2, ""), note(6, "past a held 5")]
        );
        assert!(kept(&at, PLAYBOOK_FILES)[0].at_utc > 0);
        assert!(kept(&dir.path().join("none"), PLAYBOOK_FILES).is_empty());
    }

    #[test]
    fn seat_writes_and_clears_the_pointer_touching_no_version_file() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let at = dir.path().join(INDICATORS).join("pulse");
        write_version(&at, "rs", 0, "one", "a note").unwrap();
        write_version(&at, "rs", 0, "two", "").unwrap();
        let files = || -> Vec<(String, Vec<u8>, std::time::SystemTime)> {
            let mut files: Vec<_> = ["1.rs", "1.note", "2.rs"]
                .map(|f| {
                    let file = at.join(f);
                    let mtime = fs::metadata(&file).unwrap().modified().unwrap();
                    (f.to_string(), fs::read(&file).unwrap(), mtime)
                })
                .into();
            files.sort();
            files
        };
        let before = files();
        assert_eq!(versions(&at, INDICATOR_FILES).seated, Some(2));

        seat(&at, Some(1)).unwrap();
        assert_eq!(seated(&at), Some(1));
        let seated_at_1 = versions(&at, INDICATOR_FILES);
        assert_eq!((seated_at_1.head, seated_at_1.seated), (Some(2), Some(1)));
        assert_eq!(seated_at_1.versions.len(), 2);
        assert_eq!(files(), before);
        assert_eq!(write_version(&at, "rs", 0, "three", "").unwrap(), 3);

        seat(&at, None).unwrap();
        seat(&at, None).expect("an absent pointer is no error");
        assert_eq!(seated(&at), None);
        assert_eq!(versions(&at, INDICATOR_FILES).seated, Some(3));

        fs::write(at.join(SEATED), "9").unwrap();
        assert_eq!(
            versions(&at, INDICATOR_FILES).seated,
            Some(3),
            "a pointer to no held version is the head"
        );
        assert_eq!(seated(&at), Some(9));
        let empty = versions(&dir.path().join("none"), INDICATOR_FILES);
        assert_eq!((empty.head, empty.seated), (None, None));
    }

    /// Every file under `root`, by path, with its bytes.
    fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    files.push((path.clone(), fs::read(path).unwrap()));
                }
            }
        }
        files.sort();
        files
    }

    #[test]
    fn load_moves_no_flat_playbook() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let path = create(dir.path(), &desk(Some("Old"))).expect("the desk is created");
        let flat = path.join(PLAYBOOKS).join("flat.md");
        fs::create_dir_all(flat.parent().unwrap()).unwrap();
        fs::write(&flat, "flat text").unwrap();
        assert_eq!(load(dir.path()).len(), 1);
        assert_eq!(fs::read_to_string(&flat).unwrap(), "flat text");
        assert!(!path.join(PLAYBOOKS).join("flat").exists());
    }

    #[test]
    fn a_stray_file_beside_the_versions_is_no_version() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        let at = dir.path().join(PLAYBOOKS).join("swing");
        for text in ["one", "two"] {
            write_version(&at, "md", 0, text, "").unwrap();
        }
        fs::write(at.join("3.bak"), "a backup").unwrap();
        fs::write(at.join("4.md~"), "an editor's").unwrap();
        let held: Vec<u32> = kept(&at, PLAYBOOK_FILES)
            .iter()
            .map(|k| k.version)
            .collect();
        assert_eq!(held, [1, 2]);
        let read = versions(&at, PLAYBOOK_FILES);
        assert_eq!((read.head, read.seated), (Some(2), Some(2)));
        assert_eq!(
            write_version(&at, "md", 0, "three", "").unwrap(),
            5,
            "a write still goes above every stem"
        );

        let at = dir.path().join(INDICATORS).join("pulse");
        write_version(&at, "rs", 0, "one", "").unwrap();
        fs::write(at.join("2.ts"), "held").unwrap();
        fs::write(at.join("3.md"), "no indicator's").unwrap();
        let held: Vec<u32> = kept(&at, INDICATOR_FILES)
            .iter()
            .map(|k| k.version)
            .collect();
        assert_eq!(held, [1, 2]);
    }

    #[test]
    fn a_flat_playbook_moves_to_version_1_at_boot() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let path = create(dir.path(), &desk(Some("Old"))).expect("the desk is created");
        let root = path.join(PLAYBOOKS);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("flat.md"), "flat text").unwrap();
        let mtime = mtime_utc(&root.join("flat.md"));

        unflatten(dir.path());
        assert_eq!(load(dir.path()).len(), 1);
        assert!(!root.join("flat.md").exists());
        assert_eq!(
            fs::read_to_string(root.join("flat/1.md")).unwrap(),
            "flat text"
        );
        assert_eq!(
            versions(&root.join("flat"), PLAYBOOK_FILES).versions[0].at_utc,
            mtime
        );

        let moved = tree(&root);
        unflatten(dir.path());
        assert_eq!(load(dir.path()).len(), 1);
        assert_eq!(tree(&root), moved, "a second load changes nothing");
    }

    #[test]
    fn a_move_interrupted_after_its_directory_finishes_next_boot() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let path = create(dir.path(), &desk(Some("Old"))).expect("the desk is created");
        let root = path.join(PLAYBOOKS);
        fs::create_dir_all(root.join("cut")).unwrap();
        fs::write(root.join("cut.md"), "cut text").unwrap();

        unflatten(dir.path());
        assert_eq!(load(dir.path()).len(), 1);
        assert!(!root.join("cut.md").exists());
        assert_eq!(
            fs::read_to_string(root.join("cut/1.md")).unwrap(),
            "cut text"
        );
    }

    #[test]
    fn a_flat_playbook_beside_versions_becomes_the_next_version() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let path = create(dir.path(), &desk(Some("Old"))).expect("the desk is created");
        let root = path.join(PLAYBOOKS);
        for (id, versions) in [("new", ["one", "two"]), ("same", ["one", "two"])] {
            for (n, text) in versions.iter().enumerate() {
                write_version(&root.join(id), "md", 0, text, "").unwrap();
                assert_eq!(
                    fs::read_to_string(root.join(id).join(format!("{}.md", n + 1))).unwrap(),
                    *text
                );
            }
        }
        fs::write(root.join("new.md"), "restored").unwrap();
        fs::write(root.join("same.md"), "two").unwrap();

        unflatten(dir.path());
        assert_eq!(load(dir.path()).len(), 1);
        assert!(!root.join("new.md").exists());
        assert!(!root.join("same.md").exists());
        assert_eq!(
            fs::read_to_string(root.join("new/3.md")).unwrap(),
            "restored"
        );
        assert_eq!(kept(&root.join("new"), PLAYBOOK_FILES).len(), 3);
        assert_eq!(
            kept(&root.join("same"), PLAYBOOK_FILES).len(),
            2,
            "the head's text stores nothing"
        );

        let moved = tree(&root);
        unflatten(dir.path());
        assert_eq!(load(dir.path()).len(), 1);
        assert_eq!(tree(&root), moved, "a second load changes nothing");
    }

    #[test]
    fn an_indicator_name_is_lowercase_first_and_64_at_most() {
        for good in ["a", "rsi_ts", "a1_b2", &"a".repeat(64)] {
            assert!(is_indicator_name(good), "{good}");
        }
        for bad in [
            "",
            "1a",
            "_a",
            "Rsi",
            "rsi-ts",
            "rsi.ts",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!is_indicator_name(bad), "{bad}");
        }
    }
}
