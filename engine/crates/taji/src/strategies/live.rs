//! The live grant (owner call 49): a plugin holds a strategy on a live
//! account only once you opt it in, by hand, in Taji's sheet. The grant is a
//! [`LiveGrant`] in the vault's strategies index, bound to the installed
//! record's publisher and `sha256`: it holds only while `plugins.json` names
//! both ([`LiveGrant::holds`]), and a load under the open vault drops one that
//! does not, so restoring the record later brings back no grant.
//!
//! [`form`] is what the sheet reads before it opts a plugin in (`GET
//! /read/plugins/<id>/live`): the kernel's lines, their digest, and what a
//! set would meet now. [`Strategies::grant`] sets or clears it (`POST
//! /verb/plugins/live`). A set, in order: 403 `hand` but on the by-hand sheet
//! token; 409 `not_installed` for a plugin not running as one installed from
//! Taji's registry (a bundled, dev or written one proposes nothing); 409
//! `refused` for one declaring no `[orders]`; 409 `live_closed` while this
//! system's lane gate has not passed ([`refusals`]: W6's decision, so no LIVE
//! mark shows for what no system can arm); 409 `unsealed` or `locked`; 409
//! `consent {lines, digest}` for a form read before the plugin changed. A
//! clear takes any token its route admits: it holds each of the plugin's live
//! rows `live_grant`, signed into the index, which only a by-hand arm lifts.
//!
//! Known gaps: a clear under a locked vault holds the rows at once and drops
//! the grant at the unlock, so a restart before that unlock forgets the
//! clear, the grant holding again; an uninstall under a locked vault leaves
//! the grant in the index, so installing the same artifact again before the
//! unlock finds it still holding; and a grant whose plugin was updated under
//! a locked vault, which no load under the open one has yet dropped, holds
//! again where `plugins.json` is edited back to the granted publisher and
//! `sha256`.

use std::collections::BTreeMap;
use std::path::Path;

use taji_secrets::UnlockedVault;

use super::Strategies;
use super::arm::Refused;
use super::lane::Told;
use super::lines::Proposer;
use super::registry::{self, Index, KernelWhy, LiveGrant, Side};

/// What the sheet reads before it opts a plugin in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub plugin: String,
    pub publisher: String,
    pub version: String,
    pub sha256: String,
    /// Whether it holds a grant now; `None` under a locked vault.
    pub live: Option<bool>,
    pub lines: Vec<String>,
    /// sha256 over `lines`, one per line: what a set posts.
    pub digest: String,
    /// `(error, reason)`: what a set would meet now, in its order.
    pub refusals: Vec<(String, String)>,
}

/// A grant set or cleared: whether it holds now, `None` under a locked vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Granted {
    pub id: String,
    pub live: Option<bool>,
}

/// Plugin `id`'s live form as `told` measures it now.
///
/// # Errors
/// [`Refused::NotInstalled`] for no plugin running as one installed from
/// Taji's registry.
pub fn form(told: &Told, id: &str) -> Result<Form, Refused> {
    let plugin = (told.plugin)(id).ok_or_else(|| not_installed(id))?;
    let lines = lines(&plugin);
    let vault = (told.vault)();
    let open = vault.as_deref().filter(|vault| !vault.is_locked());
    let held = grants(&told.state_dir, open).map(|grants| {
        live_of(Some(&grants), id, Some((&plugin.publisher, &plugin.digest))) == Some(true)
    });
    Ok(Form {
        plugin: plugin.id.clone(),
        publisher: plugin.publisher.clone(),
        version: plugin.version.clone(),
        sha256: plugin.digest.clone(),
        live: held,
        digest: crate::install::sha256(lines.join("\n").as_bytes()),
        lines,
        refusals: refusals(told, &plugin, open),
    })
}

/// The kernel's words for opting `plugin` in.
fn lines(plugin: &Proposer) -> Vec<String> {
    let id = &plugin.id;
    vec![
        format!(
            "{id} {} from {} ({})",
            plugin.version, plugin.publisher, plugin.digest
        ),
        format!(
            "{id} may hold strategies on your live accounts, each one armed by you in Taji's own window"
        ),
        "An update of it, another publisher's package under its id, or its uninstall ends this"
            .into(),
        "Turning it off holds each of its live strategies until you arm it again".into(),
    ]
}

/// Why a set of `plugin`'s grant would be refused now, after its install:
/// its `[orders]`, this system's lane gate, then the vault.
fn refusals(told: &Told, plugin: &Proposer, open: Option<&UnlockedVault>) -> Vec<(String, String)> {
    let mut refusals = Vec::new();
    if plugin.orders.is_none() {
        refusals.push((
            "refused".into(),
            format!(
                "{} declares no [orders]: it proposes no strategy",
                plugin.id
            ),
        ));
    }
    if let Err(why) = (told.live)() {
        refusals.push(("live_closed".into(), why.to_string()));
    }
    if open.is_none() {
        let closed = registry::closed(&told.state_dir);
        refusals.push((closed.word().into(), vault_words(&closed)));
    }
    refusals
}

fn vault_words(closed: &registry::Refused) -> String {
    match closed {
        registry::Refused::Unsealed => "Taji's vault is not set up: seal it first".into(),
        _ => "Taji's vault is locked: unlock it first".into(),
    }
}

fn not_installed(id: &str) -> Refused {
    Refused::NotInstalled(format!(
        "{id} is not running as a plugin installed from Taji's registry, the only kind that proposes a strategy"
    ))
}

/// Every plugin's live grant under `vault`: none on a device with no vault,
/// `None` while it is locked or not this run's.
#[must_use]
pub fn grants(state: &Path, vault: Option<&UnlockedVault>) -> Option<BTreeMap<String, LiveGrant>> {
    match vault.filter(|vault| !vault.is_locked()) {
        Some(vault) => Some(
            Index::read(vault)
                .map(|index| index.live)
                .unwrap_or_default(),
        ),
        None if registry::sealed(state) => None,
        None => Some(BTreeMap::new()),
    }
}

/// Whether plugin `id`, installed as `record` (its publisher and `sha256`;
/// `None` for none), holds a live grant among `grants`; `None` where they
/// are unknown.
#[must_use]
pub fn live_of(
    grants: Option<&BTreeMap<String, LiveGrant>>,
    id: &str,
    record: Option<(&str, &str)>,
) -> Option<bool> {
    grants.map(|grants| {
        record.is_some_and(|(publisher, sha256)| {
            grants
                .get(id)
                .is_some_and(|grant| grant.holds(publisher, sha256))
        })
    })
}

/// When `plugin`'s grant that holds now was made, read off `told`'s vault.
#[must_use]
pub fn granted(told: &Told, plugin: &Proposer) -> Option<jiff::Timestamp> {
    let vault = (told.vault)()?;
    let index = Index::read(&vault).ok()?;
    let grant = index.live.get(&plugin.id)?;
    grant
        .holds(&plugin.publisher, &plugin.digest)
        .then_some(grant.granted_at)
}

impl Strategies {
    /// Plugin `id`'s live grant set (`on`, on the form of `digest`, `hand`
    /// where the by-hand sheet token posted it) or cleared, under `vault`,
    /// in the order the module names.
    ///
    /// # Errors
    /// [`Refused`]: `Hand`, `NotInstalled`, `Unarmable`, `LiveClosed`,
    /// `Registry` (`unsealed`, `locked`, the vault's), `LiveConsent`.
    pub fn grant(
        &mut self,
        vault: Option<&UnlockedVault>,
        id: &str,
        on: bool,
        digest: Option<&str>,
        hand: bool,
    ) -> Result<Granted, Refused> {
        let told = self.lanes.seated().told.clone();
        if on {
            self.set(vault, told.as_ref(), id, digest, hand)
        } else {
            self.clear(vault, id)
        }
    }

    fn set(
        &mut self,
        vault: Option<&UnlockedVault>,
        told: Option<&Told>,
        id: &str,
        digest: Option<&str>,
        hand: bool,
    ) -> Result<Granted, Refused> {
        if !hand {
            return Err(Refused::Hand(
                "a plugin is opted in to trade live by hand in Taji's own window".into(),
            ));
        }
        let told = told.ok_or_else(|| not_installed(id))?;
        let plugin = (told.plugin)(id).ok_or_else(|| not_installed(id))?;
        let open = vault.filter(|vault| !vault.is_locked());
        if let Some((error, reason)) = refusals(told, &plugin, open).into_iter().next() {
            return Err(match error.as_str() {
                "live_closed" => Refused::LiveClosed(reason),
                "refused" => Refused::Unarmable(vec![("orders".into(), reason)]),
                _ => Refused::Registry(registry::closed(&told.state_dir)),
            });
        }
        let lines = lines(&plugin);
        let measured = crate::install::sha256(lines.join("\n").as_bytes());
        if digest != Some(measured.as_str()) {
            return Err(Refused::LiveConsent {
                lines,
                digest: measured,
            });
        }
        let vault = open.ok_or_else(|| Refused::Registry(registry::closed(&told.state_dir)))?;
        let mut index = Index::read(vault).map_err(Refused::Registry)?;
        index.live.insert(
            id.to_string(),
            LiveGrant {
                publisher: plugin.publisher,
                sha256: plugin.digest,
                granted_at: (self.clock)(),
            },
        );
        index.write(vault).map_err(Refused::Registry)?;
        self.load(Some(vault));
        self.changed = true;
        Ok(Granted {
            id: id.to_string(),
            live: Some(true),
        })
    }

    /// `id`'s grant dropped and each of its live rows held `live_grant`:
    /// signed now under the open vault, else held here and signed, the grant
    /// dropped, at the unlock.
    fn clear(&mut self, vault: Option<&UnlockedVault>, id: &str) -> Result<Granted, Refused> {
        let live: Vec<_> = (self.loaded.iter())
            .filter(|l| l.key.plugin() == id)
            .filter(|l| l.row.as_ref().is_some_and(|row| row.side == Side::Live))
            .map(|l| l.key.clone())
            .collect();
        let granted = |live| Granted {
            id: id.to_string(),
            live,
        };
        let Some(state_dir) = self.state_dir.clone() else {
            return Ok(granted(Some(false)));
        };
        match vault.filter(|vault| !vault.is_locked()) {
            Some(vault) => {
                let mut index = Index::read(vault).map_err(Refused::Registry)?;
                let mut changed = index.live.remove(id).is_some();
                for key in &live {
                    if let Some(entry) = index.rows.get_mut(&key.source()) {
                        changed |= entry.kernel.insert(KernelWhy::LiveGrant);
                    }
                }
                if changed {
                    index.write(vault).map_err(Refused::Registry)?;
                }
                self.load(Some(vault));
                self.changed = true;
                Ok(granted(Some(false)))
            }
            None if registry::sealed(&state_dir) => {
                for key in live {
                    (self.unsigned.entry(key).or_default()).insert(KernelWhy::LiveGrant);
                }
                self.ungranted.insert(id.to_string());
                self.reload(None);
                self.changed = true;
                Ok(granted(None))
            }
            None => Ok(granted(Some(false))),
        }
    }

    /// Each grant in `index` that no longer holds for its plugin as installed
    /// now, and each cleared under a lock, dropped: `true` where any was.
    pub(super) fn drop_lapsed(&mut self, index: &mut Index) -> bool {
        let before = index.live.len();
        let ungranted = std::mem::take(&mut self.ungranted);
        let current = &self.current;
        index.live.retain(|id, grant| {
            !ungranted.contains(id)
                && current(id).is_some_and(|p| grant.holds(&p.publisher, &p.digest))
        });
        index.live.len() != before
    }

    /// Whether `plugin`'s grant holds among those last read; `None` where
    /// the vault was locked.
    pub(super) fn plugin_live(&self, plugin: &str) -> Option<bool> {
        let now = (self.current)(plugin);
        let record = now
            .as_ref()
            .map(|p| (p.publisher.as_str(), p.digest.as_str()));
        live_of(self.grants.as_ref(), plugin, record)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use crate::strategies::arm::tests::{Bench, as_is, key, live, opened, verified};
    use crate::strategies::registry::{self, Index, KernelWhy, LiveGrant};
    use crate::wire::tests::{AGENT, HAND, HAND_SHEET, TOKEN, get_as};

    const FORM: &str = "/read/plugins/echo/live";
    const SET: &str = "/verb/plugins/live";

    /// echo's live form, read on `token`: its status and body.
    fn form(bench: &Bench, token: &str) -> (u16, Value) {
        let (status, body) = get_as(bench.addr, token, FORM);
        (status, serde_json::from_str(&body).expect("JSON"))
    }

    /// echo's live grant set (`on`) or cleared on `token` with `digest`:
    /// its status, and its `error` where it refused, else its answer.
    fn set(bench: &mut Bench, token: &str, on: bool, digest: &str) -> (u16, Value) {
        let body = json!({"id": "echo", "on": on, "digest": digest}).to_string();
        let (status, answer) = bench.post(token, SET, &body);
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        match status {
            200 => (200, answer),
            _ => (status, answer["error"].clone()),
        }
    }

    fn digest(bench: &Bench) -> String {
        let (status, form) = form(bench, TOKEN);
        assert_eq!(status, 200, "{form}");
        form["digest"].as_str().expect("a digest").into()
    }

    /// echo granted by hand, the lane open.
    fn granted(bench: &mut Bench) {
        bench.open_lane();
        let digest = digest(bench);
        let (status, answer) = set(bench, HAND_SHEET, true, &digest);
        assert_eq!(status, 200, "{answer}");
    }

    fn grant_of(bench: &Bench) -> Option<LiveGrant> {
        let index = Index::read(&bench.desk.vault).expect("the index");
        index.live.get("echo").cloned()
    }

    /// The error words of `name`'s arm form's refusals, in order.
    fn refusals(bench: &Bench, name: &str) -> Vec<String> {
        let (status, form) = bench.form(TOKEN, name);
        assert_eq!(status, 200, "{form}");
        (form["refusals"].as_array().expect("refusals").iter())
            .map(|r| r["error"].as_str().expect("a word").to_string())
            .collect()
    }

    /// `name`'s conditions as the list reads them.
    fn conditions(bench: &Bench, name: &str) -> Value {
        let rows = bench.state.strategies().listed(None, &|_| None);
        let row = (rows.into_iter())
            .find(|row| row.key == key(name).source() && row.armed_at.is_some())
            .expect("its row");
        json!(row.conditions)
    }

    /// Whether the vault's index signs `live_grant` on `name`.
    fn signed_live_grant(bench: &Bench, name: &str) -> bool {
        let index = Index::read(&bench.desk.vault).expect("the index");
        (index.rows.get(&key(name).source()))
            .is_some_and(|entry| entry.kernel.contains(&KernelWhy::LiveGrant))
    }

    /// `name` proposed on the live-marked account and armed by hand, echo
    /// granted and the lane open.
    fn armed_live(bench: &mut Bench, name: &str) {
        granted(bench);
        bench.propose(name, "child", "");
        let digest = bench.digest(name);
        let (status, armed) = bench.arm(HAND_SHEET, name, &digest);
        assert_eq!(status, 200, "{armed}");
        bench.loaded();
    }

    #[test]
    fn a_live_grant_is_set_on_the_by_hand_sheet_token_alone() {
        let mut bench = Bench::new(live);
        bench.open_lane();
        let digest = digest(&bench);
        for (token, word) in [
            (TOKEN, "hand"),
            ("test-sheet", "hand"),
            (AGENT, "scope"),
            ("test-page", "scope"),
            (HAND, "scope"),
        ] {
            assert_eq!(
                set(&mut bench, token, true, &digest),
                (403, json!(word)),
                "{token}"
            );
        }
        assert_eq!(grant_of(&bench), None);
        let (status, answer) = set(&mut bench, HAND_SHEET, true, &digest);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer, json!({"id": "echo", "live": true}));
        let grant = grant_of(&bench).expect("a grant");
        assert_eq!(
            (grant.publisher.as_str(), grant.sha256.as_str()),
            ("Acme", "a".repeat(64).as_str())
        );
        assert_eq!(form(&bench, TOKEN).1["live"], json!(true));
    }

    #[test]
    fn setting_a_live_grant_while_the_lane_is_closed_is_409_live_closed() {
        let mut bench = Bench::new(live);
        let (status, read) = form(&bench, TOKEN);
        assert_eq!(status, 200, "{read}");
        assert_eq!(read["refusals"][0]["error"], "live_closed", "{read}");
        let digest = read["digest"].as_str().expect("a digest").to_string();
        assert_eq!(
            set(&mut bench, HAND_SHEET, true, &digest),
            (409, json!("live_closed"))
        );
        assert_eq!(grant_of(&bench), None);
    }

    /// A form read before the plugin changed grants nothing.
    #[test]
    fn a_live_grant_on_a_stale_form_is_409_consent() {
        let mut bench = Bench::new(live);
        bench.open_lane();
        let stale = digest(&bench);
        bench.moved(|now| now.echo.digest = "b".repeat(64));
        let body = json!({"id": "echo", "on": true, "digest": stale}).to_string();
        let (status, answer) = bench.post(HAND_SHEET, SET, &body);
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        assert_eq!(answer["digest"], json!(digest(&bench)));
        assert!(
            answer["lines"][0]
                .as_str()
                .is_some_and(|l| l.contains(&"b".repeat(64)))
        );
        assert_eq!(grant_of(&bench), None);
    }

    /// Only a plugin installed from Taji's registry proposes a strategy,
    /// so only one is opted in: a bundled, dev or written plugin is told to
    /// the lanes as none.
    #[test]
    fn a_live_grant_for_a_plugin_not_installed_from_the_registry_is_409_not_installed() {
        let mut bench = Bench::new(live);
        bench.open_lane();
        let (status, read) = get_as(bench.addr, TOKEN, "/read/plugins/ghost/live");
        let read: Value = serde_json::from_str(&read).expect("JSON");
        assert_eq!((status, &read["error"]), (409, &json!("not_installed")));
        let body = json!({"id": "ghost", "on": true, "digest": "0"}).to_string();
        let (status, answer) = bench.post(HAND_SHEET, SET, &body);
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!((status, &answer["error"]), (409, &json!("not_installed")));
    }

    #[test]
    fn a_live_grant_needs_the_open_vault() {
        let mut bench = Bench::new(live);
        bench.open_lane();
        let digest = digest(&bench);
        let locked = opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked));
        assert_eq!(form(&bench, TOKEN).1["live"], Value::Null);
        assert_eq!(
            set(&mut bench, HAND_SHEET, true, &digest),
            (409, json!("locked"))
        );
        assert_eq!(grant_of(&bench), None);
    }

    /// The grant is the vault's alone: putting back every file Taji keeps
    /// outside the vault, as they stood while echo was granted, grants
    /// nothing once it is cleared.
    #[test]
    fn no_file_edit_sets_a_live_grant() {
        let mut bench = Bench::new(live);
        granted(&mut bench);
        let state = bench.desk.path().to_path_buf();
        let kept = tempfile::tempdir().expect("a copy");
        let copy = |from: &std::path::Path, to: &std::path::Path| {
            for entry in walk(from) {
                let rel = entry.strip_prefix(from).expect("under it");
                // A put-back of the whole vault is the stated gap, not this test's.
                if rel.starts_with("secrets") || entry.is_dir() {
                    continue;
                }
                let dest = to.join(rel);
                std::fs::create_dir_all(dest.parent().expect("a parent")).expect("a dir");
                std::fs::copy(&entry, &dest).expect("copied");
            }
        };
        copy(&state, kept.path());
        assert_eq!(set(&mut bench, TOKEN, false, "").0, 200);
        assert_eq!(grant_of(&bench), None);
        copy(kept.path(), &state);
        bench.loaded();
        assert_eq!(grant_of(&bench), None);
        assert_eq!(form(&bench, TOKEN).1["live"], json!(false));
        bench.propose("buyer", "child", "");
        assert!(refusals(&bench, "buyer").contains(&"live_grant".to_string()));
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(walk(&path));
            }
            found.push(path);
        }
        found
    }

    #[test]
    fn a_live_grant_lapses_when_another_publisher_takes_the_id() {
        let mut bench = Bench::new(live);
        granted(&mut bench);
        bench.moved(|now| now.echo.publisher = "Other".into());
        assert_eq!(form(&bench, TOKEN).1["live"], json!(false));
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", &digest),
            (409, json!("live_grant"))
        );
        bench.loaded();
        assert_eq!(
            grant_of(&bench),
            None,
            "a load under the open vault drops it"
        );
        bench.moved(|now| now.echo.publisher = "Acme".into());
        assert_eq!(
            form(&bench, TOKEN).1["live"],
            json!(false),
            "nor does it come back"
        );
    }

    /// W6's decision: an update by the same publisher is opted in again.
    #[test]
    fn a_live_grant_lapses_on_an_update_by_the_same_publisher() {
        let mut bench = Bench::new(live);
        granted(&mut bench);
        bench.moved(|now| now.echo.digest = "b".repeat(64));
        assert_eq!(form(&bench, TOKEN).1["live"], json!(false));
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", &digest),
            (409, json!("live_grant"))
        );
    }

    #[test]
    fn an_uninstall_clears_the_live_grant() {
        let bench = Bench::new(live);
        let vault = &bench.desk.vault;
        let mut index = Index::read(vault).expect("the index");
        index.live.insert(
            "echo".into(),
            LiveGrant {
                publisher: "Acme".into(),
                sha256: "a".repeat(64),
                granted_at: taji_types::clock::now(),
            },
        );
        index.write(vault).expect("written");
        registry::disarm_plugin(bench.desk.path(), Some(vault), "echo").expect("uninstalled");
        assert_eq!(grant_of(&bench), None);
    }

    #[test]
    fn clearing_a_live_grant_holds_its_live_rows_live_grant() {
        let mut bench = Bench::new(live);
        armed_live(&mut bench, "buyer");
        assert_eq!(conditions(&bench, "buyer"), json!([]));
        let (status, answer) = set(&mut bench, TOKEN, false, "");
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer, json!({"id": "echo", "live": false}));
        bench.loaded();
        assert!(signed_live_grant(&bench, "buyer"));
        assert_eq!(conditions(&bench, "buyer"), json!(["live_grant"]));
    }

    #[test]
    fn a_grant_set_again_lifts_no_live_grant_hold_until_armed_by_hand() {
        let mut bench = Bench::new(live);
        armed_live(&mut bench, "buyer");
        assert_eq!(set(&mut bench, TOKEN, false, "").0, 200);
        granted(&mut bench);
        bench.loaded();
        assert_eq!(conditions(&bench, "buyer"), json!(["live_grant"]));
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest), (403, json!("hand")));
        assert_eq!(bench.arm(HAND_SHEET, "buyer", &digest).0, 200);
        bench.loaded();
        assert!(!signed_live_grant(&bench, "buyer"));
        assert_eq!(conditions(&bench, "buyer"), json!([]));
    }

    #[test]
    fn resume_does_not_lift_live_grant() {
        let mut bench = Bench::new(live);
        armed_live(&mut bench, "buyer");
        assert_eq!(set(&mut bench, TOKEN, false, "").0, 200);
        let (status, resumed) = bench.asked(HAND_SHEET, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["conditions"], json!(["live_grant"]));
        assert!(signed_live_grant(&bench, "buyer"));
    }

    /// Under a locked vault the clear holds its live rows at once and drops
    /// the grant at the unlock, which signs the hold.
    #[test]
    fn clearing_a_live_grant_under_a_locked_vault_holds_now_and_signs_at_unlock() {
        let mut bench = Bench::new(live);
        armed_live(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked.clone()));
        let (status, answer) = set(&mut bench, TOKEN, false, "");
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer, json!({"id": "echo", "live": null}));
        assert_eq!(conditions(&bench, "buyer"), json!(["live_grant"]));
        assert!(grant_of(&bench).is_some() && !signed_live_grant(&bench, "buyer"));
        let path = bench.desk.path().to_path_buf();
        let unlocked = opened(&bench.desk);
        bench.moved(|now| now.vault = Some(unlocked.clone()));
        if let Some(applied) = bench.state.opened(&path, unlocked, bench.desk.tokio()) {
            bench.desk.rt.block_on(applied);
        }
        assert_eq!(grant_of(&bench), None);
        assert!(signed_live_grant(&bench, "buyer"));
    }

    #[test]
    fn the_agent_cannot_set_or_clear_a_live_grant() {
        let mut bench = Bench::new(live);
        granted(&mut bench);
        let digest = digest(&bench);
        for on in [true, false] {
            assert_eq!(set(&mut bench, AGENT, on, &digest), (403, json!("scope")));
        }
        assert!(grant_of(&bench).is_some());
    }

    #[test]
    fn a_live_arm_is_409_live_closed_before_409_live_grant() {
        let mut bench = Bench::new(live);
        bench.propose("buyer", "child", "");
        assert_eq!(refusals(&bench, "buyer"), ["live_closed", "live_grant"]);
        let digest = bench.digest("buyer");
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", &digest),
            (409, json!("live_closed"))
        );
        bench.open_lane();
        assert_eq!(refusals(&bench, "buyer"), ["live_grant"]);
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", &digest),
            (409, json!("live_grant"))
        );
        assert!(!crate::strategies::arm::tests::armed_at(&bench, "buyer"));
    }

    #[test]
    fn the_arm_forms_digest_moves_with_the_grant() {
        let mut bench = Bench::new(live);
        bench.open_lane();
        bench.propose("buyer", "child", "");
        let (_, before) = bench.form(TOKEN, "buyer");
        let said = |form: &Value| -> Vec<String> {
            (form["lines"].as_array().expect("lines").iter())
                .filter(|line| line["n"] == 1)
                .map(|line| line["text"].as_str().expect("text").to_string())
                .collect()
        };
        assert_eq!(said(&before)[1], "echo is not opted in to trade live");
        granted(&mut bench);
        let (_, after) = bench.form(TOKEN, "buyer");
        assert_ne!(before["digest"], after["digest"]);
        assert!(
            said(&after)[1].starts_with("echo is opted in to trade live since "),
            "{after}"
        );
        // A paper or sim account's form names no grant.
        bench.moved(|now| now.mark = as_is);
        let (_, sim) = bench.form(TOKEN, "buyer");
        assert_eq!(said(&sim).len(), 1, "{sim}");
    }

    /// The plugins read and each strategy row say whether the plugin is
    /// opted in, `null` while the vault is locked.
    #[test]
    fn the_plugins_read_and_strategy_rows_carry_live_null_under_a_locked_vault() {
        let mut bench = Bench::new(live);
        armed_live(&mut bench, "buyer");
        let state = bench.desk.path().to_path_buf();
        let acme = Some(("Acme", "a".repeat(64)));
        let record = acme.as_ref().map(|(p, s)| (*p, s.as_str()));
        let open = super::grants(&state, Some(&bench.desk.vault));
        assert_eq!(super::live_of(open.as_ref(), "echo", record), Some(true));
        assert_eq!(super::live_of(open.as_ref(), "echo", None), Some(false));
        let plugin_live = |bench: &Bench| {
            let rows = bench.state.strategies().listed(None, &|_| None);
            rows.into_iter()
                .map(|row| row.plugin_live)
                .collect::<Vec<_>>()
        };
        assert_eq!(plugin_live(&bench), [Some(true)]);

        let locked = opened(&bench.desk);
        locked.lock();
        let shut = super::grants(&state, Some(&locked));
        assert_eq!(super::live_of(shut.as_ref(), "echo", record), None);
        assert_eq!(super::live_of(shut.as_ref(), "echo", None), None);
        let now = bench.now.clone();
        let restarted = crate::strategies::Strategies::over(
            &state,
            Some(&locked),
            Arc::new(move |id| (id == "echo").then(|| now.lock().unwrap().echo.clone())),
        );
        let rows = restarted.listed(None, &|_| None);
        assert_eq!(
            rows.into_iter()
                .map(|row| row.plugin_live)
                .collect::<Vec<_>>(),
            [None]
        );
        assert!(verified(&restarted, "buyer").is_some());
    }
}
