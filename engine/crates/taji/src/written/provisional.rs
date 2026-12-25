//! A pane the agent drafts in one call (I2): `POST /verb/plugins/<id>/provisional`
//! takes `ui/plugin.tsx` and what it reads, implies its manifest (one
//! `[[ui.panes]]` `<id>.pane`, `[grants] reads`, `package.json` for its
//! packages), lays it in `<state dir>/plugins/<id>/check-<random>/` and
//! bundles it ([`pane::transformed`]) with no checker; with packages, their
//! lock resolved and laid first. It is seated with no record: nothing in
//! `plugins.json`, no version. Its directory is the kernel's scratch, so a
//! boot removes what a crash left. It floats until one of two ends:
//! `plugins/<id>/dismiss`, or the last answer showing it ending however it does
//! (`App::answers_ended`), unseats it and removes its directory, and a write
//! of `<id>` (what `layout/keep` on its answer sends) checks its files in
//! full, stores `@1`, and seats it in the provisional's place, which is then
//! removed, whether or not that seat started.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use taji_host::registry::Runs;
use taji_host::supervise::Log;
use taji_plugin::Manifest;

use super::{
    Declared, File, Files, Halt, MANIFEST, Report, ReportDiagnostic, ReportState, Scratch, beside,
    busy, packages, pane,
};
use crate::install::{Host, Installed};
use crate::plugin::{Origin, PluginSource, PluginWrittenRow, Registry};
use crate::wire::{Code, Reply};

/// The word of the one pane a provisional plugin declares: its kind is `<id>.pane`.
const PANE: &str = "pane";

/// `POST /verb/plugins/<id>/provisional`'s body: a pane's TSX and what its manifest implies.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TsxPane {
    /// `ui/plugin.tsx`, its default export `definePlugin(...)`.
    pub tsx: String,
    /// `ui/pane.css`; absent, none.
    #[serde(default)]
    pub css: Option<String>,
    /// The pane's label and the plugin's name; absent, `<id>`.
    #[serde(default)]
    pub title: Option<String>,
    /// The products it reads, `[grants] reads`; absent, none.
    #[serde(default)]
    pub reads: Vec<String>,
    /// `[ui] trades`: it may stage orders in the ticket and ask to place them; absent, `false`.
    #[serde(default)]
    pub trades: bool,
    /// `package.json`'s `dependencies`, name to range; absent, none, and the bundle lays no package.
    #[serde(default)]
    pub packages: BTreeMap<String, String>,
    /// The Desk whose answer it opens as, floating, `add_pane {provisional}`; absent, none opens.
    #[serde(default)]
    pub desk: Option<String>,
}

impl TsxPane {
    /// The files a write of `id` would send for it, its manifest's `version` as given.
    fn files(&self, id: &str, version: &str) -> Vec<File> {
        let quoted = |s: &str| serde_json::to_string(s).expect("a string serializes");
        let title = self.title.as_deref().unwrap_or(id);
        let reads: Vec<String> = self.reads.iter().map(|r| quoted(r)).collect();
        let trades = if self.trades {
            "[ui]\ntrades = true\n\n"
        } else {
            ""
        };
        let manifest = format!(
            "id = {}\nname = {}\nversion = {}\ntaji = {}\n\n[grants]\nreads = [{}]\n\n{trades}[[ui.panes]]\nkind = {}\nlabel = {}\n",
            quoted(id),
            quoted(title),
            quoted(version),
            quoted(&range()),
            reads.join(", "),
            quoted(&format!("{id}.{PANE}")),
            quoted(title),
        );
        let mut files = vec![
            File {
                path: MANIFEST.into(),
                text: manifest,
            },
            File {
                path: "ui/plugin.tsx".into(),
                text: self.tsx.clone(),
            },
        ];
        if let Some(css) = &self.css {
            files.push(File {
                path: format!("ui/{}", pane::SHEET),
                text: css.clone(),
            });
        }
        if !self.packages.is_empty() {
            files.push(File {
                path: "package.json".into(),
                text: json!({ "dependencies": self.packages }).to_string(),
            });
        }
        files
    }
}

/// The `taji` range of this kernel's API, its minor's: `>=0.4, <0.5`.
fn range() -> String {
    let mut parts = taji_plugin::API
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    format!(">={major}.{minor}, <{major}.{}", minor + 1)
}

/// `POST /verb/plugins/<id>/provisional`'s answer.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ProvisionalPane {
    /// Its pane's kind, `<id>.pane`, which `add_pane {provisional: true}` opens.
    pub kind: String,
    /// `packages` where it declares any, then `pane`.
    pub report: Report,
    /// The answer it opened as on `desk`; `[]` with no `desk`.
    pub pane_ids: Vec<u32>,
}

/// The version a draft of `id` takes: `0.1.0`, or one past the draft it
/// replaces, which is what moves the plugin's row and so has the window seat
/// the new bundle in the frame already open.
fn version(registry: &Registry, id: &str) -> String {
    let last = (registry.draft(id))
        .and_then(|_| registry.ui(id))
        .and_then(|(_, m)| m.version.rsplit('.').next()?.parse::<u32>().ok());
    format!("0.1.{}", last.map_or(0, |n| n + 1))
}

/// Whether the pane kind `word` was a draft's of an earlier run: a `<id>.pane`
/// whose `<id>` no plugin of this one has.
#[must_use]
pub fn lost(registry: &Registry, installed: &Installed, word: &str) -> bool {
    word.split_once('.').is_some_and(|(id, pane)| {
        let listed = || crate::install::listing(registry, installed);
        pane == PANE && !listed().0.iter().any(|row| row.id == id)
    })
}

/// Whether any provisional plugin floats in `registry`.
#[must_use]
pub fn floats(registry: &Registry) -> bool {
    (registry.manifests().iter()).any(|m| registry.draft(&m.id).is_some())
}

/// The files of `id`'s provisional plugin as a write sends them.
#[must_use]
pub fn files(registry: &Registry, id: &str) -> Option<Vec<File>> {
    let files = Files::read(&registry.draft(id)?).ok()?;
    Some(
        (files.0.into_iter())
            .map(|(path, text)| File { path, text })
            .collect(),
    )
}

/// `m`'s pane in `dir` bundled and kept in its `.pane/` (module doc).
/// Blocking.
///
/// # Errors
/// [`Halt`] where a registry was not reached or Bun or a lay failed.
fn built(host: &Host, m: &Manifest, dir: &Path, laid: bool) -> Result<Report, Halt> {
    let mut report = Report {
        lines: Vec::new(),
        diagnostics: Vec::new(),
    };
    let work = beside(dir, "work").map_err(Halt::Checker)?;
    let runs = Runs::new(
        Arc::new(Log::new(work.path().join("log"))),
        host.state.join("plugins").join(&m.id).join("run"),
    );
    let mut own = None;
    if laid {
        let Some(envs) = packages(host, m, dir, None, work.path(), &runs, &mut report)? else {
            return Ok(report);
        };
        own = (envs.into_iter())
            .find(|e| matches!(e.declared, Declared::Npm(_)))
            .and_then(|e| e.own);
    }
    let (bundle, errors) = pane::transformed(dir, own.as_deref(), &(host.gate)(false), &runs)
        .map_err(Halt::Checker)?;
    match (&bundle, errors.first()) {
        (Some(bundle), None) => {
            pane::keep(dir, bundle).map_err(Halt::Checker)?;
            report.said("pane", ReportState::Ok, "");
        }
        (_, d) => {
            let line = d.map_or_else(String::new, |d| {
                format!(
                    "{}:{}:{} {}: {}",
                    d.file, d.line, d.column, d.rule, d.message
                )
            });
            report.said("pane", ReportState::Fail, line);
        }
    }
    report.diagnostics = (errors.into_iter())
        .map(|d| ReportDiagnostic {
            file: d.file,
            line: d.line,
            column: d.column,
            rule: d.rule,
            message: d.message,
        })
        .collect();
    Ok(report)
}

impl Installed {
    /// `POST /verb/plugins/<id>/provisional` (module doc): seated in place of
    /// `id`'s provisional plugin, where one floats, which is then removed.
    ///
    /// # Errors
    /// 400 `bad_args` ([`Files::parse`]); 409 `manifest` for what [`super::admit`]
    /// refuses, an installed plugin's id or a written one's; 409 `busy`; 422
    /// `check {fix, report}` where the bundle failed, nothing left; 503
    /// `network`; 500 `checker`; 409 `claim` where the registry refused its seat.
    pub async fn provisional(&self, id: &str, ask: TsxPane) -> Result<ProvisionalPane, Reply> {
        let laid = !ask.packages.is_empty();
        let Some(_busy) = self.try_busy(id) else {
            return Err(busy(id));
        };
        let (files, m) = self.parsed(id, ask.files(id, &version(&self.registry, id)))?;
        self.writable(id)?;
        if self.written(id).is_some() {
            return Err(Reply::refusal(
                Code::Manifest,
                format!(
                    "`id` `{id}` is a written plugin's: write on its head, or draft under an id of its own"
                ),
            ));
        }
        let scratch = self.scratch(id, &files)?;
        let (host, at, held) = (self.host.clone(), scratch.path().to_path_buf(), m.clone());
        let report = tokio::task::spawn_blocking(move || built(&host, &held, &at, laid))
            .await
            .unwrap_or_else(|join| std::panic::resume_unwind(join.into_panic()))
            .map_err(Halt::reply)?;
        if let Some((why, fix)) = report.failed() {
            return Err(Reply::refusal_with(
                Code::Check,
                why,
                json!({ "fix": fix, "report": report }),
            ));
        }
        let kind = format!("{id}.{PANE}");
        let before = self.registry.draft(id);
        let made = self.made(scratch.path(), m, taji_host::Kind::Written { version: 0 })?;
        let row = Origin {
            source: PluginSource::Written,
            publisher: None,
            sandbox: None,
            written: Some(PluginWrittenRow {
                head: None,
                seated: None,
                follow: true,
                hosts: Vec::new(),
                added: Vec::new(),
                upstream: None,
            }),
        };
        (self.registry.seat(made.0, None, Some(scratch.path()), row))
            .map_err(|why| Reply::refusal(Code::Claim, why))?;
        scratch.keep();
        drop(before.map(|dir| Scratch(Some(dir))));
        Ok(ProvisionalPane {
            kind,
            report,
            pane_ids: Vec::new(),
        })
    }

    /// `POST /verb/plugins/<id>/dismiss`: `id`'s provisional plugin unseated
    /// and its directory removed, its home with it where nothing else is there.
    ///
    /// # Errors
    /// 404 `not_found` where none floats under `id`; 409 `busy` while a write
    /// checks it, which would store and seat what this removes.
    pub fn dismiss(&self, id: &str) -> Result<(), Reply> {
        let Some(_busy) = self.try_busy(id) else {
            return Err(busy(id));
        };
        let Some(at) = self.registry.draft(id) else {
            return Err(Reply::refusal(
                Code::NotFound,
                format!("no provisional plugin floats under `{id}`"),
            ));
        };
        self.registry.unseat(id);
        drop(Scratch(Some(at)));
        Ok(())
    }

    /// Where a write of `id` stored its version, the provisional plugin it
    /// replaces retired: unseated where the version did not take its seat, and removed.
    pub(super) fn retire(&self, at: Option<PathBuf>, id: &str) {
        let Some(at) = at else {
            return;
        };
        if self.registry.draft(id).is_some() {
            self.registry.unseat(id);
        }
        drop(Scratch(Some(at)));
    }
}

#[cfg(all(test, unix))]
pub(crate) mod heavy_tests {
    use super::TsxPane;
    use crate::install::lock;
    use crate::install::tests::Rig;
    use crate::plugin::Origin;
    use crate::wire::Reply;

    /// A pane drawing `body`, its entry's JSX.
    pub(crate) fn drafted(body: &str) -> TsxPane {
        TsxPane {
            tsx: format!(
                "import {{ definePlugin, type PaneProps }} from \"@taji/plugin\";\n\nfunction Board(_p: PaneProps) {{\n  return {body};\n}}\n\nexport default definePlugin({{ id: \"mine\", panes: [{{ kind: \"mine.pane\", label: \"Mine\", Body: Board }}] }});\n"
            ),
            css: Some("p { color: red; }\n".into()),
            title: Some("Mine".into()),
            reads: vec!["quotes".into()],
            trades: false,
            packages: Default::default(),
            desk: None,
        }
    }

    fn draft(rig: &Rig, ask: TsxPane) -> Result<super::ProvisionalPane, Reply> {
        rig.rt.block_on(rig.installed.provisional("mine", ask))
    }

    /// `<state>/plugins/mine/`'s entries but its runs' logs.
    fn left(rig: &Rig) -> Vec<String> {
        let home = rig.state().join("plugins/mine");
        let mut names: Vec<String> = (std::fs::read_dir(home).into_iter().flatten().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "run")
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_draft_floats_with_no_record_and_its_dismiss_leaves_nothing() {
        let rig = Rig::new();
        let refused = draft(&rig, drafted("<p>one</q>")).expect_err("it does not bundle");
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!(
            (refused.status, &body["error"]),
            (422, &"check".into()),
            "{body}"
        );
        assert_eq!(body["report"]["diagnostics"][0]["file"], "ui/plugin.tsx");
        assert!(rig.registry.ui("mine").is_none());
        assert!(!rig.state().join("plugins/mine").exists());

        let one = draft(&rig, drafted("<p>one</p>")).unwrap_or_else(|r| {
            panic!("{}", String::from_utf8_lossy(&r.body));
        });
        assert_eq!(one.kind, "mine.pane");
        assert!(one.pane_ids.is_empty());
        let (code, m) = rig.registry.ui("mine").expect("seated");
        assert!(rig.registry.pane_kind("mine.pane"));
        assert_eq!(m.grants.reads, ["quotes"]);
        assert!(!m.ui.as_ref().expect("its [ui]").trades);
        assert!(code.join(".pane/plugin.js").is_file());
        assert!(code.join(".pane/pane.css").is_file());
        assert!(lock(&rig.installed.records).get("mine").is_none());
        assert!(!rig.state().join("plugins.json").exists());

        let first = left(&rig);
        let trading = TsxPane {
            trades: true,
            ..drafted("<p>two</p>")
        };
        draft(&rig, trading).expect("drafted again");
        let again = left(&rig);
        assert_eq!(again.len(), 1, "{again:?}");
        assert_ne!(first, again, "a draft takes the last one's place");
        let (_, redrawn) = rig.registry.ui("mine").expect("seated");
        assert!(redrawn.ui.as_ref().expect("its [ui]").trades);
        assert_ne!(
            m.version, redrawn.version,
            "the row the window seats by moves"
        );

        let keeping = rig.installed.try_busy("mine").expect("free");
        let refused = rig.installed.dismiss("mine").unwrap_err();
        assert_eq!(refused.status, 409, "its keep is being checked");
        assert!(rig.registry.draft("mine").is_some());
        drop(keeping);
        rig.installed.dismiss("mine").expect("dismissed");
        assert!(rig.registry.ui("mine").is_none());
        assert!(!rig.state().join("plugins/mine").exists());
        assert_eq!(rig.installed.dismiss("mine").unwrap_err().status, 404);

        // A plugin of the user's own is no draft, whatever its directory is called.
        let own = tempfile::tempdir().expect("a plugins root");
        let at = own.path().join("check-prices");
        let (files, m) = (rig.installed)
            .parsed("mine", drafted("<p>one</p>").files("mine", "0.1.0"))
            .expect("parses");
        std::fs::create_dir_all(at.join("ui")).expect("its directory");
        for (path, text) in &files.0 {
            std::fs::write(at.join(path), text).expect("a file");
        }
        std::fs::write(at.join("ui/index.js"), "").expect("its bundle");
        let made = (rig.installed)
            .made(&at, m, taji_host::Kind::Written { version: 0 })
            .expect("made");
        (rig.registry
            .seat(made.0, None, Some(&at), Origin::default()))
        .expect("seated");
        assert!(rig.registry.ui("mine").is_some());
        assert!(!super::floats(&rig.registry));
        assert_eq!(rig.installed.dismiss("mine").unwrap_err().status, 404);
        assert!(at.join("ui/plugin.tsx").is_file());
    }

    /// Keep's write past its check: the draft's files, stored with its bundle
    /// as `@1` unchecked, are the head's, so the write lays no checker and
    /// seats them in the draft's place.
    #[test]
    fn a_kept_draft_is_seated_and_served_and_the_draft_is_gone() {
        let rig = Rig::new();
        draft(&rig, drafted("<p>one</p>")).expect("drafted");
        let floating = rig.registry.draft("mine").expect("the draft floats");
        let files = super::files(&rig.registry, "mine").expect("its files");
        let (parsed, m) = rig.installed.parsed("mine", files.clone()).expect("parses");
        (rig.installed.store("mine", &parsed, &m, "kept", None)).expect("stored");
        let bundle = rig.state().join("plugins/mine/1/.pane");
        std::fs::rename(floating.join(".pane"), bundle).expect("its bundle");
        assert!(rig.registry.draft("mine").is_some(), "the draft floats on");

        let written = (rig.rt)
            .block_on(rig.installed.write("mine", Some(1), files, "kept", None))
            .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
        assert_eq!((written.version, written.seated), (1, Some(1)));
        let (code, _) = rig.registry.ui("mine").expect("seated");
        assert_eq!(code, rig.state().join("plugins/mine/1"));
        assert!(rig.registry.pane_kind("mine.pane"), "its pane is served");
        assert!(rig.registry.draft("mine").is_none());
        assert!(!floating.exists(), "the draft's directory is removed");
        assert_eq!(left(&rig), ["1"]);

        let refused = draft(&rig, drafted("<p>two</p>")).expect_err("a written plugin's id");
        let body: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!(
            (refused.status, &body["error"]),
            (409, &"manifest".into()),
            "{body}"
        );
        let why = body["reason"].as_str().unwrap_or_default();
        assert!(why.contains("is a written plugin's"), "{body}");
        assert_eq!(left(&rig), ["1"], "nothing of the draft is left");
    }

    /// A version is stored though its seat then fails, so its draft, which no
    /// Keep could store again, ends; one seated all the same stays seated.
    #[test]
    fn a_draft_ends_once_its_version_is_stored_though_its_seat_fails() {
        const SERVES: &str = r#"
id = "mine"
name = "Mine"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.ts"]

[process.bun]

[[ui.panes]]
kind = "mine.pane"
label = "Mine"

[[sources]]
id = "mine"
reads = [{ class = "equity", product = "mine.level", span = "history" }]

[[products]]
name = "level"
description = "A level."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "level", type = "float" }]
"#;
        for (case, unrecorded, status) in [
            ("its process does not start", false, 502),
            ("its record is not written", true, 500),
        ] {
            let rig = Rig::new();
            draft(&rig, drafted("<p>one</p>")).expect("drafted");
            let floating = rig.registry.draft("mine").expect("the draft floats");
            let mut files = super::files(&rig.registry, "mine").expect("its files");
            if !unrecorded {
                let toml = files.iter_mut().find(|f| f.path == super::MANIFEST);
                toml.expect("its manifest").text = SERVES.into();
                files.push(super::File {
                    path: "main.ts".into(),
                    text: "throw new Error(\"no start\");\n".into(),
                });
            }
            let (parsed, m) = rig.installed.parsed("mine", files.clone()).expect("parses");
            (rig.installed.store("mine", &parsed, &m, "kept", None)).expect("stored");
            let bundle = rig.state().join("plugins/mine/1/.pane");
            std::fs::rename(floating.join(".pane"), bundle).expect("its bundle");
            if unrecorded {
                let record = rig.state().join("plugins.json");
                std::fs::remove_file(&record).expect("the record");
                std::fs::create_dir_all(record.join("in the way")).expect("a directory");
            }

            let write = rig.installed.write("mine", Some(1), files, "kept", None);
            let refused = rig.rt.block_on(write).expect_err(case);
            let said = String::from_utf8_lossy(&refused.body);
            assert_eq!(refused.status, status, "{case}: {said}");
            assert!(rig.registry.draft("mine").is_none(), "{case}: it floats on");
            assert!(!floating.exists(), "{case}: its directory is left");
            assert_eq!(rig.registry.ui("mine").is_some(), unrecorded, "{case}");
        }
    }

    /// Keep's write: the draft's files checked whole and stored `@1`, which
    /// takes the draft's seat; a write its check refuses leaves the draft.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_kept_draft_is_checked_whole_and_stored_as_its_first_version() {
        let rig = crate::written::pane::heavy_tests::rig();
        draft(&rig, drafted("<p>{1 + \"x\" * 2}</p>")).expect("a bundle checks no type");
        let files = super::files(&rig.registry, "mine").expect("its files");
        let write = rig.installed.write("mine", None, files, "kept", None);
        assert_eq!(rig.rt.block_on(write).unwrap_err().status, 422);
        assert!(rig.registry.draft("mine").is_some(), "the draft floats on");

        draft(&rig, drafted("<p>one</p>")).expect("drafted");
        let files = super::files(&rig.registry, "mine").expect("its files");
        let written = (rig.rt)
            .block_on(rig.installed.write("mine", None, files, "kept", None))
            .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
        assert_eq!((written.version, written.seated), (1, Some(1)));
        let (code, _) = rig.registry.ui("mine").expect("seated");
        assert_eq!(code, rig.state().join("plugins/mine/1"));
        assert_eq!(left(&rig), ["1"]);
        assert_eq!(rig.installed.dismiss("mine").unwrap_err().status, 404);
    }
}
