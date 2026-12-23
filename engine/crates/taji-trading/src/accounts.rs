//! Every account the user has linked, as rows of one schema:
//! `<state_dir>/accounts/<id>.json`, one file per row.
//!
//! The id is the account's name everywhere — `trading/<id>/…`, a seat's gate,
//! the ticket, the journal path — and it is a HANDLE a human can read and type:
//! `<venue>_<paper|live>_<last four>` ([`handle`]). A row is not a secret: the credential stays in
//! the vault under `record`, and several rows may share one (a key
//! pair, a sign-in that lists two accounts).
//!
//! The venue's own account NUMBER is never written here — the row keeps its
//! last four characters and an HMAC of it under a key the open vault derives
//! (`owns`), so the number is not recoverable from the row without the vault;
//! a venue's account listing reads the number back off the venue at bind
//! (`arms::venue_arm`), matching on that HMAC.
//!
//! A row's `approvals` and `approved` are the user's, kept under the vault's
//! key: every write the kernel makes carries the open vault's MAC over them
//! and which account the row names, and a row that MAC does not verify reads
//! approvals on and unapproved ([`trusted`]), so a same-user edit of the file
//! cannot turn the hold off, nor point a row with it off at another account. A
//! row whose arm is the sim reads as written: what routes an order to the sim
//! book is that arm, the `brokerage`, so an edit to it moves no money.

use crate::Word;
use std::path::{Path, PathBuf};

use taji_brokerage::number;
use taji_secrets::UnlockedVault;
use taji_types::Venue;

use crate::config::{Arm, Env};
use crate::hub::plugin::{Admission, VenueArm};

/// The venue reads that turn a credential into account numbers — the same
/// functions the link ceremonies mint rows from and the arms bind through, so
/// there is one place that knows each venue's shape.
pub use crate::creds::{
    admit_login_link, admit_oauth_link, kept_check, login_fields, login_record, oauth_check,
    pair_check,
};

/// Where the rows live under the state dir.
const DIR: &str = "accounts";
/// What the vault derives the rows' MAC key for.
const MAC_LABEL: &str = "taji-accounts-approvals-1";
/// What the vault derives the key of a row's `hash` for.
const NUMBER_LABEL: &str = "taji-accounts-number-1";

/// Who holds the account. `Sim` is in-process and has no venue behind it.
/// A row stores [`Brokerage::wire`], and reads any id-shaped word but a data
/// provider's as a venue ([`Venue::register`]): a row of a venue no plugin
/// registered is listed, and its bind refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brokerage {
    Sim,
    Venue(Venue),
}

impl serde::Serialize for Brokerage {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.wire())
    }
}

impl<'de> serde::Deserialize<'de> for Brokerage {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        if word == "sim" {
            return Ok(Self::Sim);
        }
        if crate::venues::provider_only(&word) {
            let why = format!("{word} is a data provider's word, not a venue's");
            return Err(serde::de::Error::custom(why));
        }
        Venue::register(&word)
            .map(Self::of)
            .map_err(serde::de::Error::custom)
    }
}

impl Brokerage {
    #[must_use]
    pub const fn venue(self) -> Option<Venue> {
        match self {
            Self::Venue(venue) => Some(venue),
            Self::Sim => None,
        }
    }

    #[must_use]
    pub const fn of(venue: Venue) -> Self {
        Self::Venue(venue)
    }

    /// The word the row is written and read by — the venue's own, so a
    /// brokerage and its `Venue` are one vocabulary.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self.venue() {
            Some(venue) => venue.wire(),
            None => "sim",
        }
    }

    #[must_use]
    pub fn from_wire(word: &str) -> Option<Self> {
        match word {
            "sim" => Some(Brokerage::Sim),
            _ => Venue::from_wire(word).map(Brokerage::of),
        }
    }

    /// The brokerage as a person names it: its venue's declared name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self.venue() {
            Some(venue) => crate::venues::facts(venue).name,
            None => "Taji sim",
        }
    }

    /// The brokerage a [`handle`] names, by its first word.
    #[must_use]
    pub fn of_handle(handle: &str) -> Option<Self> {
        let word = handle.split('_').next()?;
        match crate::venues::of_handle(word) {
            Some(venue) => Some(Self::of(venue)),
            None => (word == Self::Sim.handle_word()).then_some(Self::Sim),
        }
    }

    /// The word a [`handle`] spells this brokerage with — its venue's declared
    /// handle, `[a-z0-9]`, so a venue's own hyphen cannot reach a handle.
    #[must_use]
    pub fn handle_word(self) -> &'static str {
        match self.venue() {
            Some(venue) => crate::venues::facts(venue).handle,
            None => "taji",
        }
    }
}

/// One account the user linked. Written at link, read at boot.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    /// The handle [`handle`] minted at link — `gateway_paper_0000`, `taji_sim`.
    /// It never changes, and nothing else addresses the row.
    pub id: String,
    pub brokerage: Brokerage,
    pub live: bool,
    /// What the user reads this account as, renamed whenever they like
    /// ([`rename`]). Defaults to [`default_alias`].
    pub alias: String,
    /// The last four characters of the venue's own account number; empty for
    /// sim. The full number is never written here — it is read back off the
    /// venue at bind.
    pub tail: String,
    /// Lowercase hex HMAC-SHA256 of the full account number under the vault's
    /// key (`owns`); empty for sim and for a row minted with no open vault.
    /// This is what a bind matches the venue's listing against.
    pub hash: String,
    /// What the venue calls this kind of account — its account-type field
    /// or its own word for the kind, lowercased (`margin`, `futures`,
    /// `cash`, `dvp`); empty for a venue that lists one kind, and for sim.
    pub kind: String,
    /// The vault record holding the credential (`venue`, `venue-live`);
    /// empty for sim, which needs none.
    pub record: String,
    pub linked_at: String,
    /// The user lets the router choose this LIVE row for an order that names
    /// no account ([`approve`]). Every row is minted approved; the user may
    /// withdraw a live one. A row written before this field reads unapproved.
    #[serde(default)]
    pub approved: bool,
    /// Whether the agent's acts that can send an order here wait for the
    /// user's approval ([`set_approvals`]); `None` is [`approvals_on`]'s default.
    #[serde(default)]
    pub approvals: Option<bool>,
    /// The vault's MAC, hex, over the id, the account named (`brokerage`,
    /// `hash`), `live`, `approvals` and `approved` ([`trusted`]); empty where no
    /// open vault wrote them.
    #[serde(default)]
    pub mac: String,
}

impl Account {
    /// A fresh row, with the handle `taken` leaves free and the default alias.
    #[must_use]
    pub fn new(
        brokerage: Brokerage,
        live: bool,
        tail: String,
        hash: String,
        kind: String,
        record: String,
        taken: &[Account],
    ) -> Self {
        Self {
            id: handle(brokerage, live, &tail, taken),
            brokerage,
            live,
            alias: default_alias(brokerage, live, &kind, &tail),
            tail,
            hash,
            kind,
            record,
            linked_at: taji_types::clock::now().to_string(),
            approved: true,
            approvals: None,
            mac: String::new(),
        }
    }

    /// The execution arm this row binds. Nothing routes by heuristic: the
    /// brokerage and the `live` flag are the whole of it.
    #[must_use]
    pub fn arm(&self) -> Arm {
        match self.brokerage.venue() {
            None => Arm::Sim,
            Some(venue) => Arm::Venue {
                venue,
                env: if self.live { Env::Live } else { Env::Paper },
            },
        }
    }

    /// The word the row is keyed under everywhere above the root.
    #[must_use]
    pub fn key(&self) -> String {
        self.id.clone()
    }
}

/// `records`, `venue`'s vault records an unlink deleted, forgotten in
/// `egress` with every row of `venue` whose credential one of them held, so no
/// row's record keeps the unlinked login in the table.
pub fn forget_unlinked(
    egress: &taji_brokerage::egress::Egress,
    state_dir: &Path,
    venue: Venue,
    records: &[&str],
) {
    for record in records {
        egress.forget(venue.wire(), record);
    }
    for row in read_all(state_dir) {
        if let Arm::Venue { venue: v, env } = row.arm()
            && v == venue
            && crate::config::key_record(env, venue).is_some_and(|r| records.contains(&r))
        {
            egress.forget(venue.wire(), &row.id);
        }
    }
}

/// Does this device hold the credential `row` binds through?
///
/// The same read the arm performs at construction, through the same door
/// (`creds`, `taji_secrets::oauth`), so a row that reads `bound` is a row the
/// root brings up; `arm`, the venue's registered arm, says which record it
/// admits. Promptless: a sealed vault this run holds no open session
/// for answers `false` rather than asking for one.
#[must_use]
pub fn bound(
    row: &Account,
    state_dir: &Path,
    vault: Option<&std::sync::Arc<taji_secrets::UnlockedVault>>,
    arm: Option<&dyn VenueArm>,
) -> bool {
    let Arm::Venue { venue, env } = row.arm() else {
        // The sim arm is in-process and needs none.
        return true;
    };
    // An env the venue declares no record for has nothing to bind; a venue
    // no arm registers answers at its bind, `not registered`.
    crate::config::key_record(env, venue).is_some()
        && arm.is_none_or(|arm| match arm.admission() {
            Admission::Pair => {
                crate::creds::venue_keys(venue, env, state_dir, vault).is_ok_and(|pair| {
                    let login =
                        crate::creds::pair_check(venue, env, pair.key(), pair.secret(), &[]);
                    arm.admits(&login)
                })
            }
            Admission::OAuth => crate::creds::oauth_record(venue, state_dir, vault).is_ok(),
            Admission::Login => crate::creds::stored_login(venue, env, state_dir, vault).is_ok(),
        })
}

/// `<Brokerage> <paper|live>[ <kind>] ····<tail>` — `Gateway paper
/// futures ····0000` — and the bare word for sim, whose brokerage and
/// environment are the same thing. A venue that lists one kind of account
/// contributes none.
#[must_use]
pub fn default_alias(brokerage: Brokerage, live: bool, kind: &str, tail: &str) -> String {
    if brokerage == Brokerage::Sim {
        return "sim".to_string();
    }
    let name = brokerage.name();
    let tail = if tail.is_empty() {
        String::new()
    } else {
        format!("····{tail}")
    };
    [name, if live { "live" } else { "paper" }, kind, &tail]
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `<venue>_<paper|live>_<last four>`, lowercase `[a-z0-9_]` — `gateway_paper_0000`,
/// `gateway_live_0000` — and the bare `taji_sim` for the in-process book,
/// whose brokerage and environment are the same thing. The arm is always
/// spelled, so no handle hides which side of the paper/live line it is on.
///
/// Minted once at link and never changed: a second row that would spell the
/// same takes `_2`, `_3` in link order. `taken` is every row already on disk.
#[must_use]
pub fn handle(brokerage: Brokerage, live: bool, tail: &str, taken: &[Account]) -> String {
    if brokerage == Brokerage::Sim {
        return SIM_HANDLE.to_string();
    }
    let tail: String = tail
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let arm = if live { "live" } else { "paper" };
    let stem = [brokerage.handle_word(), arm, &tail]
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let free = |id: &str| !taken.iter().any(|row| row.id == id);
    if free(&stem) {
        return stem;
    }
    (2..)
        .map(|n| format!("{stem}_{n}"))
        .find(|id| free(id))
        .unwrap_or(stem)
}

/// The in-process book's handle. It has no venue and no number, so it is the
/// one row whose id states neither.
pub const SIM_HANDLE: &str = "taji_sim";

/// The most an alias may be: long enough for the venue's own words, short
/// enough that a menu row stays one line.
pub const ALIAS_MAX: usize = 64;

/// A row's hash of the venue's own `number`: HMAC-SHA256 under a key `vault`
/// derives, so a search over the numbers that share a tail needs the open
/// vault. No number has none, and no open vault makes one: that row binds
/// nothing. Every number a venue lists comes here or to [`owns`], so [`number::know`] hears it.
pub(crate) fn hash_number(vault: Option<&UnlockedVault>, number: &str) -> String {
    number::know(number);
    let keyed = vault.filter(|_| !number.is_empty());
    (keyed.and_then(|v| v.mac(NUMBER_LABEL, number.as_bytes()).ok())).unwrap_or_default()
}

/// Whether `number`, a venue's own, is the account a row's `hash` names under
/// `vault`'s key, compared in constant time. No open vault owns any.
pub(crate) fn owns(vault: Option<&UnlockedVault>, hash: &str, number: &str) -> bool {
    number::know(number);
    !hash.is_empty() && vault.is_some_and(|v| v.verifies(NUMBER_LABEL, number.as_bytes(), hash))
}

/// The last four characters of the venue's own account number, or the whole of
/// it when it is shorter. This is the only part of a number kept on disk.
#[must_use]
pub fn tail(number: &str) -> String {
    let skip = number.chars().count().saturating_sub(4);
    number.chars().skip(skip).collect()
}

/// Every file under `<state_dir>/accounts`, and its row or why it does not read.
fn files(state_dir: &Path) -> impl Iterator<Item = (PathBuf, Result<Account, String>)> {
    (std::fs::read_dir(dir(state_dir)).into_iter().flatten())
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| {
            let row = row_at(&path).map_err(|e| e.to_string());
            (path, row)
        })
}

fn row_at(path: &Path) -> std::io::Result<Account> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

/// Every row under `<state_dir>/accounts`, oldest link first. A file that will
/// not parse is skipped with a log line — one unreadable row must not take the
/// other accounts down with it.
#[must_use]
pub fn read_all(state_dir: &Path) -> Vec<Account> {
    let mut rows: Vec<Account> = files(state_dir)
        .filter_map(|(path, row)| {
            row.inspect_err(|e| log::warn!("accounts: {} does not read ({e})", path.display()))
                .ok()
        })
        .collect();
    rows.sort_by(|a, b| a.linked_at.cmp(&b.linked_at).then(a.id.cmp(&b.id)));
    rows
}

/// The files [`read_all`] skips.
pub(crate) fn unread(state_dir: &Path) -> Vec<PathBuf> {
    files(state_dir)
        .filter_map(|(path, row)| row.is_err().then_some(path))
        .collect()
}

/// Write `row` to `<state_dir>/accounts/<id>.json`. A file there that does not
/// read is first renamed to the first of `<id>.json.bad`, `<id>.json.bad-2`, …
/// not taken.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn write(state_dir: &Path, row: &Account) -> std::io::Result<()> {
    let body = serde_json::to_string_pretty(row)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let path = dir(state_dir).join(format!("{}.json", row.id));
    if let Err(e) = row_at(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        let aside = (1..)
            .map(|n| match n {
                1 => path.with_extension("json.bad"),
                n => path.with_extension(format!("json.bad-{n}")),
            })
            .find(|aside| !aside.exists())
            .expect("a free name");
        std::fs::rename(&path, &aside)?;
        log::warn!(
            "accounts: {} does not read ({e}): it is kept as {}",
            path.display(),
            aside.display()
        );
    }
    taji_persist::write_atomic(&path, (body + "\n").as_bytes())
}

/// The row for this `(brokerage, live, number)`, written. `number` is the
/// venue's own, and this is the ONE place it is seen on the way to disk: the
/// row keeps its [`tail`] and its `hash_number` under `vault` and nothing
/// else of it.
///
/// The same account linked again is matched by `(brokerage, live)` and its
/// hash under `vault` (`owns`), and keeps its id and its alias, so every gate
/// and journal that names it still names it, and a rename survives a
/// re-link; its approvals and their MAC stay as they were. A new row carries
/// `vault`'s MAC.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn mint(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    brokerage: Brokerage,
    live: bool,
    number: &str,
    kind: &str,
    record: &str,
) -> std::io::Result<Account> {
    let rows = read_all(state_dir);
    let existing = rows
        .iter()
        .find(|row| {
            row.brokerage == brokerage
                && row.live == live
                && (brokerage == Brokerage::Sim || owns(vault, &row.hash, number))
        })
        .cloned();
    let row = match existing {
        Some(row) => Account {
            kind: kind.to_string(),
            record: record.to_string(),
            ..row
        },
        None => sign(
            Account::new(
                brokerage,
                live,
                tail(number),
                hash_number(vault, number),
                kind.to_string(),
                record.to_string(),
                &rows,
            ),
            vault,
        ),
    };
    write(state_dir, &row)?;
    Ok(row)
}

/// Rename `id`'s row, written. The alias is the user's own word for the
/// account and nothing routes by it.
///
/// # Errors
/// The word the wire answers with: `account` for an id no row has, `alias` for
/// one that is blank, over [`ALIAS_MAX`] characters or already another row's,
/// and `write` for a row the filesystem would not take.
pub fn rename(state_dir: &Path, id: &str, alias: &str) -> Result<Account, Word> {
    let alias = alias.trim();
    let rows = read_all(state_dir);
    if alias.is_empty()
        || alias.chars().count() > ALIAS_MAX
        || rows.iter().any(|row| row.id != id && row.alias == alias)
    {
        return Err(Word::Alias);
    }
    let row = Account {
        alias: alias.to_string(),
        ..rows
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(Word::Account)?
    };
    write(state_dir, &row).map_err(|_| Word::Write)?;
    Ok(row)
}

/// Approve `id`'s live row for unnamed routing, or withdraw it, written
/// under `vault`'s MAC over the row as [`trusted`] read it. A paper row is
/// approved by what it is: the call accepts it and writes nothing.
///
/// # Errors
/// `account` for an id no row has, `locked` on a device with a vault that
/// `vault` does not hold open, `write` for a row the filesystem would not
/// take.
pub fn approve(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    id: &str,
    approved: bool,
) -> Result<Account, Word> {
    let row = trusted_row(state_dir, vault, id)?;
    if !row.live {
        return Ok(row);
    }
    keep(state_dir, vault, Account { approved, ..row })
}

/// Whether the agent's acts that can send an order on a [`trusted`] `row`
/// wait for approval: the user's choice, else on for a live row and off for
/// the rest.
#[must_use]
pub fn approvals_on(row: &Account) -> bool {
    row.approvals.unwrap_or(row.live)
}

/// Turn approvals on `id` on or off, written under `vault`'s MAC over the row
/// as [`trusted`] read it. Every row kind takes it.
///
/// # Errors
/// As [`approve`]'s.
pub fn set_approvals(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    id: &str,
    on: bool,
) -> Result<Account, Word> {
    let row = trusted_row(state_dir, vault, id)?;
    let approvals = Some(on);
    keep(state_dir, vault, Account { approvals, ..row })
}

/// `rows` as the kernel trusts them: a row's `approvals` and `approved` as
/// written where `vault`, open, verifies its MAC, where this device has no
/// vault and the row is not live, or where the row's arm is the sim, which
/// moves no money; else approvals on and unapproved, so a file edit, or a
/// vault this run holds locked, holds the agent's sends.
#[must_use]
pub fn trusted(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    rows: Vec<Account>,
) -> Vec<Account> {
    let keyed = keyed(state_dir);
    rows.into_iter()
        .map(|row| trust(row, vault, keyed))
        .collect()
}

/// Every row signed under `vault`, just sealed where no vault was, as
/// [`trusted`] read it a moment before: a paper or sim row's approvals stay
/// what it said, a live row's are on.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn sign_all(state_dir: &Path, vault: &UnlockedVault) -> std::io::Result<()> {
    for row in read_all(state_dir) {
        write(state_dir, &sign(trust(row, None, false), Some(vault)))?;
    }
    Ok(())
}

fn trust(row: Account, vault: Option<&UnlockedVault>, keyed: bool) -> Account {
    let verified = vault.is_some_and(|vault| vault.verifies(MAC_LABEL, &signed(&row), &row.mac));
    if verified || !(keyed || row.live) || row.arm() == Arm::Sim {
        return row;
    }
    Account {
        approvals: Some(true),
        approved: false,
        ..row
    }
}

/// Whether `state_dir` holds a vault, one that will not parse included.
fn keyed(state_dir: &Path) -> bool {
    taji_secrets::VaultHandle::open(state_dir).map_or(true, |h| h.exists())
}

/// What a row's MAC is over: its switches and which account they are for.
fn signed(row: &Account) -> Vec<u8> {
    serde_json::json!([
        row.id,
        row.brokerage,
        row.hash,
        row.live,
        row.approvals,
        row.approved
    ])
    .to_string()
    .into_bytes()
}

/// `row` with `vault`'s MAC, or none where no open vault makes one.
fn sign(row: Account, vault: Option<&UnlockedVault>) -> Account {
    let mac = vault.and_then(|vault| vault.mac(MAC_LABEL, &signed(&row)).ok());
    Account {
        mac: mac.unwrap_or_default(),
        ..row
    }
}

/// `id`'s row as [`trusted`] reads it.
fn trusted_row(state_dir: &Path, vault: Option<&UnlockedVault>, id: &str) -> Result<Account, Word> {
    let row = (read_all(state_dir).into_iter())
        .find(|row| row.id == id)
        .ok_or(Word::Account)?;
    Ok(trust(row, vault, keyed(state_dir)))
}

/// `row` signed and written; `locked`, nothing written, where this device has
/// a vault and no open one signs it, since the row would read back on: but a
/// sim row, which reads as written.
fn keep(state_dir: &Path, vault: Option<&UnlockedVault>, row: Account) -> Result<Account, Word> {
    let row = sign(row, vault);
    if row.mac.is_empty() && keyed(state_dir) && row.arm() != Arm::Sim {
        return Err(Word::Locked);
    }
    write(state_dir, &row).map_err(|_| Word::Write)?;
    Ok(row)
}

/// The sim row, minted when this device has none. Every launch has a book even
/// with nothing linked, and that book is this one.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn ensure_sim(state_dir: &Path) -> std::io::Result<Account> {
    mint(state_dir, None, Brokerage::Sim, false, "", "", "")
}

fn dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::venues::standin::{first, paperless, second};
    use taji_plugin::vendor::VendorError;

    /// A fake number, never a venue's.
    const PAPER_NUMBER: &str = "PA1EXAMPLE01";

    #[test]
    fn a_row_round_trips_and_names_its_arm() {
        let dir = tempfile::tempdir().unwrap();
        let paper = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        let live = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            true,
            "98765",
            "",
            "first-live",
        )
        .unwrap();
        let sim = ensure_sim(dir.path()).unwrap();

        assert_eq!(paper.alias, "First paper ····LE01");
        assert_eq!(live.alias, "First live ····8765");
        assert_eq!(
            default_alias(Brokerage::of(second()), false, "futures", "0000"),
            "Second paper futures ····0000"
        );
        assert_eq!(
            default_alias(Brokerage::of(paperless()), true, "", "0000"),
            "Paperless live ····0000"
        );
        assert_eq!(
            default_alias(Brokerage::of(first()), false, "individual", "0000"),
            "First paper individual ····0000"
        );
        assert_eq!(sim.alias, "sim");
        assert_eq!(sim.tail, "");
        assert_eq!(sim.hash, "");
        assert_eq!(
            paper.arm(),
            Arm::Venue {
                venue: first(),
                env: Env::Paper
            }
        );
        assert_eq!(
            live.arm(),
            Arm::Venue {
                venue: first(),
                env: Env::Live
            }
        );
        assert_eq!(sim.arm(), Arm::Sim);

        let rows = read_all(dir.path());
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows.contains(&paper) && rows.contains(&live) && rows.contains(&sim));
    }

    /// The same account linked again is the SAME row, matched by its hash:
    /// every gate and journal that names its id still names it, and the
    /// name the user gave it survives.
    #[test]
    fn re_linking_one_number_keeps_its_id_and_its_alias() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let linked = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        rename(dir.path(), &linked.id, "day book").unwrap();
        let again = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        assert_eq!(linked.id, again.id);
        assert_eq!(again.alias, "day book");
        assert_eq!(read_all(dir.path()).len(), 1);

        // A different number on the same brokerage is a different account.
        let other = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            false,
            "PA999",
            "",
            "first",
        )
        .unwrap();
        assert_ne!(linked.id, other.id);
        assert_eq!(read_all(dir.path()).len(), 2);
    }

    /// The alias is the user's; the only refusals are a name no row has and a
    /// name that would read as another row's.
    #[test]
    fn an_alias_is_renamed_and_stays_the_rows_own() {
        let dir = tempfile::tempdir().unwrap();
        let sim = ensure_sim(dir.path()).unwrap();
        let paper = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();

        assert_eq!(
            rename(dir.path(), &paper.id, "  day book  ").unwrap().alias,
            "day book"
        );
        assert_eq!(read_all(dir.path())[1].alias, "day book");
        // Renaming to what it already is stands: the row is its own.
        assert!(rename(dir.path(), &paper.id, "day book").is_ok());
        assert_eq!(rename(dir.path(), &paper.id, "sim"), Err(Word::Alias));
        assert_eq!(rename(dir.path(), &paper.id, "  "), Err(Word::Alias));
        assert_eq!(
            rename(dir.path(), &paper.id, &"x".repeat(ALIAS_MAX + 1)),
            Err(Word::Alias)
        );
        assert_eq!(
            rename(dir.path(), "nobody", "elsewhere"),
            Err(Word::Account)
        );
        assert_eq!(read_all(dir.path())[0].alias, sim.alias);
    }

    /// The handle IS the id: the grammar, the collision suffix, the sim's bare
    /// word, and that neither a rename nor a relaunch moves it.
    #[test]
    fn a_handle_is_the_rows_name_and_never_moves() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ensure_sim(dir.path()).unwrap().id, "taji_sim");
        let paper = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        assert_eq!(paper.id, "first_paper_le01");
        assert_eq!(
            mint(
                dir.path(),
                None,
                Brokerage::of(first()),
                true,
                "98765",
                "",
                "first-live"
            )
            .unwrap()
            .id,
            "first_live_8765"
        );
        assert_eq!(
            mint(
                dir.path(),
                None,
                Brokerage::of(paperless()),
                true,
                "LV1EXAMPLE01",
                "",
                "paperless"
            )
            .unwrap()
            .id,
            "paperless_live_le01"
        );
        // Another account whose last four read the same takes the next word.
        let second = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            false,
            "PA2EXAMPLE01",
            "",
            "first",
        )
        .unwrap();
        assert_eq!(second.id, "first_paper_le01_2");
        assert_eq!(
            mint(
                dir.path(),
                None,
                Brokerage::of(first()),
                false,
                "PA3EXAMPLE01",
                "",
                "first"
            )
            .unwrap()
            .id,
            "first_paper_le01_3"
        );
        // A rename moves the alias and nothing else; a re-read off disk — the
        // relaunch — reads the same handles back.
        rename(dir.path(), &paper.id, "day book").unwrap();
        // By id, not position: `read_all` sorts `linked_at` as text, which can swap two mints.
        let mut ids: Vec<String> = read_all(dir.path()).into_iter().map(|r| r.id).collect();
        ids.sort();
        assert_eq!(
            ids,
            [
                "first_live_8765",
                "first_paper_le01",
                "first_paper_le01_2",
                "first_paper_le01_3",
                "paperless_live_le01",
                "taji_sim",
            ]
        );
        assert!(ids.iter().all(|id| {
            id.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }));
    }

    /// A row keeps no digest a search over its tail's candidates recovers:
    /// the number's bare SHA-256 is not on disk, and only the vault that
    /// minted the row matches its number.
    #[test]
    fn a_rows_hash_is_keyed_under_its_vault() {
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let row = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        let bare: String = (Sha256::digest(PAPER_NUMBER.as_bytes()).iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        let file = dir.path().join(DIR).join(format!("{}.json", row.id));
        let file = std::fs::read_to_string(file).unwrap();
        assert!(!file.contains(&bare), "{file}");

        assert!(owns(Some(&v), &row.hash, PAPER_NUMBER));
        assert!(!owns(Some(&v), &row.hash, "PA1EXAMPLE02"));
        assert_eq!(
            number::masked(&format!("{PAPER_NUMBER}, PA1EXAMPLE02")),
            format!("****{}, ****LE02", tail(PAPER_NUMBER)),
            "a venue's numbers are known once listed"
        );
        assert!(!owns(None, &row.hash, PAPER_NUMBER));
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(!owns(
            Some(&vault(elsewhere.path())),
            &row.hash,
            PAPER_NUMBER
        ));
    }

    /// A vault unlocked over `dir`, created where none is.
    fn vault(dir: &Path) -> UnlockedVault {
        taji_secrets::VaultHandle::open(dir)
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
            .unwrap()
    }

    /// `id`'s row as [`trusted`] reads it under `vault`.
    fn read(dir: &Path, vault: Option<&UnlockedVault>, id: &str) -> Account {
        let rows = trusted(dir, vault, read_all(dir));
        rows.into_iter().find(|row| row.id == id).unwrap()
    }

    /// `id`'s file with `field` set to `value`.
    fn edit(dir: &Path, id: &str, field: &str, value: serde_json::Value) {
        let path = dir.join(DIR).join(format!("{id}.json"));
        let mut row: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        row[field] = value;
        std::fs::write(&path, row.to_string()).unwrap();
    }

    /// Every row is minted approved; withdrawing writes a live row, and a
    /// paper row accepts and ignores it.
    #[test]
    fn a_live_row_is_approved_at_link_and_withdrawn_by_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let minted = |live, number, record| {
            mint(
                dir.path(),
                Some(&v),
                Brokerage::of(first()),
                live,
                number,
                "",
                record,
            )
            .unwrap()
        };
        let (paper, live) = (
            minted(false, PAPER_NUMBER, "first"),
            minted(true, "98765", "first-live"),
        );
        assert!(paper.approved && live.approved);
        assert!(read(dir.path(), Some(&v), &live.id).approved);
        assert!(
            !approve(dir.path(), Some(&v), &live.id, false)
                .unwrap()
                .approved
        );
        assert!(!read(dir.path(), Some(&v), &live.id).approved);
        assert!(
            approve(dir.path(), Some(&v), &live.id, true)
                .unwrap()
                .approved
        );
        assert!(
            approve(dir.path(), Some(&v), &paper.id, false)
                .unwrap()
                .approved
        );
        assert!(
            trusted(dir.path(), Some(&v), read_all(dir.path()))
                .iter()
                .all(|row| row.approved)
        );
        assert_eq!(
            approve(dir.path(), Some(&v), "nobody", true),
            Err(Word::Account)
        );
    }

    /// A row written before `approvals` loads: on for live, off for paper;
    /// the user's choice then overrules either.
    #[test]
    fn approvals_default_by_env_and_are_set() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let minted = |live, number, record| {
            mint(
                dir.path(),
                Some(&v),
                Brokerage::of(first()),
                live,
                number,
                "",
                record,
            )
            .unwrap()
        };
        let paper = minted(false, "12345", "first");
        let live = minted(true, "98765", "first-live");
        for row in [&paper, &live] {
            let path = dir.path().join(DIR).join(format!("{}.json", row.id));
            let mut value: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            value.as_object_mut().unwrap().remove("approvals");
            std::fs::write(&path, value.to_string()).unwrap();
        }
        let on = |id: &str| approvals_on(&read(dir.path(), Some(&v), id));
        assert_eq!((on(&paper.id), on(&live.id)), (false, true));
        set_approvals(dir.path(), Some(&v), &paper.id, true).unwrap();
        set_approvals(dir.path(), Some(&v), &live.id, false).unwrap();
        assert_eq!((on(&paper.id), on(&live.id)), (true, false));
        assert_eq!(
            set_approvals(dir.path(), Some(&v), "nobody", true),
            Err(Word::Account)
        );
    }

    /// A row the kernel wrote verifies; edited on disk, approvals off or
    /// approved, it reads approvals on and unapproved: the switch is the
    /// vault's, not the file's. Turned off by hand, it verifies in the next
    /// run too.
    #[test]
    fn a_row_edited_on_disk_reads_approvals_on_and_unapproved() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let live = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            true,
            "98765",
            "",
            "first-live",
        )
        .unwrap();
        let paper = mint(
            dir.path(),
            Some(&v),
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        approve(dir.path(), Some(&v), &live.id, false).unwrap();
        let held = read(dir.path(), Some(&v), &live.id);
        assert!(approvals_on(&held) && !held.approved);
        assert!(!approvals_on(&read(dir.path(), Some(&v), &paper.id)));

        edit(dir.path(), &live.id, "approvals", serde_json::json!(false));
        edit(dir.path(), &paper.id, "approvals", serde_json::json!(false));
        assert!(approvals_on(&read(dir.path(), Some(&v), &live.id)));
        assert!(approvals_on(&read(dir.path(), Some(&v), &paper.id)));
        edit(dir.path(), &live.id, "approvals", serde_json::json!(null));
        edit(dir.path(), &live.id, "approved", serde_json::json!(true));
        assert!(!read(dir.path(), Some(&v), &live.id).approved);

        set_approvals(dir.path(), Some(&v), &live.id, false).unwrap();
        let next = vault(dir.path());
        let off = read(dir.path(), Some(&next), &live.id);
        assert!(!approvals_on(&off) && !off.approved);
    }

    /// The approvals switch belongs to the account it was set on: a row edited
    /// to name another one, or signed over its switches alone, reads unsigned.
    #[test]
    fn a_row_pointed_at_another_account_reads_approvals_on() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let minted = |number| {
            let first = Brokerage::of(first());
            mint(dir.path(), Some(&v), first, true, number, "", "first-live").unwrap()
        };
        let (guarded, open) = (minted("11112222"), minted("33334444"));
        let old = serde_json::json!([open.id, true, false, true]).to_string();
        let path = dir.path().join(DIR).join(format!("{}.json", open.id));
        for (key, value) in [
            ("hash", serde_json::json!(guarded.hash)),
            ("brokerage", serde_json::json!(Brokerage::of(second()))),
            (
                "mac",
                serde_json::json!(v.mac(MAC_LABEL, old.as_bytes()).unwrap()),
            ),
        ] {
            approve(dir.path(), Some(&v), &open.id, true).unwrap();
            set_approvals(dir.path(), Some(&v), &open.id, false).unwrap();
            let was = read(dir.path(), Some(&v), &open.id);
            assert!(!approvals_on(&was) && was.approved);
            let kept = std::fs::read(&path).unwrap();

            edit(dir.path(), &open.id, key, value);
            let row = read(dir.path(), Some(&v), &open.id);
            assert!(approvals_on(&row) && !row.approved, "{key}");
            std::fs::write(&path, kept).unwrap();
        }
    }

    /// A vault sealed or locked verifies nothing: a venue row reads approvals
    /// on and a live one unapproved, and its switch is not written, `locked`.
    /// The sim row, which moves no money, reads and writes as it says.
    #[test]
    fn a_sealed_vault_reads_every_venue_rows_approvals_on() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        let minted = |live, number, record| {
            mint(
                dir.path(),
                Some(&v),
                Brokerage::of(first()),
                live,
                number,
                "",
                record,
            )
            .unwrap()
        };
        let (live, paper) = (
            minted(true, "98765", "first-live"),
            minted(false, PAPER_NUMBER, "first"),
        );
        let sim = ensure_sim(dir.path()).unwrap();
        set_approvals(dir.path(), Some(&v), &live.id, false).unwrap();
        assert!(!approvals_on(&read(dir.path(), Some(&v), &live.id)));

        let sealed = read(dir.path(), None, &live.id);
        assert!(approvals_on(&sealed) && !sealed.approved);
        assert!(approvals_on(&read(dir.path(), None, &paper.id)));
        assert!(!approvals_on(&read(dir.path(), None, &sim.id)));
        assert_eq!(
            set_approvals(dir.path(), None, &live.id, false),
            Err(Word::Locked)
        );
        assert_eq!(
            set_approvals(dir.path(), None, &paper.id, false),
            Err(Word::Locked)
        );
        assert_eq!(approve(dir.path(), None, &live.id, true), Err(Word::Locked));
        // A rename keeps the MAC: it covers no alias.
        rename(dir.path(), &live.id, "day book").unwrap();
        assert!(!approvals_on(&read(dir.path(), Some(&v), &live.id)));

        v.lock();
        assert!(approvals_on(&read(dir.path(), Some(&v), &live.id)));
        set_approvals(dir.path(), Some(&v), &sim.id, true).unwrap();
        assert!(approvals_on(&read(dir.path(), Some(&v), &sim.id)));
        set_approvals(dir.path(), Some(&v), &sim.id, false).unwrap();
        assert!(!approvals_on(&read(dir.path(), Some(&v), &sim.id)));
    }

    /// With no vault, a paper or sim row reads as written and a live one
    /// held; the vault's first seal signs them as they read.
    #[test]
    fn a_device_with_no_vault_reads_paper_as_written_until_the_first_seal() {
        let dir = tempfile::tempdir().unwrap();
        let minted = |live, number, record| {
            mint(
                dir.path(),
                None,
                Brokerage::of(first()),
                live,
                number,
                "",
                record,
            )
            .unwrap()
        };
        let (live, paper) = (
            minted(true, "98765", "first-live"),
            minted(false, PAPER_NUMBER, "first"),
        );
        set_approvals(dir.path(), None, &paper.id, true).unwrap();
        set_approvals(dir.path(), None, &paper.id, false).unwrap();
        assert!(!approvals_on(&read(dir.path(), None, &paper.id)));
        let held = read(dir.path(), None, &live.id);
        assert!(approvals_on(&held) && !held.approved);

        let v = vault(dir.path());
        assert!(approvals_on(&read(dir.path(), Some(&v), &paper.id)));
        sign_all(dir.path(), &v).unwrap();
        assert!(!approvals_on(&read(dir.path(), Some(&v), &paper.id)));
        let held = read(dir.path(), Some(&v), &live.id);
        assert!(approvals_on(&held) && !held.approved);
    }

    #[test]
    fn a_number_is_kept_as_a_tail_and_a_hash() {
        assert_eq!(tail(PAPER_NUMBER), "LE01");
        assert_eq!(tail("PA1"), "PA1");
        assert_eq!(tail(""), "");
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        assert_eq!(hash_number(Some(&v), ""), "");
        assert_eq!(hash_number(None, "PA1"), "");
        let hash = hash_number(Some(&v), "PA1");
        assert!(hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(hash, hash_number(Some(&v), "PA2"));
    }

    /// A first-party row stores its venue's word (`taji_types`' own test pins
    /// each), and the sim's `sim`: seven words, read back as written.
    #[test]
    fn first_party_brokerages_keep_their_stored_words() {
        let words: Vec<&str> = (crate::hub::Vendors::builtin().seat().1.iter())
            .map(|arm| arm.id())
            .chain(["sim"])
            .collect();
        assert_eq!(words.len(), 7);
        for word in words {
            let brokerage = Brokerage::from_wire(word).expect("a first-party word");
            let stored = format!("\"{word}\"");
            assert_eq!(serde_json::to_string(&brokerage).unwrap(), stored);
            assert_eq!(
                serde_json::from_str::<Brokerage>(&stored).unwrap(),
                brokerage
            );
            assert_eq!(brokerage.wire(), word);
        }
    }

    /// A row of a venue known by registration alone is minted, written and
    /// read back under its word, and names its arm and its declared handle.
    #[test]
    fn a_registered_venues_row_names_its_arm_and_handle() {
        static MINTED: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
            name: "Minted",
            handle: "minted",
            records: &[(Env::Paper, "minted")],
            ..taji_plugin::vendor::VenueFacts::NONE
        };
        let venue = Venue::register("minted").unwrap();
        crate::venues::admit(&[("minted", &MINTED)]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let row = mint(
            dir.path(),
            None,
            Brokerage::of(venue),
            false,
            "MINTEDEXAMPLE",
            "",
            "minted",
        )
        .unwrap();
        assert_eq!(row.id, "minted_paper_mple");
        assert_eq!(row.alias, "Minted paper ····MPLE");
        assert_eq!(
            row.arm(),
            Arm::Venue {
                venue,
                env: Env::Paper
            }
        );
        let text =
            std::fs::read_to_string(dir.path().join(DIR).join("minted_paper_mple.json")).unwrap();
        assert!(text.contains(r#""brokerage": "minted""#), "{text}");
        assert_eq!(read_all(dir.path()), vec![row.clone()]);
        assert_eq!(Brokerage::of_handle(&row.id), Some(row.brokerage));
    }

    /// A pair that reads but that its venue's arm does not admit is not
    /// bound: the arm's parse, not the vault's read, decides a malformed record.
    #[test]
    fn a_pair_its_arm_does_not_admit_is_not_bound() {
        let dir = tempfile::tempdir().unwrap();
        let vault = std::sync::Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "first",
            "a-key",
            "not-a-secret"
        ));
        let row = mint(
            dir.path(),
            None,
            Brokerage::of(first()),
            false,
            PAPER_NUMBER,
            "",
            "first",
        )
        .unwrap();
        let arm = |admits: bool| {
            crate::venues::standin::StandinArm::of("first", &crate::venues::standin::FIRST)
                .admits(move |_| admits)
        };
        assert!(bound(&row, dir.path(), Some(&vault), Some(&arm(true))));
        assert!(!bound(&row, dir.path(), Some(&vault), Some(&arm(false))));
    }

    /// Through the real IBKR arm, a stored pair whose secret is not a Gateway
    /// client id reads unbound; once a valid Gateway record is stored, it
    /// reads bound.
    #[test]
    fn an_ibkr_pair_whose_secret_is_not_a_gateway_record_is_not_bound() {
        crate::venues::seeded();
        let dir = tempfile::tempdir().unwrap();
        let vault = std::sync::Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "ibkr",
            "127.0.0.1:4002",
            "not-a-client-id"
        ));
        let row = mint(
            dir.path(),
            None,
            Brokerage::of(Venue::from_wire("ibkr").unwrap()),
            false,
            PAPER_NUMBER,
            "",
            "ibkr",
        )
        .unwrap();
        let arm = taji_ibkr::venue::Arm::default();
        assert!(!bound(&row, dir.path(), Some(&vault), Some(&arm)));
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "ibkr",
            "127.0.0.1:4002",
            "7"
        ));
        assert!(bound(&row, dir.path(), Some(&vault), Some(&arm)));
    }

    /// A row whose word is an id no plugin registered is listed and waits for
    /// its venue, `not registered`; a word that is no id is skipped.
    #[tokio::test]
    async fn a_row_of_an_unregistered_venue_is_listed_and_never_bound() {
        let dir = tempfile::tempdir().unwrap();
        ensure_sim(dir.path()).unwrap();
        let sim = std::fs::read_to_string(dir.path().join(DIR).join("taji_sim.json")).unwrap();
        for (id, word) in [
            ("unlisted_paper_mple", "unlisted"),
            ("bad_paper_mple", "Un_listed"),
        ] {
            let text = (sim.replace(r#""id": "taji_sim""#, &format!(r#""id": "{id}""#))).replace(
                r#""brokerage": "sim""#,
                &format!(r#""brokerage": "{word}""#),
            );
            std::fs::write(dir.path().join(DIR).join(format!("{id}.json")), text).unwrap();
        }
        let rows = read_all(dir.path());
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["taji_sim", "unlisted_paper_mple"]);
        let row = &rows[1];
        assert_eq!(row.brokerage.wire(), "unlisted");
        let Arm::Venue { venue, env } = row.arm() else {
            panic!("a venue's row")
        };
        assert!(!bound(row, dir.path(), None, None));
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let refused = crate::arms::venue_arm(
            &hub,
            venue,
            env,
            dir.path(),
            None,
            &row.id,
            &row.hash,
            &row.tail,
        )
        .await
        .err()
        .expect("never bound");
        assert!(
            matches!(&refused, crate::hub::plugin::BindError::Later(VendorError::NoSource(why)) if why == "unlisted is not registered"),
            "{refused:?}"
        );
    }

    /// A row whose word is a provider's that is no venue is not a row, and the
    /// word stays no venue: a venue of a provider's word would take over its key.
    #[test]
    fn a_row_naming_a_provider_that_is_no_venue_is_skipped() {
        let provider = (crate::hub::seats().into_iter())
            .map(|(p, _)| p.wire())
            .find(|id| crate::venues::provider_only(id))
            .expect("a provider that is no venue");
        let dir = tempfile::tempdir().unwrap();
        let sim = ensure_sim(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(DIR).join("taji_sim.json")).unwrap();
        let text = (text.replace(r#""id": "taji_sim""#, r#""id": "a_paper_mple""#)).replace(
            r#""brokerage": "sim""#,
            &format!(r#""brokerage": "{provider}""#),
        );
        std::fs::write(dir.path().join(DIR).join("a_paper_mple.json"), text).unwrap();
        assert_eq!(read_all(dir.path()), vec![sim]);
        assert_eq!(Venue::from_wire(provider), None);
    }

    /// A provider registered with no facts declares no provider: its word's
    /// row is listed, and still is once its plugin's arm and source are added.
    #[test]
    fn a_row_of_a_provider_with_no_facts_is_listed() {
        use crate::hub::plugin::{Cx, Facts, Plan, Seated, Source};
        static SOURCED: Facts = Facts {
            id: "sourced",
            seat: crate::hub::plugin::Seat::Venue,
            ..Facts::NONE
        };
        static VENUE: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
            name: "Sourced",
            handle: "sourced",
            records: &[(Env::Paper, "sourced")],
            ..taji_plugin::vendor::VenueFacts::NONE
        };
        struct Sourced;
        #[async_trait::async_trait]
        impl Source for Sourced {
            fn facts(&self) -> &'static Facts {
                &SOURCED
            }
            fn seat(&self, _: &Cx) -> Option<Seated> {
                None
            }
            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }
            async fn read(
                &self,
                _: &Cx,
                _: &taji_plugin::vendor::Unit,
            ) -> Result<serde_json::Value, VendorError> {
                unreachable!()
            }
        }
        taji_brokerage::ProviderId::register("sourced").unwrap();
        let dir = tempfile::tempdir().unwrap();
        ensure_sim(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(DIR).join("taji_sim.json")).unwrap();
        let text = (text.replace(r#""id": "taji_sim""#, r#""id": "sourced_paper_mple""#))
            .replace(r#""brokerage": "sim""#, r#""brokerage": "sourced""#);
        std::fs::write(dir.path().join(DIR).join("sourced_paper_mple.json"), text).unwrap();
        let listed = || -> Vec<(String, &'static str)> {
            (read_all(dir.path()).into_iter())
                .map(|row| (row.id, row.brokerage.wire()))
                .collect()
        };
        let want = [
            ("sourced_paper_mple".to_string(), "sourced"),
            ("taji_sim".to_string(), "sim"),
        ];
        assert_eq!(listed(), want);

        let made: crate::hub::plugin::Make = std::sync::Arc::new(|| std::sync::Arc::new(Sourced));
        let arm = crate::venues::standin::StandinArm::of("sourced", &VENUE);
        let added = crate::hub::Vendors::default().add(
            vec![made],
            vec![std::sync::Arc::new(arm)],
            Vec::new(),
        );
        assert_eq!(added, Ok(()));
        assert_eq!(listed(), want);
    }

    /// A venue that is also a source reads as a venue at every instant its
    /// plugin is added, never as a provider's word between the two tables:
    /// that would skip its rows while another thread boots a kernel.
    #[test]
    fn a_venue_with_a_source_stays_a_venue_while_it_is_added() {
        use crate::hub::plugin::{Cx, Facts, Plan, Seat, Seated, Source};
        use std::sync::atomic::{AtomicBool, Ordering};
        struct Both(&'static Facts);
        #[async_trait::async_trait]
        impl Source for Both {
            fn facts(&self) -> &'static Facts {
                self.0
            }
            fn seat(&self, _: &Cx) -> Option<Seated> {
                None
            }
            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }
            async fn read(
                &self,
                _: &Cx,
                _: &taji_plugin::vendor::Unit,
            ) -> Result<serde_json::Value, VendorError> {
                unreachable!()
            }
        }
        let refused = (0..64).filter(|n| {
            let id: &'static str = Box::leak(format!("both{n}").into_boxed_str());
            let source: &'static Facts = Box::leak(Box::new(Facts {
                id,
                seat: Seat::Venue,
                ..Facts::NONE
            }));
            let venue = Box::leak(Box::new(taji_plugin::vendor::VenueFacts {
                name: "Both",
                handle: id,
                ..taji_plugin::vendor::VenueFacts::NONE
            }));
            let word = format!("\"{id}\"");
            let done = AtomicBool::new(false);
            std::thread::scope(|s| {
                let reader = s.spawn(|| {
                    let mut refused = false;
                    while !done.load(Ordering::SeqCst) {
                        refused |= serde_json::from_str::<Brokerage>(&word).is_err();
                    }
                    refused
                });
                let made: crate::hub::plugin::Make =
                    std::sync::Arc::new(move || std::sync::Arc::new(Both(source)));
                let arm = crate::venues::standin::StandinArm::of(id, venue);
                let added = crate::hub::Vendors::default().add(
                    vec![made],
                    vec![std::sync::Arc::new(arm)],
                    Vec::new(),
                );
                done.store(true, Ordering::SeqCst);
                assert_eq!(added, Ok(()));
                reader.join().unwrap()
            })
        });
        assert_eq!(refused.count(), 0, "added while read as a provider's word");
    }

    /// Each file that did not read is kept beside the new row, never over an earlier one.
    #[test]
    fn re_linking_an_account_keeps_its_file_that_does_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let link = |number| {
            let first = Brokerage::of(first());
            mint(dir.path(), None, first, false, number, "", "first").unwrap()
        };
        let other = link("98765");
        let id = link(PAPER_NUMBER).id;
        let file = |end: &str| super::dir(dir.path()).join(format!("{id}.json{end}"));
        let spoilt = ["{\"id\":\"fir", "{\"id\":\"first_paper"];
        for bytes in spoilt {
            std::fs::write(file(""), bytes).unwrap();
            assert_eq!(link(PAPER_NUMBER).id, id);
        }
        let kept = [".bad", ".bad-2"].map(|end| std::fs::read_to_string(file(end)).ok());
        assert_eq!(kept, spoilt.map(|bytes| Some(bytes.to_string())));
        let rows = read_all(dir.path());
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows.contains(&other), "{rows:?}");
    }

    /// One unreadable file must not take the other accounts down with it — a
    /// row written before this schema is re-linked, not migrated.
    #[test]
    fn a_file_that_will_not_parse_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let sim = ensure_sim(dir.path()).unwrap();
        let path = dir.path().join(DIR).join("first_paper_xxxx.json");
        std::fs::write(
            &path,
            r#"{"id":"019a1f3c-0000-7000-8000-000000000002","number":"PA1"}"#,
        )
        .unwrap();
        assert_eq!(read_all(dir.path()), vec![sim]);
    }

    #[test]
    fn an_unknown_field_is_not_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let row = ensure_sim(dir.path()).unwrap();
        let path = dir.path().join(DIR).join(format!("{}.json", row.id));
        let mut value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["stage"] = serde_json::json!("paper");
        std::fs::write(&path, value.to_string()).unwrap();
        assert!(read_all(dir.path()).is_empty());
    }
}
