//! `GET /read/ui/sounds`, `POST /verb/ui/sounds/add`, `POST /verb/ui/sounds/remove`:
//! the user's own sound files, which a sound cue may name beside Taji's
//! (`packages/kit/shell/cues.ts`), under `<state dir>/sounds/` beside their index,
//! `sounds.json`. Served tokenless at `/app/sounds/<file>` ([`serve`]), as the
//! bundle is, so the window's sound page, which never signs in, plays them.
//! Answered on the connection thread.

use crate::wire::Code;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use base64::Engine;
use serde_json::json;
use taji_persist::write_atomic;
use taji_trading::ModelEvent;

use super::data::bad_ask;
use super::{Reply, Request, answers};
use crate::wire::ws::Stamper;

const DIR: &str = "sounds";
const INDEX: &str = "sounds.json";
/// A file at most: a cue is a few seconds (the window refuses one over five).
pub const MAX_BYTES: usize = 1024 * 1024;
const MAX_NAME: usize = 40;

/// One own sound, as `sounds/add` and the read answer it.
#[derive(Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct OwnSound {
    /// Its name in every pick.
    pub name: String,
    /// Its file under `<state dir>/sounds/`, served at `GET /app/sounds/<file>`.
    pub file: String,
}

/// A sound to keep.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSound {
    /// 1 to 40 characters; stored as its lowercased slug, a name already held replaced.
    pub name: String,
    /// The picked file's own name, read for its kind alone (`.wav`, `.mp3`, `.ogg`).
    pub file: String,
    /// The file's bytes in base64, 1 MiB at most.
    pub base64: String,
}

/// The sound to remove.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SoundName {
    /// The name it was added under.
    pub name: String,
}

/// What `GET /read/ui/sounds` answers: the user's own sounds, `[]` with none.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct OwnSounds<'a>(pub &'a [OwnSound]);

/// What `sounds/remove` answers: the name of the sound removed.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Unsounded {
    /// The name removed.
    pub name: String,
}

pub struct Sounds {
    dir: PathBuf,
    rows: Mutex<Vec<OwnSound>>,
}

impl Sounds {
    /// An unreadable index is one log line and no sounds.
    #[must_use]
    pub fn load(state: &Path) -> Self {
        let dir = state.join(DIR);
        Self {
            rows: Mutex::new(index(&dir)),
            dir,
        }
    }

    fn read(&self) -> Reply {
        let rows = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        Reply::of(200, &OwnSounds(&rows))
    }

    /// A name already held is replaced. The file is written before the index,
    /// so a failed write holds nothing new.
    fn add(&self, body: &[u8]) -> Reply {
        let body: NewSound = match answers::ask(body) {
            Ok(body) => body,
            Err(refusal) => return refusal,
        };
        let name = body.name.trim();
        if !(1..=MAX_NAME).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return bad_ask(format!("name is 1 to {MAX_NAME} characters"));
        }
        let Some(kind) = Path::new(&body.file)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .filter(|kind| mime(kind).is_some())
        else {
            return bad_ask("a sound is a .wav, .mp3 or .ogg file");
        };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&body.base64) else {
            return bad_ask("base64 is the file's bytes");
        };
        if bytes.len() > MAX_BYTES {
            return Reply::refusal(Code::TooLarge, "a sound is 1 MB at most");
        }
        let mut rows = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        let others: Vec<OwnSound> = rows
            .iter()
            .filter(|one| one.name != name)
            .cloned()
            .collect();
        let file = free(&slug(name), &kind, &others);
        if let Err(e) = write_atomic(&self.dir.join(&file), &bytes) {
            return Reply::refusal(Code::Io, format!("sounds/{file}: {e}"));
        }
        let was = rows
            .iter()
            .find(|one| one.name == name)
            .map(|one| one.file.clone());
        let mut next = others;
        next.push(OwnSound {
            name: name.to_string(),
            file: file.clone(),
        });
        next.sort_by_key(|one| one.name.to_lowercase());
        if let Err(e) = self.keep(&next) {
            return e;
        }
        if let Some(was) = was.filter(|was| *was != file) {
            let _ = std::fs::remove_file(self.dir.join(was));
        }
        *rows = next;
        Reply::of(
            200,
            &OwnSound {
                name: name.to_string(),
                file,
            },
        )
    }

    /// The file and its row go.
    fn remove(&self, body: &[u8]) -> Reply {
        let SoundName { name } = match answers::ask(body) {
            Ok(body) => body,
            Err(refusal) => return refusal,
        };
        let mut rows = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(gone) = rows.iter().find(|one| one.name == name).cloned() else {
            return Reply::refusal(Code::Sound, format!("no sound {name}"));
        };
        let next: Vec<OwnSound> = rows
            .iter()
            .filter(|one| one.name != name)
            .cloned()
            .collect();
        if let Err(e) = self.keep(&next) {
            return e;
        }
        let _ = std::fs::remove_file(self.dir.join(&gone.file));
        *rows = next;
        Reply::of(200, &Unsounded { name })
    }

    fn keep(&self, rows: &[OwnSound]) -> Result<(), Reply> {
        let bytes = serde_json::to_vec(rows).expect("rows print");
        write_atomic(&self.dir.join(INDEX), &bytes)
            .map_err(|e| Reply::refusal(Code::Io, format!("sounds/{INDEX}: {e}")))
    }
}

fn index(dir: &Path) -> Vec<OwnSound> {
    let path = dir.join(INDEX);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            log::warn!("sounds: {} is not a list ({e}); none held", path.display());
            Vec::new()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            log::warn!("sounds: {} unreadable ({e}); none held", path.display());
            Vec::new()
        }
    }
}

fn mime(kind: &str) -> Option<&'static str> {
    match kind {
        "wav" => Some("audio/wav"),
        "mp3" => Some("audio/mpeg"),
        "ogg" => Some("audio/ogg"),
        _ => None,
    }
}

/// `Desk bell!` is `desk-bell`: lowercase letters and digits, runs of the rest one `-`.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "sound".into()
    } else {
        slug.into()
    }
}

/// `<slug>.<kind>`, or `<slug>-2.<kind>` and on, past every file `others` hold.
fn free(slug: &str, kind: &str, others: &[OwnSound]) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                format!("{slug}.{kind}")
            } else {
                format!("{slug}-{n}.{kind}")
            }
        })
        .find(|file| others.iter().all(|one| one.file != *file))
        .expect("a free name")
}

/// `GET /app/sounds/<file>`, tokenless: a file the index under `state` names,
/// else 404. Read off disk at each ask, so it is always the index's.
#[must_use]
pub fn serve(state: &Path, file: &str) -> Reply {
    let file = file.split(['?', '#']).next().unwrap_or_default();
    let file = taji_trading::unescape(file);
    let dir = state.join(DIR);
    let Some(own) = index(&dir).into_iter().find(|one| one.file == file) else {
        return super::no_route();
    };
    let kind = Path::new(&own.file)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(mime);
    match (kind, std::fs::read(dir.join(&own.file))) {
        (Some(content_type), Ok(body)) => Reply {
            status: 200,
            content_type,
            body,
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        },
        _ => super::no_route(),
    }
}

/// `None` is "not this route".
#[must_use]
pub fn intercept(request: &Request, sounds: &Sounds, changes: &Stamper) -> Option<Reply> {
    let reply = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/read/ui/sounds") => return Some(sounds.read()),
        ("GET", "/describe/ui/sounds") => {
            return Some(Reply::json(
                200,
                &json!({ "line": "the user's own sounds, which a sound cue may name" }),
            ));
        }
        ("POST", "/verb/ui/sounds/add") => sounds.add(&request.body),
        ("POST", "/verb/ui/sounds/remove") => sounds.remove(&request.body),
        _ => return None,
    };
    if reply.status == 200 {
        let _ = changes.send(ModelEvent::Changed {
            path: "ui/sounds".into(),
        });
    }
    Some(reply)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::wire::ws::Stamped;

    fn post(path: &str, body: Value) -> Request {
        Request {
            method: "POST".into(),
            path: path.into(),
            body: body.to_string().into_bytes(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    fn get(path: &str) -> Request {
        Request {
            method: "GET".into(),
            path: path.into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("json")
    }

    fn add(name: &str, file: &str, bytes: &[u8]) -> Request {
        post(
            "/verb/ui/sounds/add",
            json!({ "name": name, "file": file, "base64": base64::engine::general_purpose::STANDARD.encode(bytes) }),
        )
    }

    /// Added, listed, served at `/app/sounds/<file>`, kept across a relaunch,
    /// replaced under the same name, then removed, file and all; each move framed.
    #[test]
    fn an_own_sound_is_added_served_kept_replaced_and_removed() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let changes = Stamper::booted();
        let mut heard = changes.subscribe();
        let sounds = Sounds::load(dir.path());
        let reply = intercept(&add("Desk bell", "bell.WAV", b"RIFF1"), &sounds, &changes).unwrap();
        assert_eq!(reply.status, 200, "{}", body(&reply));
        assert_eq!(
            body(&reply),
            json!({ "name": "Desk bell", "file": "desk-bell.wav" })
        );
        assert!(
            matches!(heard.try_recv(), Ok(Stamped(_, ModelEvent::Changed { path })) if path == "ui/sounds")
        );

        let again = Sounds::load(dir.path());
        let listed = intercept(&get("/read/ui/sounds"), &again, &changes).unwrap();
        assert_eq!(
            body(&listed),
            json!([{ "name": "Desk bell", "file": "desk-bell.wav" }])
        );
        let served = serve(dir.path(), "desk-bell.wav");
        assert_eq!(
            (served.status, served.content_type, served.body.as_slice()),
            (200, "audio/wav", &b"RIFF1"[..])
        );
        assert_eq!(
            serve(dir.path(), "../sounds.json").status,
            404,
            "only a file the index names"
        );

        intercept(&add("Desk bell", "bell.mp3", b"ID3"), &again, &changes).unwrap();
        assert_eq!(
            body(&intercept(&get("/read/ui/sounds"), &again, &changes).unwrap()),
            json!([{ "name": "Desk bell", "file": "desk-bell.mp3" }])
        );
        assert!(
            !dir.path().join("sounds/desk-bell.wav").exists(),
            "the replaced file goes"
        );

        let removed = intercept(
            &post("/verb/ui/sounds/remove", json!({ "name": "Desk bell" })),
            &again,
            &changes,
        )
        .unwrap();
        assert_eq!(removed.status, 200);
        assert!(!dir.path().join("sounds/desk-bell.mp3").exists());
        assert_eq!(serve(dir.path(), "desk-bell.mp3").status, 404);
        assert_eq!(
            body(&intercept(&get("/read/ui/sounds"), &again, &changes).unwrap()),
            json!([])
        );
    }

    #[test]
    fn a_sound_too_big_of_another_kind_or_unnamed_is_refused_and_two_names_never_share_a_file() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let changes = Stamper::booted();
        let sounds = Sounds::load(dir.path());
        let status = |request: Request| intercept(&request, &sounds, &changes).unwrap().status;
        assert_eq!(status(add("Big", "big.wav", &vec![0; MAX_BYTES + 1])), 413);
        assert_eq!(status(add("Song", "song.flac", b"x")), 400);
        assert_eq!(status(add(" ", "x.wav", b"x")), 400);
        assert_eq!(
            status(post("/verb/ui/sounds/remove", json!({ "name": "Nope" }))),
            404
        );
        assert_eq!(status(add("Ding!", "a.wav", b"1")), 200);
        assert_eq!(status(add("ding", "b.wav", b"2")), 200);
        let mut files: Vec<String> = sounds
            .rows
            .lock()
            .unwrap()
            .iter()
            .map(|one| one.file.clone())
            .collect();
        files.sort();
        assert_eq!(files, ["ding-2.wav", "ding.wav"]);
        assert!(
            dir.path().join("sounds").read_dir().unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
    }
}
