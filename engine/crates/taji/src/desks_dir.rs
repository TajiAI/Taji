//! A Desk on disk: one directory per Desk under [`desks_dir`], which the user
//! can `cd` into.
//!
//! | File | Holds | Written |
//! |---|---|---|
//! | `desk.json` | [`DeskMeta`] | the persist cadence, when its bytes change |
//! | `layout.json` | [`LayoutRecord`], `schemaVersion` inside | the same |
//! | `notes.jsonl` | one [`Note`] per line, oldest first, the newest [`MAX_NOTES`] | the same, whole file |
//! | `DESK.md` | the instructions, ≤ 64 KiB | [`write_file`]; absent is empty |
//! | `documents/<name>` | any bytes, ≤ 256 KiB | [`write_file`]; the user may add files by hand |
//! | `indicators/<name>/<N>.ts`, `<N>.test.ts` | one version of an agent-written indicator, immutable | `indicators/write` ([`write_indicator`]), never rewritten |
//!
//! The directory is named once, at creation, from the Desk's name ([`slug`]);
//! a rename never moves it. Every write is `taji_persist::write_atomic`
//! (`<file>.tmp`, synced, a rename, the directory synced), on the app thread:
//! the files are small and the rename is the atomicity.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use taji_pane_layout::persist::{
    self, DeskLayoutRecord, DeskMeta, LAYOUT_SCHEMA_VERSION, LayoutRecord,
};
use taji_pane_layout::{Desk, Note};
use taji_persist::write_atomic;
use taji_types::DeskId;

pub const DESK_JSON: &str = "desk.json";
pub const LAYOUT_JSON: &str = "layout.json";
pub const NOTES_JSONL: &str = "notes.jsonl";
pub const INSTRUCTIONS: &str = "DESK.md";
pub const DOCUMENTS: &str = "documents";
pub const INDICATORS: &str = "indicators";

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
        .filter(|path| path.join(DESK_JSON).is_file())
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

/// A new directory for `desk` under `dir`, holding its three mirrored files.
///
/// # Errors
/// Whatever the filesystem answered.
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
    write_atomic(&path.join(DESK_JSON), desk_json(&meta).as_bytes())?;
    write_atomic(&path.join(LAYOUT_JSON), layout_json(&record).as_bytes())?;
    write_atomic(&path.join(NOTES_JSONL), notes_jsonl(&desk.notes).as_bytes())?;
    Ok(path)
}

/// Write each of `desk`'s mirrored files whose bytes differ from what `last`
/// holds for it. The first sight of a Desk this run seeds `last` from disk, so
/// a restored Desk nobody touched writes nothing. A failed write is logged and
/// retried next pass.
pub fn write_if_changed(path: &Path, desk: &Desk, last: &mut HashMap<DeskId, [String; 3]>) {
    let (meta, record) = persist::capture(desk);
    let next = [
        desk_json(&meta),
        layout_json(&record),
        notes_jsonl(&desk.notes),
    ];
    let last = last.entry(desk.id).or_insert_with(|| {
        MIRRORED.map(|file| fs::read_to_string(path.join(file)).unwrap_or_default())
    });
    for ((file, prev), next) in MIRRORED.iter().zip(last.iter_mut()).zip(next) {
        if *prev == next {
            continue;
        }
        let target = path.join(file);
        match write_atomic(&target, next.as_bytes()) {
            Ok(()) => *prev = next,
            Err(e) => log::warn!("desks: {} not written ({e})", target.display()),
        }
    }
}

/// The Desk's directory and everything in it.
pub fn remove(path: &Path) {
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

/// `(name, bytes, modified UTC seconds)` per file under `documents/`, by name.
#[must_use]
pub fn documents(path: &Path) -> Vec<(String, u64, i64)> {
    let Ok(entries) = fs::read_dir(path.join(DOCUMENTS)) else {
        return Vec::new();
    };
    let mut documents: Vec<(String, u64, i64)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = fs::metadata(entry.path())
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
/// name cannot reach outside `documents/`: `(bytes, modified, body)`.
#[must_use]
pub fn document(path: &Path, name: &str) -> Option<(u64, i64, Vec<u8>)> {
    let (name, bytes, modified) = documents(path).into_iter().find(|(n, _, _)| n == name)?;
    let body = fs::read(path.join(DOCUMENTS).join(name)).ok()?;
    Some((bytes, modified, body))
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
    serde_json::from_str(&fs::read_to_string(path.join(DESK_JSON))?).map_err(invalid)
}

/// `layout.json` at its own `schemaVersion` (the current one when it names
/// none); a missing file is an empty Desk.
///
/// # Errors
/// The file is unreadable, not JSON, or a record this build cannot decode.
pub fn read_layout(path: &Path) -> io::Result<LayoutRecord> {
    let text = match fs::read_to_string(path.join(LAYOUT_JSON)) {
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
    let Ok(text) = fs::read_to_string(path.join(NOTES_JSONL)) else {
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
    pub source: String,
    pub test: Option<String>,
}

/// Every version under `indicators/`, by (name, n). A name failing
/// [`is_indicator_name`], a file whose stem is not a u32 as it prints, and a
/// source that is not UTF-8 are skipped.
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
            let Some(n) = file
                .to_str()
                .and_then(|f| f.strip_suffix(".ts"))
                .and_then(|stem| stem.parse::<u32>().ok().filter(|n| n.to_string() == stem))
            else {
                continue;
            };
            let Ok(source) = fs::read_to_string(dir.join(&file)) else {
                continue;
            };
            stored.push(Stored {
                name: name.to_string(),
                n,
                source,
                test: fs::read_to_string(dir.join(format!("{n}.test.ts"))).ok(),
            });
        }
    }
    stored.sort_by(|a, b| (&a.name, a.n).cmp(&(&b.name, b.n)));
    stored
}

/// `source` (and `test`) as the first version of `name` past `after` whose
/// file is not on disk, so a version held there but not in memory (one that
/// no longer compiles) is never rewritten; the test first, so a `.ts` on disk
/// is a whole version. The version written.
///
/// # Errors
/// The filesystem's refusal.
pub fn write_indicator(
    path: &Path,
    name: &str,
    after: u32,
    source: &str,
    test: Option<&str>,
) -> io::Result<u32> {
    let dir = path.join(INDICATORS).join(name);
    fs::create_dir_all(&dir)?;
    let n = (after + 1..)
        .find(|n| !dir.join(format!("{n}.ts")).exists())
        .expect("a free version");
    if let Some(test) = test {
        write_atomic(&dir.join(format!("{n}.test.ts")), test.as_bytes())?;
    }
    write_atomic(&dir.join(format!("{n}.ts")), source.as_bytes())?;
    Ok(n)
}

fn invalid(e: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_pane_layout::PaneLayout;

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
            document(dir.path(), "plan.md").map(|(bytes, _, body)| (bytes, body)),
            Some((12, b"buy the open".to_vec()))
        );
        assert!(document(dir.path(), "../DESK.md").is_none());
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
        fs::write(bad.join(DESK_JSON), "{not json").expect("corrupt it");
        let loaded = load(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].0, good);
    }

    #[test]
    fn indicators_are_sorted_versions_and_foreign_files_are_not() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        for (n, ts) in [(2, "two"), (10, "ten"), (1, "one")] {
            write_indicator(dir.path(), "rsi_ts", n - 1, ts, (n == 2).then_some("t"))
                .expect("written");
        }
        write_indicator(dir.path(), "atr", 0, "a", None).expect("written");
        let root = dir.path().join(INDICATORS);
        for foreign in [
            "rsi_ts/01.ts",
            "rsi_ts/x.ts",
            "rsi_ts/3.js",
            "rsi_ts/-1.ts",
            "rsi_ts/notes.md",
            "Bad/1.ts",
            "9lives/1.ts",
        ] {
            let file = root.join(foreign);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
        }
        fs::write(root.join("stray.ts"), "x").unwrap();
        let got: Vec<(String, u32, String, Option<String>)> = indicators(dir.path())
            .into_iter()
            .map(|s| (s.name, s.n, s.source, s.test))
            .collect();
        let want = [
            ("atr", 1, "a", None),
            ("rsi_ts", 1, "one", None),
            ("rsi_ts", 2, "two", Some("t")),
            ("rsi_ts", 10, "ten", None),
        ]
        .map(|(name, n, s, t)| (name.to_string(), n, s.to_string(), t.map(str::to_string)));
        assert_eq!(got, want);
    }

    #[test]
    fn write_indicator_never_rewrites_a_version_on_disk() {
        let dir = tempfile::tempdir().expect("a temp desk dir");
        assert_eq!(write_indicator(dir.path(), "x", 0, "one", None).unwrap(), 1);
        assert_eq!(write_indicator(dir.path(), "x", 0, "two", None).unwrap(), 2);
        let one = dir.path().join(INDICATORS).join("x/1.ts");
        assert_eq!(fs::read_to_string(one).unwrap(), "one");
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
