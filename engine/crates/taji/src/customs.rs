//! A Desk's agent-written indicators over the wire: `indicators/check`,
//! and `write` on the shared wasm lane, the boot load of every
//! version a Desk holds on disk, and a deleted Desk's release. The kernel and the wire tests' app call these
//! same functions, each bounded by the lane's fuel. The kernel runs `check`,
//! `write`'s [`passed`] and a recipe's [`checked`] off its turn, and [`store`],
//! `load` and `forget` on it. The lane caches the compile of exactly the
//! sources a Desk stores: a check's definition is a [`Scratch`], kept when its
//! source is stored, else dropped.

use crate::wire::Code;
use std::path::Path;

use serde_json::{Value, json};
use taji_indicators::manifest::Manifest;
use taji_indicators_host::Found;
use taji_indicators_host::customs::{Customs, Version};
use taji_script::{DefId, Diagnostic, Lane, Report};
use taji_types::DeskId;

use crate::desks_dir::{self, LoadedDesk};
use crate::wire::Reply;

/// A check's own definition on the shared lane, dropped with this unless
/// [`Self::keep`] makes it the lane's compile of the source a Desk stores.
#[derive(Debug)]
pub struct Scratch(Option<DefId>);

impl Scratch {
    /// The scratch definition on the shared lane.
    pub(crate) fn def(&self) -> DefId {
        self.0.expect("live scratch")
    }

    /// The lane's compile of `source` from now, so binding it calls no compiler.
    pub fn keep(mut self, source: &str) {
        if let Some(def) = self.0.take() {
            Lane::shared().keep(def, source);
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(def) = self.0.take() {
            Lane::shared().drop_def(def);
        }
    }
}

/// `source` compiled and checked at its manifest's defaults; defaults the
/// manifest itself refuses, or a `data.product` entry its product or words
/// refuse at them, are a diagnostic with no position. The definition is the
/// check's alone, so no release drops it mid-check.
pub(crate) fn checked(source: &str) -> Result<(Scratch, Manifest, Report), Vec<Diagnostic>> {
    let lane = Lane::shared();
    let compiled = lane.scratch(source)?;
    let scratch = Scratch(Some(compiled.def));
    let report = compiled
        .manifest
        .params(&Value::Null)
        .map_err(|e| format!("params: {e}"))
        .and_then(|params| {
            // Computed `data` that throws is the check's fault to report.
            let columns = if compiled.manifest.computed {
                lane.bound(compiled.def, &params)
                    .ok()
                    .map_or(Ok(Value::Null), |bound| {
                        crate::indicators::product_columns(&bound)
                    })
            } else {
                crate::indicators::product_columns(&compiled.manifest)
            };
            columns.map(|columns| lane.check(compiled.def, &params, &columns))
        });
    let report = report.map_err(|message| {
        vec![Diagnostic {
            line: 0,
            column: 0,
            message,
        }]
    })?;
    Ok((scratch, compiled.manifest, report))
}

/// Why `report` refuses a write, and how to fix it: its fault, else its first failed invariant.
pub(crate) fn failed(report: &Report) -> Option<(String, &'static str)> {
    if let Some(fault) = &report.fault {
        return Some((fault.clone(), "fix the script as the fault says"));
    }
    report.invariants.iter().find(|i| !i.ok).map(|i| {
        (
            format!(
                "invariant {}: {}",
                i.name,
                i.detail.as_deref().unwrap_or_default()
            ),
            i.fix,
        )
    })
}

fn compile_refusal(errors: Vec<Diagnostic>) -> Reply {
    Reply::refusal_with(
        Code::Compile,
        "the source does not compile",
        json!({ "errors": errors }),
    )
}

/// Why `name` cannot name a Desk's custom: it must be
/// [`desks_dir::is_indicator_name`]'s, one path segment
/// ([`desks_dir::valid_name`]) and no registered indicator's,
/// enabled or not, but one `desk` already holds as its own. A taken name is
/// refused naming who has it.
///
/// # Errors
/// The sentence `indicators/write` refuses it with.
pub(crate) fn named(
    host: &taji_indicators_host::IndicatorHost,
    desk: DeskId,
    name: &str,
) -> Result<(), String> {
    if !desks_dir::is_indicator_name(name) || !desks_dir::valid_name(name) {
        return Err("name is [a-z][a-z0-9_]*, 64 at most, and no Windows device name".into());
    }
    if let Ok(Found::Script(Some(_), _)) = host.resolve(Some(desk), name) {
        return Ok(());
    }
    let native = (host.defs()).find_map(|(def, plugin)| (def.name == name).then_some(plugin));
    let script = host.script(name).map(|(_, plugin)| plugin);
    match native.or(script.as_deref()) {
        None => Ok(()),
        Some("indicators") => Err(format!(
            "{name} is a built-in indicator's name: choose another"
        )),
        Some(plugin) => Err(format!(
            "{name} is an indicator of the plugin {plugin}: choose another"
        )),
    }
}

/// What `indicators/check` found; nothing is stored.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IndicatorChecked {
    /// Why the source does not compile; empty when it does.
    pub errors: Vec<Diagnostic>,
    /// The check's report; `null` when `errors` is not empty.
    pub report: Option<Report>,
}

/// A version of a Desk's indicator, stored or already held.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IndicatorWritten {
    /// `<name>@<N>`.
    pub definition: String,
    /// The check the source passed.
    pub report: Report,
}

/// `indicators/check`: what a write would answer, nothing stored.
#[must_use]
pub fn check(source: &str) -> IndicatorChecked {
    match checked(source) {
        Ok((_, _, report)) => IndicatorChecked {
            errors: Vec::new(),
            report: Some(report),
        },
        Err(errors) => IndicatorChecked {
            errors,
            report: None,
        },
    }
}

/// `indicators/write`'s compile and check, which store nothing: the
/// definition, the manifest and the report the source passed.
///
/// # Errors
/// 422 `compile` or `check`.
pub fn passed(source: &str) -> Result<(Scratch, Manifest, Report), Reply> {
    let (scratch, manifest, report) = checked(source).map_err(compile_refusal)?;
    if let Some((why, fix)) = failed(&report) {
        return Err(Reply::refusal_with(
            Code::Check,
            why,
            json!({ "fix": fix, "report": report }),
        ));
    }
    Ok((scratch, manifest, report))
}

/// `indicators/write` into the Desk at `dir`: [`passed`], then [`store`].
///
/// # Errors
/// As [`passed`] and [`store`].
pub fn write(
    customs: &Customs,
    desk: DeskId,
    dir: &Path,
    name: &str,
    source: &str,
    note: &str,
) -> Result<(IndicatorWritten, bool), Reply> {
    store(customs, desk, dir, name, source, note, passed(source)?)
}

/// A source that [`passed`] stored into the Desk at `dir` with its `note`,
/// unless it is the newest version's, and the newest seated: disk first, then
/// `customs`, so memory is never ahead of disk, then its definition kept. The
/// answer, and whether what the bare `name` resolves to changed.
///
/// # Errors
/// 400 `bad_ask` for a note past 1 KiB; 500 `io`.
pub fn store(
    customs: &Customs,
    desk: DeskId,
    dir: &Path,
    name: &str,
    source: &str,
    note: &str,
    (scratch, manifest, report): (Scratch, Manifest, Report),
) -> Result<(IndicatorWritten, bool), Reply> {
    if note.len() > crate::written::MAX_NOTE {
        return Err(Reply::refusal(Code::BadAsk, "note is past 1 KiB"));
    }
    let io = |e: std::io::Error| Reply::refusal(Code::Io, e);
    let at = dir.join(desks_dir::INDICATORS).join(name);
    let ran = customs.current(Some(desk), name).map(|v| v.n);
    let latest = customs.latest(Some(desk), name);
    let after = latest.as_ref().map_or(0, |v| v.n);
    let version = match latest.filter(|v| &*v.source == source) {
        Some(held) => held,
        None => {
            let n = desks_dir::write_version(&at, "rs", after, source, note).map_err(io)?;
            customs.insert(
                Some(desk),
                Version {
                    name: name.to_string(),
                    n,
                    source: source.into(),
                    manifest: Some(manifest),
                    held: None,
                },
            )
        }
    };
    desks_dir::seat(&at, None).map_err(io)?;
    customs.seat(Some(desk), name, None);
    scratch.keep(source);
    Ok((
        IndicatorWritten {
            definition: version.definition(),
            report,
        },
        ran != Some(version.n),
    ))
}

/// `name`'s version `n` seated on the Desk at `dir`, so a bare `name` runs it:
/// the pointer on disk, then in `customs`; the head clears the pointer, and the
/// version already running changes nothing. The versions as then read.
///
/// # Errors
/// 404 `not_found` for a name holding no version, 404 `version` for an `n` it
/// does not hold, 422 `compile` for a version held uncompiled, 500 `io`.
pub fn seat(
    customs: &Customs,
    desk: DeskId,
    dir: &Path,
    name: &str,
    n: u32,
) -> Result<crate::wire::DeskVersions, Reply> {
    let none = || {
        Reply::refusal(
            Code::NotFound,
            format!("this desk holds no indicator {name}"),
        )
    };
    if !desks_dir::is_indicator_name(name) {
        return Err(none());
    }
    let at = dir.join(desks_dir::INDICATORS).join(name);
    let before = versions(customs, desk, dir, name);
    if before.versions.is_empty() {
        return Err(none());
    }
    if before.seated == Some(n) {
        return Ok(before);
    }
    let version = (before.versions.iter().any(|k| k.version == n))
        .then(|| customs.resolve(Some(desk), &format!("{name}@{n}")))
        .flatten()
        .ok_or_else(|| crate::written::no_version(name, n))?;
    if version.manifest.is_none() {
        let why = (version.held.clone())
            .unwrap_or_else(|| format!("@{n} did not compile; write it again"));
        return Err(Reply::refusal(Code::Compile, why));
    }
    let pointer = (before.head != Some(n)).then_some(n);
    desks_dir::seat(&at, pointer).map_err(|e| Reply::refusal(Code::Io, e))?;
    customs.seat(Some(desk), name, pointer);
    Ok(versions(customs, desk, dir, name))
}

/// `name`'s versions on the Desk at `dir` ([`desks_dir::versions`]), each
/// `runs` where `customs` holds it compiled.
#[must_use]
pub fn versions(
    customs: &Customs,
    desk: DeskId,
    dir: &Path,
    name: &str,
) -> crate::wire::DeskVersions {
    let mut held = desks_dir::versions(
        &dir.join(desks_dir::INDICATORS).join(name),
        desks_dir::INDICATOR_FILES,
    );
    for k in &mut held.versions {
        k.runs = (customs.resolve(Some(desk), &format!("{name}@{}", k.version)))
            .is_some_and(|v| v.manifest.is_some());
    }
    held
}

/// A deleted `desk`'s versions out of `customs`, and off the lane each
/// definition no other Desk holds.
pub fn forget(customs: &Customs, desk: DeskId) {
    for version in customs.remove(Some(desk)) {
        if !customs.holds(&version.source) {
            Lane::shared().release(&version.source);
        }
    }
}

/// `stored`'s manifest, `None` once it no longer compiles, which the log says
/// with the compiler's first line: its version is still held, so each use
/// faults `compile` there.
fn held(stored: &desks_dir::Stored, desk: &Path) -> Option<Manifest> {
    match Lane::shared().compile(&stored.source) {
        Ok(compiled) => Some(compiled.manifest),
        Err(errors) => {
            let first = errors.first().map_or_else(String::new, |d| {
                let message = d.message.lines().next().unwrap_or_default();
                format!("{}:{} {message}", d.line, d.column)
            });
            log::warn!(
                "desks: {}: {}@{} no longer compiles: {first}",
                desk.display(),
                stored.name,
                stored.n
            );
            None
        }
    }
}

/// `<state>/indicators/cache/` as the process's cache of compiled indicators (M7i decision 17), its native
/// code sealed by the open vault, and the package's `indicators/`, the bundled plugins' modules `stage.sh`
/// compiled, read after it: set at boot before anything compiles.
pub fn cache(state: &Path) {
    let seal = |bytes: &[u8]| seal(crate::entitlements::vault::session().as_deref()?, bytes);
    let packaged = crate::paths::packaged("indicators").filter(|dir| dir.is_dir());
    taji_script::set_cache(
        state.join("indicators").join("cache"),
        packaged,
        Box::new(seal),
    );
}

/// `vault`'s MAC of a cache file's name and bytes; `None` where it is locked.
fn seal(vault: &taji_secrets::UnlockedVault, bytes: &[u8]) -> Option<[u8; 32]> {
    let mac = vault.mac("taji-script cache", bytes).ok()?;
    crate::install::unhex(&mac)?.try_into().ok()
}

/// Why `what`, an AssemblyScript script, never compiles.
#[must_use]
pub fn assemblyscript(what: &str) -> String {
    format!(
        "{what} is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)"
    )
}

/// Every version each Desk holds on disk into `customs`, which a restored
/// binding resolves against, each name at its seated version; the lane starts
/// only for a Desk holding a Rust one. An AssemblyScript version is held
/// uncompiled, faulting where bound.
pub fn load(customs: &Customs, desks: &[LoadedDesk]) {
    for (path, meta, ..) in desks {
        let stored = desks_dir::indicators(path);
        let mut names: Vec<String> = stored.iter().map(|s| s.name.clone()).collect();
        names.dedup();
        for stored in stored {
            let (manifest, why) = if stored.rust {
                (held(&stored, path), None)
            } else {
                let what = format!("{}@{}", stored.name, stored.n);
                (None, Some(assemblyscript(&what)))
            };
            customs.insert(
                Some(meta.id),
                Version {
                    manifest,
                    held: why,
                    name: stored.name,
                    n: stored.n,
                    source: stored.source.into(),
                },
            );
        }
        for name in names {
            let at = path.join(desks_dir::INDICATORS).join(&name);
            customs.seat(Some(meta.id), &name, desks_dir::seated(&at));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RSI: &str = include_str!("../../taji-script/examples/rsi.rs");

    /// The cache's seal is the vault's MAC under its own label, as bytes.
    #[test]
    fn the_cache_seal_is_the_vaults_mac() {
        let dir = tempfile::tempdir().unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"pass")))
            .unwrap();
        let mac = vault.mac("taji-script cache", b"a.wasm").unwrap();
        let sealed = seal(&vault, b"a.wasm").unwrap();
        assert_eq!(crate::install::hex(&sealed), mac);
        assert_ne!(seal(&vault, b"b.wasm"), Some(sealed));
    }

    /// A manifest with nothing in it, standing in for one a compile gave.
    pub(crate) fn manifest() -> Manifest {
        serde_json::from_value(json!({"name": "M", "pane": "own", "inputs": [], "plots": []}))
            .expect("a manifest")
    }

    /// What [`passed`] answers, no compile run: [`store`] keeps no definition.
    fn passed_as() -> (Scratch, Manifest, Report) {
        let report = Report {
            bars: 0,
            ms: 0.0,
            plots: Vec::new(),
            logs: Vec::new(),
            invariants: Vec::new(),
            fault: None,
            drawings: taji_script::Drawn::default(),
        };
        (Scratch(None), manifest(), report)
    }

    /// `source` stored as the next version of `pulse`: its definition, and
    /// whether what `pulse` resolves to changed.
    fn store_as(customs: &Customs, desk: DeskId, dir: &Path, source: &str) -> (String, bool) {
        let (written, changed) =
            store(customs, desk, dir, "pulse", source, "", passed_as()).expect("stored");
        (written.definition, changed)
    }

    fn running(customs: &Customs, desk: DeskId) -> Option<u32> {
        customs.resolve(Some(desk), "pulse").map(|v| v.n)
    }

    /// A Desk may write again the custom it already holds, though a built-in
    /// of that name came since; no other Desk may take the name.
    #[test]
    fn a_desk_writes_its_own_again_under_a_registered_name() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let desk = DeskId::new();
        host.customs.insert(
            Some(desk),
            Version {
                name: "ema".into(),
                n: 1,
                source: "".into(),
                manifest: Some(manifest()),
                held: None,
            },
        );
        assert_eq!(named(&host, desk, "ema"), Ok(()));
        assert_eq!(named(&host, desk, "pulse"), Ok(()));
        let taken = |name| {
            Err(format!(
                "{name} is a built-in indicator's name: choose another"
            ))
        };
        assert_eq!(named(&host, desk, "rsi"), taken("rsi"));
        assert_eq!(named(&host, DeskId::new(), "ema"), taken("ema"));
        for name in ["Pulse", "2x", "a-b", "con"] {
            assert_eq!(
                named(&host, desk, name),
                Err("name is [a-z][a-z0-9_]*, 64 at most, and no Windows device name".into()),
                "{name}"
            );
        }
    }

    /// A name a plugin's script has is refused naming the plugin, switched off
    /// or not.
    #[test]
    fn a_plugins_indicator_name_is_refused_naming_the_plugin() {
        let script = Version {
            name: "hello_rsi".into(),
            n: 1,
            source: "".into(),
            manifest: Some(manifest()),
            held: None,
        };
        for enabled in [Ok(()), Err("disabled".to_string())] {
            let owner = taji_indicators_host::Owner {
                plugin: "hello".into(),
                version: "0.1.0".into(),
                enabled: std::sync::Arc::new(move || enabled.clone()),
            };
            let host = taji_indicators_host::IndicatorHost::new(
                Vec::new(),
                vec![(script.clone(), owner)],
                Vec::new(),
            );
            assert_eq!(
                named(&host, DeskId::new(), "hello_rsi"),
                Err("hello_rsi is an indicator of the plugin hello: choose another".into())
            );
        }
    }

    #[test]
    fn a_seated_custom_survives_a_boot() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        let path = desks_dir::create(dir.path(), &desk).expect("a desk");
        let at = path.join(desks_dir::INDICATORS).join("pulse");
        for text in ["one", "two"] {
            desks_dir::write_version(&at, "ts", 0, text, "").unwrap();
        }
        desks_dir::seat(&at, Some(1)).unwrap();
        let customs = Customs::default();
        load(&customs, &desks_dir::load(dir.path()));
        assert_eq!(running(&customs, desk.id), Some(1));
        assert_eq!(customs.latest(Some(desk.id), "pulse").map(|v| v.n), Some(2));
    }

    #[test]
    fn a_write_after_a_seat_runs_the_new_head() {
        let (dir, customs, desk) = (
            tempfile::tempdir().unwrap(),
            Customs::default(),
            DeskId::new(),
        );
        let at = dir.path().join(desks_dir::INDICATORS).join("pulse");
        assert_eq!(
            store_as(&customs, desk, dir.path(), "one"),
            ("pulse@1".into(), true)
        );
        assert_eq!(
            store_as(&customs, desk, dir.path(), "two"),
            ("pulse@2".into(), true)
        );
        let seated = seat(&customs, desk, dir.path(), "pulse", 1).expect("seated");
        assert_eq!((seated.head, seated.seated), (Some(2), Some(1)));
        assert_eq!(running(&customs, desk), Some(1));

        assert_eq!(
            store_as(&customs, desk, dir.path(), "three"),
            ("pulse@3".into(), true)
        );
        assert_eq!(running(&customs, desk), Some(3));
        assert_eq!(desks_dir::seated(&at), None);
        assert_eq!(
            desks_dir::versions(&at, desks_dir::INDICATOR_FILES).seated,
            Some(3)
        );
    }

    #[test]
    fn a_write_identical_to_the_head_clears_the_seat() {
        let (dir, customs, desk) = (
            tempfile::tempdir().unwrap(),
            Customs::default(),
            DeskId::new(),
        );
        let at = dir.path().join(desks_dir::INDICATORS).join("pulse");
        store_as(&customs, desk, dir.path(), "one");
        store_as(&customs, desk, dir.path(), "two");
        assert_eq!(
            store_as(&customs, desk, dir.path(), "two"),
            ("pulse@2".into(), false)
        );
        seat(&customs, desk, dir.path(), "pulse", 1).expect("seated");

        assert_eq!(
            store_as(&customs, desk, dir.path(), "two"),
            ("pulse@2".into(), true)
        );
        assert_eq!(running(&customs, desk), Some(2));
        assert_eq!(desks_dir::seated(&at), None);
        assert_eq!(
            desks_dir::kept(&at, desks_dir::INDICATOR_FILES).len(),
            2,
            "nothing stored"
        );
    }

    #[test]
    fn a_note_is_stored_beside_its_version_and_refused_past_1_kib() {
        let (dir, customs, desk) = (
            tempfile::tempdir().unwrap(),
            Customs::default(),
            DeskId::new(),
        );
        store(
            &customs,
            desk,
            dir.path(),
            "pulse",
            "one",
            "the first",
            passed_as(),
        )
        .unwrap();
        let at = dir.path().join(desks_dir::INDICATORS).join("pulse");
        assert_eq!(
            desks_dir::kept(&at, desks_dir::INDICATOR_FILES)[0].note,
            "the first"
        );
        let long = "x".repeat(crate::written::MAX_NOTE + 1);
        let Err(refused) = store(
            &customs,
            desk,
            dir.path(),
            "pulse",
            "two",
            &long,
            passed_as(),
        ) else {
            panic!("a note past 1 KiB is stored");
        };
        assert_eq!(refused.status, 400);
        assert_eq!(desks_dir::kept(&at, desks_dir::INDICATOR_FILES).len(), 1);
    }

    #[test]
    fn a_seat_refuses_what_it_cannot_run() {
        let (dir, customs, desk) = (
            tempfile::tempdir().unwrap(),
            Customs::default(),
            DeskId::new(),
        );
        let code = |r: Result<crate::wire::DeskVersions, Reply>| {
            let r = r.expect_err("refused");
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            (
                r.status,
                body["error"].as_str().unwrap_or_default().to_owned(),
            )
        };
        assert_eq!(
            code(seat(&customs, desk, dir.path(), "pulse", 1)),
            (404, "not_found".into())
        );
        store_as(&customs, desk, dir.path(), "one");
        store_as(&customs, desk, dir.path(), "two");
        assert_eq!(
            code(seat(&customs, desk, dir.path(), "pulse", 3)),
            (404, "version".into())
        );

        let at = dir.path().join(desks_dir::INDICATORS).join("pulse");
        customs.insert(
            Some(desk),
            Version {
                name: "pulse".into(),
                n: desks_dir::write_version(&at, "ts", 0, "old", "").unwrap(),
                source: "old".into(),
                manifest: None,
                held: Some("pulse@3 is AssemblyScript".into()),
            },
        );
        store_as(&customs, desk, dir.path(), "four");
        let refused = seat(&customs, desk, dir.path(), "pulse", 3).expect_err("refused");
        assert_eq!(refused.reason(), "pulse@3 is AssemblyScript");
        assert_eq!(
            code(seat(&customs, desk, dir.path(), "pulse", 3)),
            (422, "compile".into())
        );
        customs.insert(
            Some(desk),
            Version {
                name: "pulse".into(),
                n: desks_dir::write_version(&at, "rs", 0, "broken", "").unwrap(),
                source: "broken".into(),
                manifest: None,
                held: None,
            },
        );
        store_as(&customs, desk, dir.path(), "six");
        let refused = seat(&customs, desk, dir.path(), "pulse", 5).expect_err("refused");
        assert_eq!(refused.reason(), "@5 did not compile; write it again");
        assert_eq!(running(&customs, desk), Some(6));
        assert_eq!(desks_dir::seated(&at), None);

        let same = seat(&customs, desk, dir.path(), "pulse", 6).expect("the head runs already");
        assert_eq!((same.head, same.seated), (Some(6), Some(6)));
        seat(&customs, desk, dir.path(), "pulse", 2).expect("seated");
        let back = seat(&customs, desk, dir.path(), "pulse", 6).expect("the head seated");
        assert_eq!(back.seated, Some(6));
        assert_eq!(
            desks_dir::seated(&at),
            None,
            "seating the head clears the pointer"
        );
        assert_eq!(running(&customs, desk), Some(6));
    }

    #[test]
    fn a_version_held_uncompiled_lists_as_not_running() {
        let (dir, customs, desk) = (
            tempfile::tempdir().unwrap(),
            Customs::default(),
            DeskId::new(),
        );
        store_as(&customs, desk, dir.path(), "one");
        let at = dir.path().join(desks_dir::INDICATORS).join("pulse");
        customs.insert(
            Some(desk),
            Version {
                name: "pulse".into(),
                n: desks_dir::write_version(&at, "rs", 0, "broken", "").unwrap(),
                source: "broken".into(),
                manifest: None,
                held: None,
            },
        );
        let runs = |held: crate::wire::DeskVersions| -> Vec<(u32, bool)> {
            held.versions.iter().map(|k| (k.version, k.runs)).collect()
        };
        assert_eq!(
            runs(versions(&customs, desk, dir.path(), "pulse")),
            [(1, true), (2, false)]
        );
        assert_eq!(
            runs(seat(&customs, desk, dir.path(), "pulse", 1).expect("seated")),
            [(1, true), (2, false)]
        );
    }

    #[test]
    fn heavy_a_deleted_desks_definitions_leave_the_lane_unless_another_desk_holds_them() {
        let (lane, customs) = (Lane::shared(), Customs::default());
        let (gone, kept) = (DeskId::new(), DeskId::new());
        let own = format!("{RSI}// only the deleted desk's\n");
        let shared = format!("{RSI}// both desks'\n");
        let mut defs = Vec::new();
        for (desk, name, source) in [
            (gone, "own", &own),
            (gone, "a", &shared),
            (kept, "b", &shared),
        ] {
            let compiled = lane.compile(source).unwrap();
            defs.push(compiled.def);
            customs.insert(
                Some(desk),
                Version {
                    name: name.into(),
                    n: 1,
                    source: source.as_str().into(),
                    manifest: Some(compiled.manifest),
                    held: None,
                },
            );
        }
        forget(&customs, gone);
        assert_ne!(lane.compile(&own).unwrap().def, defs[0]);
        assert_eq!(lane.compile(&shared).unwrap().def, defs[1]);
        assert!(customs.current_all(Some(gone)).is_empty());
    }

    /// `source` stored as a Desk's `broken@1` in `file` (`1.rs` or `1.ts`),
    /// loaded and held as stored, its catalog row offering nothing to add, and its
    /// binding's fault over an input it may have declared.
    fn bound_fault(file: &str, source: &str) -> crate::indicators::Fault {
        use crate::indicators::Store;
        use crate::indicators::tests::{engine, ohlcv, pass, seat_as};
        use taji_chart_objects::ObjectId;
        use taji_indicators_host::IndicatorHost;

        let dir = tempfile::tempdir().expect("a temp desks dir");
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        let path = crate::desks_dir::create(dir.path(), &desk).expect("a desk");
        let versions = path.join(desks_dir::INDICATORS).join("broken");
        std::fs::create_dir_all(&versions).expect("its versions dir");
        std::fs::write(versions.join(file), source).expect("stored");

        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        load(&host.customs, &crate::desks_dir::load(dir.path()));
        let held = host
            .customs
            .latest(Some(desk.id), "broken")
            .expect("the version is held");
        assert_eq!(&*held.source, source);
        let offered: Vec<_> = (host.customs.current_all(Some(desk.id)).iter())
            .filter_map(|v| crate::catalog::custom_row(v, "Mine"))
            .map(|row| (row.id, row.origin, row.indicator.is_none()))
            .collect();

        let mut store = Store::new(host);
        store.set_desk(Some(desk.id));
        let (mut chart, _) = engine(&ohlcv(60), &[]);
        let binding = seat_as(
            &mut chart,
            ObjectId::new(),
            "broken@1",
            json!({ "length": 20 }),
        );
        pass(&mut store, &[(1, &chart)], std::time::Instant::now());
        let fault = store.read(binding).unwrap().fault.clone().expect("a fault");
        assert_eq!(
            offered,
            [("broken".to_owned(), crate::catalog::Origin::Yours, true)]
        );
        fault
    }

    /// A stored version that no longer compiles is held, the boot's log names
    /// it with the compiler's first line, and its binding faults `compile` at
    /// that line instead of reading "no indicator".
    #[test]
    fn heavy_a_stored_version_that_does_not_compile_is_held_and_faults_where_it_is_bound() {
        let source = "use taji::*;\n\n#[derive(Clone)]\npub struct Broken {\n    v: Plot,\n}\n\nimpl Indicator for Broken {\n    const NAME: &'static str = \"Broken\";\n    const PANE: Pane = Pane::Own;\n    fn new(d: &mut Declare) -> Self {\n        Broken { v: d.plot(\"v\", Kind::Line) }\n    }\n    fn next(&mut self, _: &Bar, _: &Ctx, out: &mut Out<'_>) {\n        out.set(self.v, \"x\" * 2);\n    }\n}\n\ntaji::export!(Broken);\n";
        let line = source
            .lines()
            .position(|l| l.contains("\"x\" * 2"))
            .unwrap()
            + 1;
        let logged = crate::logged();
        let fault = bound_fault("1.rs", source);
        assert_eq!(
            (fault.kind, fault.line),
            (Some("compile"), u32::try_from(line).ok()),
            "{fault}"
        );
        let logged = logged.lock().unwrap();
        let named = format!("broken@1 no longer compiles: {line}:");
        assert!(
            logged
                .iter()
                .any(|l| l.contains(&named) && !l.contains('\n')),
            "{logged:?}"
        );
    }

    /// A boot compiles each stored version through the state's cache, so the next boot, its lane holding
    /// nothing yet, runs rustc for none.
    #[test]
    fn heavy_a_second_boot_over_the_same_state_runs_rustc_for_nothing() {
        let state = second_boots();
        // The process's cache is set once and every later compile here builds beside it.
        assert!(
            state.join("indicators").is_dir(),
            "the cache's state outlives the test that set it"
        );
    }

    /// Two boots over one state, its path returned: the process's, never removed, since a dropped
    /// `TempDir` would delete the build directory of whichever test compiles meanwhile.
    fn second_boots() -> std::path::PathBuf {
        let kept = tempfile::tempdir().expect("a temp state dir").keep();
        let state = kept.as_path();
        cache(state);
        let source = format!(
            "{}// {}\n",
            include_str!("../../taji-script/examples/rsi.rs"),
            state.display()
        );
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        let path = crate::desks_dir::create(state, &desk).expect("a desk");
        let versions = path.join(desks_dir::INDICATORS).join("mine");
        std::fs::create_dir_all(&versions).expect("its versions dir");
        std::fs::write(versions.join("1.rs"), &source).expect("stored");
        let boot = || {
            let customs = Customs::default();
            load(&customs, &crate::desks_dir::load(state));
            let held = customs.latest(Some(desk.id), "mine").expect("held");
            assert!(held.manifest.is_some(), "it compiles");
        };
        let before = taji_script::rustc_runs();
        boot();
        assert_eq!(taji_script::rustc_runs(), before + 2, "rlib and module");
        // A new process's lane holds no definition.
        Lane::shared().release(&source);
        let before = taji_script::rustc_runs();
        boot();
        assert_eq!(taji_script::rustc_runs(), before);
        kept
    }

    /// A version stored as AssemblyScript is held without compiling and
    /// faults where it is bound with the sentence saying to rewrite it in Rust.
    #[test]
    fn a_stored_assemblyscript_version_faults_rewrite_in_rust() {
        let source = "import { indicator, plot, Bar, Indicator } from \"taji\";\nindicator(\"Old\", \"own\");\nconst v = plot.line(\"v\");\nclass Old extends Indicator {\n  next(bar: Bar): void {\n    v.set(bar.close);\n  }\n}\nexport function setup(): Indicator {\n  return new Old();\n}\n";
        let fault = bound_fault("1.ts", source);
        assert_eq!(
            (fault.kind, fault.message.as_str(), fault.line, fault.column),
            (
                Some("compile"),
                "broken@1 is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)",
                None,
                None
            ),
            "{fault}"
        );
    }
}
